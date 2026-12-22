//! Zalo PC features for getting things done: assigned tasks ("giao việc"), quick messages kept
//! in sync with the phone, group permissions, and voice messages as text.
//!
//! Endpoints and field names follow Zalo PC's `createTodo`, `verifyTodo`, `updateTodoStatus`,
//! `fetchQuickReplyList`, `createQuickReplyItem`, `updateGroupSetting` and the
//! `aifeatures/voice2text` service.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use crate::chat::{bare_group_id, board_reject_nonzero, get_group_action};
use crate::session::Session;

/// An object that may arrive as a JSON string.
fn unpacked(v: &Value) -> Value {
    match v.as_str() {
        Some(t) if t.trim_start().starts_with(['{', '[']) => serde_json::from_str(t).unwrap_or(Value::Null),
        _ => v.clone(),
    }
}

fn data_of(resp: &Value) -> Value {
    unpacked(resp.get("data").unwrap_or(resp))
}

fn id_of(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn int_of(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_str()?.trim().parse().ok())
        .or_else(|| v.as_bool().map(i64::from))
}

fn text_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

/// Call a service whose host comes from `zpw_service_map_v3`.
async fn call(s: &Session, service: &str, path: &str, body: &Value, post: bool) -> Result<Value> {
    if s.login.is_none() {
        bail!("chưa đăng nhập");
    }
    if s.domains.candidates(service).is_empty() {
        if s.domains.extra_hosts.is_empty() {
            // Signed in with a build that did not keep these hosts.
            bail!("Cần đăng xuất rồi đăng nhập lại một lần để dùng được tính năng này");
        }
        bail!("Zalo chưa mở tính năng này cho tài khoản của bạn");
    }
    let params = s.encoded_params(body)?;
    let resp = if post {
        s.post_endpoint_form(service, &format!("{path}?{}", s.common_params()), format!("params={params}")).await?
    } else {
        s.get_endpoint(service, &format!("{path}?{}&params={params}", s.common_params())).await?
    };
    board_reject_nonzero(s.maybe_decrypt(resp, s.session_key_bytes()).await)
}

// ─── Tasks ─────────────────────────────────────────────────────────────────────────────────

/// `TODO_STATUS`: -1 not accepted yet, 0 in progress, 1 done.
pub const TODO_WAITING: i64 = -1;
pub const TODO_DOING: i64 = 0;
pub const TODO_DONE: i64 = 1;
/// `createTodo` error for people who cannot receive tasks from this account.
const TODO_NOT_ALLOWED: &str = "mã lỗi 166";

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Todo {
    pub id: String,
    pub content: String,
    pub note: String,
    pub creator: String,
    /// `(uid, status)`.
    pub assignees: Vec<(String, i64)>,
    pub status: i64,
    /// Deadline in ms, 0 when there is none.
    pub due_ms: i64,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// Chat the task was made in; group ids are bare.
    pub chat_id: String,
    pub in_group: bool,
}

impl Todo {
    /// My part of the task: the assignee's own status, or the whole task's for the creator.
    pub fn status_for(&self, me: &str) -> i64 {
        if self.status == TODO_DONE {
            return TODO_DONE;
        }
        self.assignees.iter().find(|(u, _)| u == me).map_or(self.status, |(_, st)| *st)
    }

    pub fn is_mine(&self, me: &str) -> bool {
        self.assignees.iter().any(|(u, _)| u == me)
    }

    pub fn done_count(&self) -> usize {
        if self.status == TODO_DONE {
            return self.assignees.len();
        }
        self.assignees.iter().filter(|(_, st)| *st == TODO_DONE).count()
    }

    pub fn is_overdue(&self, me: &str, now_ms: i64) -> bool {
        self.due_ms > 0 && self.due_ms < now_ms && self.status_for(me) != TODO_DONE
    }
}

pub fn parse_todo(v: &Value) -> Option<Todo> {
    let id = id_of(v.get("id"))?;
    let assignees = v
        .get("assignees")
        .map(unpacked)
        .and_then(|a| a.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|a| match a {
            Value::Object(o) => {
                let uid = ["userId", "uid", "id"].iter().find_map(|k| id_of(o.get(*k)))?;
                Some((uid, int_of(o.get("status")).unwrap_or(TODO_WAITING)))
            }
            other => Some((id_of(Some(other))?, TODO_WAITING)),
        })
        .collect();
    let extra = v.get("extra").map(unpacked).unwrap_or(Value::Null);
    let ms = |k: &str| int_of(v.get(k)).filter(|t| *t > 0).unwrap_or(0);
    Some(Todo {
        id,
        content: text_of(v, "content"),
        note: text_of(v, "description"),
        creator: id_of(v.get("creator")).unwrap_or_default(),
        assignees,
        status: int_of(v.get("status")).unwrap_or(TODO_WAITING),
        due_ms: ms("dueDate").max(ms("due_date")),
        created_ms: ms("createTime"),
        updated_ms: ms("updateTime"),
        chat_id: id_of(extra.get("toUid")).unwrap_or_default().trim_start_matches('g').to_string(),
        in_group: int_of(extra.get("isGroup")) == Some(1),
    })
}

/// Every task I made or was given (cmd 12603), newest first. The server pages with a scroll id
/// and repeats nothing until it answers with an empty page.
pub async fn list_todos(s: &Session) -> Result<Vec<Todo>> {
    let mut all: HashMap<String, Todo> = HashMap::new();
    let mut scroll = String::new();
    for _ in 0..30 {
        let body = json!({ "scrollId": scroll, "lastUpdatedTime": 0, "imei": s.imei });
        let resp = call(s, "boards", "/api/board/personal/todo/verify", &body, false).await?;
        let d = data_of(&resp);
        let updated = d.get("updated").and_then(Value::as_array).cloned().unwrap_or_default();
        let deleted = d.get("deleted").and_then(Value::as_array).cloned().unwrap_or_default();
        for t in updated.iter().filter_map(parse_todo) {
            all.insert(t.id.clone(), t);
        }
        for gone in &deleted {
            if let Some(id) = id_of(Some(gone)).or_else(|| id_of(gone.get("id"))) {
                all.remove(&id);
            }
        }
        let next = id_of(d.get("scrollId")).unwrap_or_default();
        if (updated.is_empty() && deleted.is_empty()) || next.is_empty() || next == scroll {
            break;
        }
        scroll = next;
    }
    let mut v: Vec<Todo> = all.into_values().collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.created_ms.max(t.updated_ms)));
    Ok(v)
}

/// The message a task is made from, or just the chat it belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodoSource {
    pub chat_id: String,
    pub is_group: bool,
    pub msg_id: String,
    pub cli_msg_id: String,
    pub owner: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTodo {
    pub content: String,
    pub note: String,
    pub assignees: Vec<String>,
    /// Deadline in ms, 0 for none.
    pub due_ms: i64,
    pub source: TodoSource,
}

/// Body of `todo/create`; list-like fields travel as JSON strings.
pub fn new_todo_body(t: &NewTodo, imei: &str) -> Value {
    let src = &t.source;
    let mut extra = json!({
        "toUid": src.chat_id.trim_start_matches('g'),
        "isGroup": src.is_group,
        "msgId": -1,
        "cliMsgId": -1,
    });
    // CREATE_TODO_SRC: 2 message menu, 5 chat bar.
    let mut from = 5;
    if !src.msg_id.is_empty() {
        from = 2;
        extra["msgId"] = json!(src.msg_id);
        extra["cliMsgId"] = json!(src.cli_msg_id);
        // CliMsgType of a text message.
        extra["msgType"] = json!(1);
        extra["mention"] = json!([]);
        extra["ownerMsgUId"] = json!(src.owner);
        extra["message"] = json!(src.text);
    }
    json!({
        "assignees": json!(t.assignees).to_string(),
        "dueDate": if t.due_ms > 0 { t.due_ms } else { -1 },
        "content": t.content.trim(),
        "description": t.note.trim(),
        "extra": extra.to_string(),
        // TODO_DATE_TYPE: 0 no date, 5 custom.
        "dateDefaultType": if t.due_ms > 0 { 5 } else { 0 },
        "status": TODO_WAITING,
        "watchers": "[]",
        "schedule": Value::Null,
        "src": from,
        "imei": imei,
    })
}

/// Give someone a task (cmd 12413); they get a message from Zalo about it.
pub async fn create_todo(s: &Session, t: &NewTodo) -> Result<()> {
    if t.content.trim().is_empty() {
        bail!("Chưa nhập nội dung công việc");
    }
    if t.assignees.is_empty() {
        bail!("Chưa chọn người thực hiện");
    }
    match call(s, "boards", "/api/board/personal/todo/create", &new_todo_body(t, &s.imei), true).await {
        Err(e) if e.to_string().contains(TODO_NOT_ALLOWED) => {
            bail!("Zalo không cho giao việc cho người này (có thể chưa kết bạn)")
        }
        r => r.map(drop),
    }
}

/// Mark a task done or open it again (cmd 12418).
pub async fn set_todo_status(s: &Session, id: &str, status: i64) -> Result<()> {
    let body = json!({ "id": id, "status": status, "imei": s.imei });
    call(s, "boards", "/api/board/personal/todo/status", &body, false).await.map(drop)
}

/// Remove a task I made (cmd 12415).
pub async fn delete_todo(s: &Session, id: &str) -> Result<()> {
    call(s, "boards", "/api/board/personal/delete", &json!({ "id": id }), false).await.map(drop)
}

/// Nudge the people who have not finished (cmd 12426).
pub async fn ding_todo(s: &Session, id: &str) -> Result<()> {
    call(s, "boards", "/api/board/personal/todo/ding", &json!({ "taskIds": [id] }), false).await.map(drop)
}

/// One line for the `chat.todo` message Zalo drops into the chat when a task changes.
pub fn todo_notice_text(content: &Value, actor: &str) -> Option<String> {
    let content = unpacked(content);
    let params = content.get("params").map(unpacked).unwrap_or(Value::Null);
    // The task itself, sometimes one level down.
    let task = ["todo", "data", "params"]
        .iter()
        .filter_map(|k| params.get(*k).map(unpacked))
        .find(|v| v.get("content").is_some())
        .unwrap_or_else(|| params.clone());
    let what = [text_of(&task, "content"), text_of(&content, "title"), text_of(&content, "description")]
        .into_iter()
        .find(|t| !t.is_empty())?;
    let actor = match actor.trim() {
        "" => "Có người",
        a => a,
    };
    let act = content.get("action").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
    let done = int_of(task.get("status")) == Some(TODO_DONE);
    Some(if act.contains("delete") || act.contains("remove") {
        format!("📋 {actor} đã xóa công việc: {what}")
    } else if act.contains("ding") || act.contains("remind") {
        format!("📋 {actor} nhắc công việc: {what}")
    } else if done {
        format!("📋 {actor} đã hoàn thành công việc: {what}")
    } else if act.contains("update") || act.contains("status") {
        format!("📋 {actor} đã cập nhật công việc: {what}")
    } else {
        format!("📋 {actor} giao việc: {what}")
    })
}

// ─── Quick messages ────────────────────────────────────────────────────────────────────────

/// A saved reply, typed in the composer as `/keyword`.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuickMessage {
    pub id: i64,
    pub keyword: String,
    pub text: String,
    /// 0 text only, 1 with pictures.
    pub kind: i64,
    /// Pictures as Zalo returned them; sent back untouched when the text is edited.
    #[serde(default)]
    pub media: Value,
}

impl QuickMessage {
    pub fn picture_count(&self) -> usize {
        self.media.get("items").and_then(Value::as_array).map_or(0, Vec::len)
    }
}

pub const QUICK_KEYWORD_MAX: usize = 20;

/// Shape a shortcut the way Zalo stores it: no leading slash, no spaces.
pub fn clean_quick_keyword(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('/')
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(QUICK_KEYWORD_MAX)
        .collect()
}

pub fn parse_quick_messages(resp: &Value) -> Vec<QuickMessage> {
    data_of(resp)
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = int_of(i.get("id").or_else(|| i.get("itemId")))?;
            let message = i.get("message").map(unpacked).unwrap_or(Value::Null);
            let text = message
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| message.get("title").and_then(Value::as_str).unwrap_or_default().to_string());
            Some(QuickMessage {
                id,
                keyword: text_of(i, "keyword"),
                text,
                kind: int_of(i.get("type")).unwrap_or(0),
                media: i.get("media").map(unpacked).unwrap_or(Value::Null),
            })
        })
        .collect()
}

/// The account's quick messages (cmd 12025), shared with the phone.
pub async fn list_quick_messages(s: &Session) -> Result<Vec<QuickMessage>> {
    let body = json!({ "version": 0, "lang": 0, "imei": s.imei });
    let resp = call(s, "quick_message", "/api/quickmessage/list", &body, false).await?;
    Ok(parse_quick_messages(&resp))
}

/// Create (id 0, cmd 12029) or change (cmd 12026) a quick message.
pub async fn save_quick_message(s: &Session, q: &QuickMessage) -> Result<()> {
    let keyword = clean_quick_keyword(&q.keyword);
    if keyword.is_empty() || q.text.trim().is_empty() {
        bail!("Cần cả từ khóa lẫn nội dung");
    }
    let mut body = json!({
        "keyword": keyword,
        "message": { "title": q.text.trim(), "params": "" },
        "type": q.kind,
    });
    if !q.media.is_null() {
        body["media"] = q.media.clone();
    }
    let path = if q.id > 0 {
        body["itemId"] = json!(q.id);
        "/api/quickmessage/update"
    } else {
        body["imei"] = json!(s.imei);
        "/api/quickmessage/create"
    };
    call(s, "quick_message", path, &body, false).await.map(drop)
}

/// Delete a quick message (cmd 12032).
pub async fn delete_quick_message(s: &Session, id: i64) -> Result<()> {
    call(s, "quick_message", "/api/quickmessage/delete", &json!({ "itemIds": [id] }), false).await.map(drop)
}

// ─── Group permissions ─────────────────────────────────────────────────────────────────────

/// A switch of the group's `setting` object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupSwitch {
    pub key: &'static str,
    pub label: &'static str,
    /// The switch reads "members may …" while the server stores "members may not …".
    pub inverted: bool,
}

/// What members may do.
pub const MEMBER_SWITCHES: [GroupSwitch; 6] = [
    GroupSwitch { key: "blockName", label: "Đổi tên và ảnh đại diện nhóm", inverted: true },
    GroupSwitch { key: "setTopicOnly", label: "Ghim tin nhắn, ghi chú, bình chọn", inverted: true },
    GroupSwitch { key: "lockCreatePost", label: "Tạo ghi chú, nhắc hẹn", inverted: true },
    GroupSwitch { key: "lockCreatePoll", label: "Tạo bình chọn", inverted: true },
    GroupSwitch { key: "lockSendMsg", label: "Gửi tin nhắn", inverted: true },
    GroupSwitch { key: "lockViewMember", label: "Xem danh sách thành viên", inverted: true },
];

/// How the group itself works.
pub const GROUP_SWITCHES: [GroupSwitch; 3] = [
    GroupSwitch { key: "joinAppr", label: "Duyệt thành viên mới", inverted: false },
    GroupSwitch { key: "signAdminMsg", label: "Đánh dấu tin của trưởng/phó nhóm", inverted: false },
    GroupSwitch { key: "enableMsgHistory", label: "Thành viên mới đọc được tin gần nhất", inverted: false },
];

impl GroupSwitch {
    pub fn is_on(&self, setting: &Value) -> bool {
        (int_of(setting.get(self.key)).unwrap_or(0) != 0) != self.inverted
    }

    /// `setting` with this switch flipped.
    pub fn toggled(&self, setting: &Value) -> Value {
        let mut next = setting.clone();
        let raw = int_of(setting.get(self.key)).unwrap_or(0);
        next[self.key] = json!(i64::from(raw == 0));
        next
    }
}

/// Current `setting` object of a group, from its profile.
pub async fn group_setting(s: &Session, group_id: &str) -> Result<Value> {
    let grid = bare_group_id(group_id)?;
    let (map, _) = crate::chat::fetch_group_profiles(s, std::slice::from_ref(&grid)).await?;
    map.get(&grid)
        .and_then(|g| g.get("setting"))
        .map(unpacked)
        .filter(Value::is_object)
        .ok_or_else(|| anyhow!("Zalo không trả về cài đặt của nhóm này"))
}

/// Body of `setting/update`: Zalo PC always sends the full set, not only what changed.
pub fn group_setting_body(setting: &Value, grid: &str, imei: &str) -> Value {
    let mut body = json!({ "grid": grid, "imei": imei });
    for sw in MEMBER_SWITCHES.iter().chain(&GROUP_SWITCHES) {
        body[sw.key] = json!(int_of(setting.get(sw.key)).unwrap_or(0));
    }
    for key in ["addMemberOnly", "bannFeature", "dirtyMedia", "banDuration"] {
        body[key] = json!(int_of(setting.get(key)).unwrap_or(0));
    }
    body["blocked_members"] = setting
        .get("blocked_members")
        .filter(|v| v.is_array())
        .cloned()
        .unwrap_or_else(|| json!([]));
    body
}

/// Change group permissions (cmd 11816); owner and deputies only.
pub async fn update_group_setting(s: &Session, group_id: &str, setting: &Value) -> Result<()> {
    let grid = bare_group_id(group_id)?;
    let body = group_setting_body(setting, &grid, &s.imei);
    get_group_action(s, "setting/update", &body, "Không đổi được cài đặt nhóm").await.map(drop)
}

// ─── Voice messages as text ────────────────────────────────────────────────────────────────

const VOICE_TIMEOUT: Duration = Duration::from_secs(30);
const EARLY_RESULT_TTL: Duration = Duration::from_secs(60);

/// Pushed answer (`voice2text` / `convert_finish`) to a conversion request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceText {
    pub request_id: String,
    pub error: i64,
    pub text: String,
    pub truncated: bool,
}

#[derive(Default)]
struct VoiceRegistry {
    waiters: HashMap<String, tokio::sync::oneshot::Sender<VoiceText>>,
    /// Results that arrived before the HTTP answer told us the request id.
    early: HashMap<String, (VoiceText, Instant)>,
}

static VOICE_REGISTRY: Mutex<Option<VoiceRegistry>> = Mutex::new(None);

/// `(act_type, act, data)` of every control in a WebSocket or long-poll payload.
pub fn controls(data_node: &Value) -> Vec<(String, String, Value)> {
    let mut items: Vec<&Value> = Vec::new();
    if let Some(arr) = data_node.get("controls").and_then(Value::as_array) {
        items.extend(arr);
    } else if let Some(arr) = data_node.as_array() {
        for item in arr {
            match item.get("controls").and_then(Value::as_array) {
                Some(sub) => items.extend(sub),
                None => items.push(item),
            }
        }
    } else {
        items.push(data_node);
    }
    items
        .into_iter()
        .filter_map(|item| {
            let c = item.get("content").unwrap_or(item);
            let act_type = c.get("act_type")?.as_str()?.to_string();
            let act = c.get("act").and_then(Value::as_str).unwrap_or_default().to_string();
            Some((act_type, act, c.get("data").map(unpacked).unwrap_or(Value::Null)))
        })
        .collect()
}

pub fn parse_voice_results(data_node: &Value) -> Vec<VoiceText> {
    controls(data_node)
        .into_iter()
        .filter(|(t, act, _)| t == "voice2text" && act == "convert_finish")
        .filter_map(|(_, _, d)| {
            Some(VoiceText {
                request_id: id_of(d.get("req_id"))?,
                error: int_of(d.get("err")).unwrap_or(-1),
                text: text_of(&d, "text"),
                truncated: int_of(d.get("has_more")) == Some(1),
            })
        })
        .collect()
}

/// Whether the phone changed the quick messages.
pub fn quick_messages_changed(data_node: &Value) -> bool {
    controls(data_node).iter().any(|(t, _, _)| t == "quick_message")
}

/// Set when another device edited the quick messages, until the GUI reloads them.
pub static QUICK_MESSAGES_STALE: AtomicBool = AtomicBool::new(false);

/// React to the controls of a WebSocket or long-poll payload that this module cares about.
pub fn dispatch_controls(data_node: &Value) {
    if quick_messages_changed(data_node) {
        QUICK_MESSAGES_STALE.store(true, Ordering::Relaxed);
    }
    dispatch_voice_results(data_node);
}

/// Hand pushed transcripts to the conversions waiting for them.
fn dispatch_voice_results(data_node: &Value) {
    let results = parse_voice_results(data_node);
    if results.is_empty() {
        return;
    }
    let Ok(mut guard) = VOICE_REGISTRY.lock() else { return };
    let reg = guard.get_or_insert_with(VoiceRegistry::default);
    reg.early.retain(|_, (_, at)| at.elapsed() < EARLY_RESULT_TTL);
    for r in results {
        match reg.waiters.remove(&r.request_id) {
            Some(tx) => {
                let _ = tx.send(r);
            }
            None => {
                reg.early.insert(r.request_id.clone(), (r, Instant::now()));
            }
        }
    }
}

fn wait_for_voice(request_id: &str) -> Option<tokio::sync::oneshot::Receiver<VoiceText>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut guard = VOICE_REGISTRY.lock().ok()?;
    let reg = guard.get_or_insert_with(VoiceRegistry::default);
    match reg.early.remove(request_id) {
        Some((r, _)) => {
            let _ = tx.send(r);
        }
        None => {
            reg.waiters.insert(request_id.to_string(), tx);
        }
    }
    Some(rx)
}

/// Turn a voice message into text (cmd 13394). The answer comes over the control channel.
pub async fn voice_to_text(s: &Session, url: &str) -> Result<String> {
    if !url.starts_with("http") {
        bail!("Tin thoại này không còn đường dẫn âm thanh");
    }
    let resp = call(s, "ai_features", "/api/aifeatures/voice2text", &json!({ "url": url }), true)
        .await
        .map_err(|e| {
            if e.to_string().contains("mã lỗi 221") {
                anyhow!("Đổi nhiều tin quá rồi, đợi chút rồi thử lại nha")
            } else {
                e
            }
        })?;
    let d = data_of(&resp);
    let request_id = id_of(d.get("req_id").or_else(|| d.get("requestId")))
        .ok_or_else(|| anyhow!("Zalo không nhận yêu cầu đổi thành chữ"))?;
    let rx = wait_for_voice(&request_id).ok_or_else(|| anyhow!("lỗi nội bộ"))?;
    let result = tokio::time::timeout(VOICE_TIMEOUT, rx).await;
    if let Ok(mut g) = VOICE_REGISTRY.lock() {
        if let Some(reg) = g.as_mut() {
            reg.waiters.remove(&request_id);
        }
    }
    let r = result
        .map_err(|_| anyhow!("Zalo chưa trả lời, thử lại nha"))?
        .map_err(|_| anyhow!("Zalo chưa trả lời, thử lại nha"))?;
    match (r.error, r.text.is_empty()) {
        (0, false) => Ok(if r.truncated { format!("{}…", r.text) } else { r.text }),
        (0, true) => bail!("Không nghe ra chữ nào"),
        (212, _) => bail!("File ghi âm đã hết hạn trên máy chủ Zalo"),
        (code, _) => bail!("Zalo báo lỗi {code}, thử lại nha"),
    }
}
