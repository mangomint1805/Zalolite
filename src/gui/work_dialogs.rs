//! Dialogs over [`crate::work_api`]: assigned tasks, quick messages, group permissions and
//! sending one message to many chats. Plugged into the group-admin dialog/worker plumbing.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;

use super::group_admin::{dialog_frame, primary_button, secondary_button, send_op, GroupAdminOp, GroupAdminUi};
use super::modals::{settings_btn_primary, settings_btn_secondary};
use super::people_dialogs::{dialog_title, footer, paint_check_circle, Pick};
use super::workspace::fit_text_to_width;
use super::*;
use crate::work_api::{self as api, GroupSwitch, NewTodo, QuickMessage, Todo, TodoSource};

/// More would look like spam to Zalo.
pub(crate) const BROADCAST_MAX: usize = 50;

/// Requests that go through [`GroupAdminOp::Work`].
#[derive(Debug, Clone)]
pub(crate) enum WorkOp {
    LoadTodos,
    CreateTodo(NewTodo),
    SetTodo { id: String, done: bool },
    DeleteTodo { id: String },
    DingTodo { id: String },
    LoadQuick,
    SaveQuick(QuickMessage),
    DeleteQuick { id: i64 },
    LoadGroupSetting { group_id: String },
    SetGroupSetting { group_id: String, setting: Value },
    VoiceText { msg_id: String, url: String },
}

impl WorkOp {
    fn label(&self) -> &'static str {
        match self {
            Self::LoadTodos => "Tải công việc",
            Self::CreateTodo(_) => "Giao việc",
            Self::SetTodo { .. } => "Cập nhật công việc",
            Self::DeleteTodo { .. } => "Xóa công việc",
            Self::DingTodo { .. } => "Nhắc việc",
            Self::LoadQuick => "Tải tin nhắn nhanh",
            Self::SaveQuick(_) => "Lưu tin nhắn nhanh",
            Self::DeleteQuick { .. } => "Xóa tin nhắn nhanh",
            Self::LoadGroupSetting { .. } => "Tải cài đặt nhóm",
            Self::SetGroupSetting { .. } => "Đổi cài đặt nhóm",
            Self::VoiceText { .. } => "Đổi thành chữ",
        }
    }
}

/// Run one [`WorkOp`]; `Ok` may carry a JSON or text payload for the GUI.
pub(crate) async fn run_work_op(s: &crate::session::Session, op: &WorkOp) -> anyhow::Result<Option<String>> {
    match op {
        WorkOp::LoadTodos => Ok(Some(serde_json::to_string(&api::list_todos(s).await?)?)),
        WorkOp::CreateTodo(t) => api::create_todo(s, t).await.map(|()| None),
        WorkOp::SetTodo { id, done } => {
            let status = if *done { api::TODO_DONE } else { api::TODO_DOING };
            api::set_todo_status(s, id, status).await.map(|()| None)
        }
        WorkOp::DeleteTodo { id } => api::delete_todo(s, id).await.map(|()| None),
        WorkOp::DingTodo { id } => api::ding_todo(s, id).await.map(|()| None),
        WorkOp::LoadQuick => Ok(Some(serde_json::to_string(&api::list_quick_messages(s).await?)?)),
        WorkOp::SaveQuick(q) => api::save_quick_message(s, q).await.map(|()| None),
        WorkOp::DeleteQuick { id } => api::delete_quick_message(s, *id).await.map(|()| None),
        WorkOp::LoadGroupSetting { group_id } => Ok(Some(api::group_setting(s, group_id).await?.to_string())),
        WorkOp::SetGroupSetting { group_id, setting } => {
            api::update_group_setting(s, group_id, setting).await.map(|()| None)
        }
        WorkOp::VoiceText { url, .. } => api::voice_to_text(s, url).await.map(Some),
    }
}

/// A list or object loaded from Zalo.
#[derive(Debug, Clone)]
pub(crate) struct Loaded<T> {
    pub value: Option<T>,
    pub loading: bool,
    pub error: Option<String>,
    pub at: Option<std::time::Instant>,
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Self { value: None, loading: false, error: None, at: None }
    }
}

impl<T> Loaded<T> {
    fn begin(&mut self) {
        self.loading = true;
        self.error = None;
        self.at = Some(std::time::Instant::now());
    }

    fn finish(&mut self, result: Result<T, String>) {
        self.loading = false;
        match result {
            Ok(v) => self.value = Some(v),
            Err(e) => self.error = Some(e),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TodoTab {
    #[default]
    ForMe,
    ByMe,
    Done,
}

/// Everything this module keeps between frames.
#[derive(Default)]
pub(crate) struct WorkState {
    pub todos: Loaded<Vec<Todo>>,
    pub quick: Loaded<Vec<QuickMessage>>,
    pub quick_selected: usize,
    /// Composer text for which the `/` popup was closed with Esc.
    pub quick_dismissed: String,
    pub group_settings: HashMap<String, Loaded<Value>>,
    /// `(done, total)` of the running "send to many".
    pub broadcast: Option<(usize, usize)>,
}

/// Which work dialog is open.
#[derive(Debug, Clone)]
pub(crate) enum WorkUi {
    Todos {
        tab: TodoTab,
    },
    NewTodo {
        content: String,
        note: String,
        due: String,
        query: String,
        selected: BTreeSet<String>,
        source: TodoSource,
        error: Option<String>,
        focus: bool,
    },
    ConfirmDeleteTodo {
        id: String,
        content: String,
    },
    Quick {
        edit: Option<QuickMessage>,
    },
    GroupSetting {
        group_id: String,
        group_name: String,
    },
    Broadcast {
        text: String,
        files: Vec<PathBuf>,
        groups: bool,
        query: String,
        selected: BTreeSet<String>,
    },
}

/// What a voice message's "Chuyển thành chữ" has produced so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceState {
    Working,
    Text(String),
    Failed(String),
}

/// Keyed by message id. Lives outside the app struct because bubbles only see their message.
static VOICE_TEXT: std::sync::Mutex<Option<HashMap<String, VoiceState>>> = std::sync::Mutex::new(None);

pub(crate) fn voice_state(msg_id: &str) -> Option<VoiceState> {
    VOICE_TEXT.lock().ok()?.as_ref()?.get(msg_id).cloned()
}

fn set_voice_state(msg_id: &str, st: VoiceState) {
    if let Ok(mut m) = VOICE_TEXT.lock() {
        m.get_or_insert_with(HashMap::new).insert(msg_id.to_string(), st);
    }
}

/// Outcome of "send to many", posted by the worker.
#[derive(Debug, Clone)]
pub(crate) enum BroadcastEvent {
    Progress { done: usize, total: usize },
    Finished { total: usize, failed: Vec<String> },
}

fn due_label(due_ms: i64) -> String {
    crate::scheduler::format_schedule_time(due_ms / 1000)
}

/// Small rounded filter tab.
fn pill(ui: &mut egui::Ui, pal: &ThemePalette, label: &str, on: bool) -> bool {
    let (fill, fg) = if on { (pal.primary, pal.primary_fg) } else { (pal.bg_input, pal.text_primary) };
    ui.add(
        egui::Button::new(RichText::new(label).size(13.0).color(fg))
            .fill(fill)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(15.0))
            .min_size(Vec2::new(0.0, 30.0)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

fn muted(ui: &mut egui::Ui, pal: &ThemePalette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.text_secondary)).wrap());
}

fn loading_row(ui: &mut egui::Ui, pal: &ThemePalette) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new("Đang tải…").size(13.0).color(pal.text_secondary));
    });
}

fn icon_button(ui: &mut egui::Ui, pal: &ThemePalette, icon: &str, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(6.0), pal.bg_hover);
    }
    draw_lucide_icon(ui.painter(), r.center(), icon, 15.0, if resp.hovered() { pal.text_primary } else { pal.text_secondary });
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn text_box<'t>(text: &'t mut String, hint: &str) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text)
        .hint_text(hint.to_string())
        .margin(Margin::symmetric(10.0, 7.0))
        .desired_width(f32::INFINITY)
}

fn text_area<'t>(text: &'t mut String, hint: &str, rows: usize) -> egui::TextEdit<'t> {
    egui::TextEdit::multiline(text)
        .hint_text(hint.to_string())
        .margin(Margin::symmetric(10.0, 7.0))
        .desired_rows(rows)
        .desired_width(f32::INFINITY)
}

/// Quick messages offered for what is typed after `/`; empty when the popup should stay shut.
pub(crate) fn quick_matches<'a>(items: &'a [QuickMessage], composer: &str) -> Vec<&'a QuickMessage> {
    let Some(q) = composer.strip_prefix('/') else { return Vec::new() };
    if q.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    let q = fold_vn_search(q);
    let mut v: Vec<(u8, &QuickMessage)> = items
        .iter()
        .filter_map(|m| {
            let key = fold_vn_search(&m.keyword);
            if key.starts_with(&q) {
                Some((0, m))
            } else if key.contains(&q) {
                Some((1, m))
            } else if fold_vn_search(&m.text).contains(&q) {
                Some((2, m))
            } else {
                None
            }
        })
        .collect();
    v.sort_by(|a, b| (a.0, &a.1.keyword).cmp(&(b.0, &b.1.keyword)));
    v.into_iter().map(|(_, m)| m).collect()
}

impl ZaloGuiApp {
    pub(crate) fn send_work_op(&self, op: WorkOp) {
        send_op(GroupAdminOp::Work(op));
    }

    pub(crate) fn open_work_ui(&mut self, ui: WorkUi) {
        self.group_admin_ui = GroupAdminUi::Work(ui);
    }

    pub(crate) fn load_todos(&mut self) {
        if !self.work.todos.loading {
            self.work.todos.begin();
            self.send_work_op(WorkOp::LoadTodos);
        }
    }

    pub(crate) fn open_todos(&mut self) {
        self.load_todos();
        self.open_work_ui(WorkUi::Todos { tab: TodoTab::default() });
    }

    /// "Giao việc" for the open chat, or from one of its messages.
    pub(crate) fn open_new_todo(&mut self, thread_id: &str, msg: Option<&ChatMessage>) {
        let Some(t) = self.threads.iter().find(|t| t.id == thread_id) else { return };
        let is_group = t.is_group;
        let mut selected = BTreeSet::new();
        if !is_group {
            // My own cloud chat: a task for myself.
            let own = t.name.contains("Cloud của tôi");
            selected.insert(if own { self.user_uin.clone() } else { thread_id.to_string() });
        } else if self.group_members_map.get(thread_id).is_none_or(|m| m.is_empty())
            && self.fetching_group_members.insert(thread_id.to_string())
        {
            if let Some(tx) = WORKER_TX.get() {
                let _ = tx.send(WorkerCmd::FetchGroupMembers { group_id: thread_id.to_string() });
            }
        }
        let mut source = TodoSource { chat_id: thread_id.to_string(), is_group, ..Default::default() };
        let mut content = String::new();
        if let Some(m) = msg {
            content = messages::strip_recall_prefix(&m.text).trim().chars().take(500).collect();
            source.msg_id = m.id.clone();
            source.cli_msg_id = m.client_message_id.clone();
            source.text = content.clone();
            source.owner = if m.is_outgoing {
                self.user_uin.clone()
            } else {
                crate::chat::sidebar_sender_id(m).unwrap_or_else(|| thread_id.to_string())
            };
        }
        self.open_work_ui(WorkUi::NewTodo {
            content,
            note: String::new(),
            due: String::new(),
            query: String::new(),
            selected,
            source,
            error: None,
            focus: true,
        });
    }

    pub(crate) fn load_quick_messages(&mut self) {
        if !self.work.quick.loading {
            api::QUICK_MESSAGES_STALE.store(false, std::sync::atomic::Ordering::Relaxed);
            self.work.quick.begin();
            self.send_work_op(WorkOp::LoadQuick);
        }
    }

    pub(crate) fn open_quick_messages(&mut self) {
        self.load_quick_messages();
        self.open_work_ui(WorkUi::Quick { edit: None });
    }

    /// Fetch the quick messages the first time `/` is typed, and again after the phone edits
    /// them. A failed load is retried once a minute.
    pub(crate) fn ensure_quick_messages(&mut self) {
        let st = &self.work.quick;
        let stale = api::QUICK_MESSAGES_STALE.load(std::sync::atomic::Ordering::Relaxed);
        let retry = st.at.is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        if !st.loading && ((st.value.is_none() && retry) || (stale && st.value.is_some())) {
            self.load_quick_messages();
        }
    }

    pub(crate) fn open_group_setting(&mut self, group_id: String, group_name: String) {
        self.work.group_settings.entry(group_id.clone()).or_default().begin();
        self.send_work_op(WorkOp::LoadGroupSetting { group_id: group_id.clone() });
        if self.group_members_map.get(&group_id).is_none_or(|m| m.is_empty())
            && self.fetching_group_members.insert(group_id.clone())
        {
            if let Some(tx) = WORKER_TX.get() {
                let _ = tx.send(WorkerCmd::FetchGroupMembers { group_id: group_id.clone() });
            }
        }
        self.open_work_ui(WorkUi::GroupSetting { group_id, group_name });
    }

    /// "Gửi tin cho nhiều người", starting from what is already typed.
    pub(crate) fn open_broadcast(&mut self) {
        if self.work.broadcast.is_some() {
            self.show_toast("Đang gửi đợt trước, đợi xong rồi gửi tiếp nha");
            return;
        }
        self.open_work_ui(WorkUi::Broadcast {
            text: self.input_message.trim().to_string(),
            files: Vec::new(),
            groups: false,
            query: String::new(),
            selected: BTreeSet::new(),
        });
    }

    /// Picked files belong to the open "send to many" dialog rather than the composer.
    pub(crate) fn take_broadcast_files(&mut self, items: &[attachments::PreparedAttachment]) -> bool {
        let GroupAdminUi::Work(WorkUi::Broadcast { files, .. }) = &mut self.group_admin_ui else {
            return false;
        };
        for i in items {
            if files.len() < 10 && !files.contains(&i.path) {
                files.push(i.path.clone());
            }
        }
        true
    }

    pub(crate) fn start_voice_text(&mut self, msg_id: String, url: String) {
        if voice_state(&msg_id) == Some(VoiceState::Working) {
            return;
        }
        set_voice_state(&msg_id, VoiceState::Working);
        self.send_work_op(WorkOp::VoiceText { msg_id, url });
    }

    pub(crate) fn on_broadcast_event(&mut self, ev: BroadcastEvent) {
        match ev {
            BroadcastEvent::Progress { done, total } => {
                self.work.broadcast = Some((done, total));
                self.status_msg = format!("Đang gửi {done}/{total}…");
            }
            BroadcastEvent::Finished { total, failed } => {
                self.work.broadcast = None;
                let msg = if failed.is_empty() {
                    format!("Đã gửi tới {total} cuộc trò chuyện")
                } else {
                    format!(
                        "Gửi được {}/{total}. Không gửi được: {}",
                        total - failed.len(),
                        truncate_chars(&failed.join(", "), 90)
                    )
                };
                self.status_msg = msg.clone();
                self.show_toast(msg);
            }
        }
    }

    /// Name of a uid as shown in task lists.
    fn work_person(&self, uid: &str) -> String {
        if uid == self.user_uin {
            return "Tôi".into();
        }
        if let Some(t) = self.threads.iter().find(|t| !t.is_group && t.id == uid) {
            return t.name.clone();
        }
        self.member_index
            .get(uid)
            .map(|p| p.name.clone())
            .or_else(|| self.group_members_map.values().flatten().find(|m| m.id == uid).map(|m| m.name.clone()))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Người dùng Zalo".into())
    }

    /// Whether I run this group (owner or deputy).
    fn i_manage_group(&self, group_id: &str) -> Option<bool> {
        let members = self
            .group_members_map
            .get(group_id)
            .filter(|m| !m.is_empty())
            .or_else(|| self.threads.iter().find(|t| t.id == group_id).map(|t| &t.presentation.members))?;
        members
            .iter()
            .find(|m| m.id == self.user_uin)
            .map(|m| m.role == "creator" || m.role == "admin")
    }

    /// Apply a finished [`WorkOp`].
    pub(crate) fn on_work_op_done(&mut self, op: WorkOp, result: Result<Option<String>, String>) {
        let parse_err = |e: serde_json::Error| e.to_string();
        match (op, result) {
            (WorkOp::LoadTodos, r) => {
                let r = r.and_then(|p| serde_json::from_str(&p.unwrap_or_default()).map_err(parse_err));
                self.work.todos.finish(r);
            }
            (WorkOp::LoadQuick, r) => {
                let r = r.and_then(|p| serde_json::from_str(&p.unwrap_or_default()).map_err(parse_err));
                self.work.quick.finish(r);
            }
            (WorkOp::LoadGroupSetting { group_id }, r) => {
                let r = r.and_then(|p| serde_json::from_str(&p.unwrap_or_default()).map_err(parse_err));
                self.work.group_settings.entry(group_id).or_default().finish(r);
            }
            (WorkOp::VoiceText { msg_id, .. }, r) => {
                let st = match r {
                    Ok(t) => VoiceState::Text(t.unwrap_or_default()),
                    Err(e) => VoiceState::Failed(e),
                };
                set_voice_state(&msg_id, st);
            }
            (WorkOp::CreateTodo(t), Ok(_)) => {
                let who: Vec<String> = t.assignees.iter().map(|u| self.work_person(u)).collect();
                self.show_toast(format!("Đã giao việc cho {}", truncate_chars(&who.join(", "), 60)));
                self.load_todos();
            }
            (WorkOp::DeleteTodo { id }, Ok(_)) => {
                if let Some(v) = &mut self.work.todos.value {
                    v.retain(|t| t.id != id);
                }
                self.show_toast("Đã xóa công việc");
            }
            (WorkOp::SetTodo { .. }, Ok(_)) => self.load_todos(),
            (WorkOp::DingTodo { .. }, Ok(_)) => self.show_toast("Đã nhắc người được giao"),
            (WorkOp::SaveQuick(_) | WorkOp::DeleteQuick { .. }, Ok(_)) => self.load_quick_messages(),
            (WorkOp::SetGroupSetting { group_id, setting }, Ok(_)) => {
                self.work.group_settings.entry(group_id).or_default().finish(Ok(setting));
            }
            (op, Err(err)) => {
                self.show_toast(format!("{} thất bại: {err}", op.label()));
                // Undo the optimistic change on screen.
                match op {
                    WorkOp::SetTodo { .. } => self.load_todos(),
                    WorkOp::SetGroupSetting { group_id, .. } => {
                        self.work.group_settings.entry(group_id.clone()).or_default().begin();
                        self.send_work_op(WorkOp::LoadGroupSetting { group_id });
                    }
                    _ => {}
                }
            }
        }
    }

    /// Draw a work dialog. Returns whether it stays open.
    pub(crate) fn render_work_dialog(&mut self, ctx: &egui::Context, pal: &ThemePalette, state: &mut WorkUi) -> bool {
        let screen = ctx.screen_rect().width() - 32.0;
        let width = match state {
            WorkUi::Todos { .. } | WorkUi::Broadcast { .. } => screen.clamp(280.0, 520.0),
            _ => screen.clamp(280.0, 440.0),
        };
        let mut keep_open = true;
        // A dialog opened from this one; applied after drawing.
        let mut next: Option<WorkUi> = None;
        egui::Window::new("work_dialog")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(width, 0.0))
            .frame(dialog_frame(pal))
            .show(ctx, |ui| match state {
                WorkUi::Todos { tab } => self.todo_list_ui(ui, pal, tab, &mut keep_open, &mut next),
                WorkUi::NewTodo { content, note, due, query, selected, source, error, focus } => {
                    dialog_title(ui, pal, "Giao việc");
                    let r = ui.add(text_area(content, "Việc cần làm", 2));
                    if std::mem::take(focus) {
                        r.request_focus();
                    }
                    ui.add_space(6.0);
                    ui.add(text_area(note, "Ghi chú thêm (không bắt buộc)", 1));
                    ui.add_space(6.0);
                    ui.add(text_box(due, "Hạn chót: 21:00, +2h hoặc 25/12/2026 08:00"));
                    let now = crate::login::unix_now() as i64;
                    let parsed = if due.trim().is_empty() {
                        Ok(0)
                    } else {
                        crate::scheduler::parse_custom_schedule_input(due, now)
                    };
                    match &parsed {
                        Ok(ts) if *ts > 0 => {
                            ui.add_space(2.0);
                            ui.label(RichText::new(format!("Hạn {}", crate::scheduler::format_schedule_time(*ts))).size(12.0).color(pal.primary));
                        }
                        Err(e) => {
                            ui.add_space(2.0);
                            ui.add(egui::Label::new(RichText::new(e).size(12.0).color(pal.danger_text)).wrap());
                        }
                        Ok(_) => {}
                    }
                    ui.add_space(10.0);
                    let label = if selected.is_empty() { "Giao cho".to_string() } else { format!("Giao cho ({})", selected.len()) };
                    ui.label(RichText::new(label).size(13.0).color(pal.text_secondary));
                    ui.add_space(4.0);
                    let people = self.todo_people(source);
                    if people.is_empty() {
                        loading_row(ui, pal);
                    } else {
                        self.people_picker(ui, pal, "todo_people", &people, query, selected);
                    }
                    if let Some(e) = error {
                        ui.add_space(6.0);
                        ui.label(RichText::new(e.as_str()).size(13.0).color(pal.danger_text));
                    }
                    let ready = !content.trim().is_empty() && !selected.is_empty() && parsed.is_ok();
                    if footer(ui, pal, "Giao việc", ready, &mut keep_open) {
                        match parsed {
                            Ok(ts) if ts == 0 || ts > now => {
                                self.send_work_op(WorkOp::CreateTodo(NewTodo {
                                    content: content.clone(),
                                    note: note.clone(),
                                    assignees: selected.iter().cloned().collect(),
                                    due_ms: ts * 1000,
                                    source: source.clone(),
                                }));
                                keep_open = false;
                            }
                            _ => *error = Some("Hạn chót phải ở tương lai".into()),
                        }
                    }
                }
                WorkUi::ConfirmDeleteTodo { id, content } => {
                    dialog_title(ui, pal, "Xóa công việc này?");
                    muted(ui, pal, &format!("\"{}\" sẽ mất ở cả phía người được giao.", truncate_chars(content, 80)));
                    if footer(ui, pal, "Xóa", true, &mut keep_open) {
                        self.send_work_op(WorkOp::DeleteTodo { id: id.clone() });
                        keep_open = false;
                    }
                    if !keep_open {
                        next = Some(WorkUi::Todos { tab: TodoTab::ByMe });
                    }
                }
                WorkUi::Quick { edit } => self.quick_ui(ui, pal, edit, &mut keep_open),
                WorkUi::GroupSetting { group_id, group_name } => {
                    self.group_setting_ui(ui, pal, group_id, group_name, &mut keep_open);
                }
                WorkUi::Broadcast { text, files, groups, query, selected } => {
                    self.broadcast_ui(ui, pal, text, files, groups, query, selected, &mut keep_open);
                }
            });
        if let Some(n) = next {
            *state = n;
            return true;
        }
        keep_open
    }

    /// Who a task can go to: the group's members, or friends (with the open chat first).
    fn todo_people(&self, source: &TodoSource) -> Vec<Pick> {
        let me = Pick {
            uid: self.user_uin.clone(),
            name: "Tôi".into(),
            avatar: self.user_avatar.clone(),
            is_group: false,
        };
        if source.is_group {
            let loaded = self.group_members_map.get(&source.chat_id).filter(|m| !m.is_empty());
            let known = loaded.or_else(|| {
                // Loading failed: the few members kept with the chat are better than nothing.
                (!self.fetching_group_members.contains(&source.chat_id))
                    .then(|| self.threads.iter().find(|t| t.id == source.chat_id).map(|t| &t.presentation.members))
                    .flatten()
            });
            let Some(members) = known else { return Vec::new() };
            let mut v: Vec<Pick> = members
                .iter()
                .filter(|m| m.id != self.user_uin && !m.name.trim().is_empty())
                .map(|m| Pick { uid: m.id.clone(), name: m.name.clone(), avatar: m.avatar.clone(), is_group: false })
                .collect();
            v.sort_by_cached_key(|p| fold_vn_search(&p.name));
            v.insert(0, me);
            return v;
        }
        let mut v = self.pickable_friends();
        v.sort_by_key(|p| p.uid != source.chat_id);
        v.insert(1.min(v.len()), me);
        v
    }

    fn todo_list_ui(&mut self, ui: &mut egui::Ui, pal: &ThemePalette, tab: &mut TodoTab, keep_open: &mut bool, next: &mut Option<WorkUi>) {
        let me = self.user_uin.clone();
        let now_ms = crate::login::unix_now() as i64 * 1000;
        let all = self.work.todos.value.clone().unwrap_or_default();
        let belongs = |t: &Todo, tab: TodoTab| match tab {
            TodoTab::ForMe => t.is_mine(&me) && t.status_for(&me) != api::TODO_DONE,
            TodoTab::ByMe => t.creator == me && t.status != api::TODO_DONE && t.done_count() < t.assignees.len().max(1),
            TodoTab::Done => {
                (t.is_mine(&me) && t.status_for(&me) == api::TODO_DONE)
                    || (t.creator == me && (t.status == api::TODO_DONE || t.done_count() == t.assignees.len()))
            }
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Công việc")
                    .font(FontId::new(16.0, crate::gui::theme::font_family_semibold()))
                    .color(pal.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, pal, lucide::X, "Đóng") {
                    *keep_open = false;
                }
                if self.work.todos.loading {
                    ui.add(egui::Spinner::new().size(16.0));
                } else if icon_button(ui, pal, lucide::REFRESH, "Tải lại") {
                    self.load_todos();
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (t, label) in [(TodoTab::ForMe, "Việc của tôi"), (TodoTab::ByMe, "Tôi giao"), (TodoTab::Done, "Đã xong")] {
                let n = all.iter().filter(|x| belongs(x, t)).count();
                let label = if n > 0 && t != TodoTab::Done { format!("{label} ({n})") } else { label.to_string() };
                if pill(ui, pal, &label, *tab == t) {
                    *tab = t;
                }
            }
        });
        ui.add_space(10.0);
        let mut shown: Vec<&Todo> = all.iter().filter(|t| belongs(t, *tab)).collect();
        if *tab != TodoTab::Done {
            // Closest deadline first; tasks without one keep the newest-first order after them.
            shown.sort_by_key(|t| if t.due_ms > 0 { t.due_ms } else { i64::MAX });
        }
        if shown.is_empty() {
            if self.work.todos.loading && self.work.todos.value.is_none() {
                loading_row(ui, pal);
            } else if let Some(e) = &self.work.todos.error {
                ui.add(egui::Label::new(RichText::new(e).size(13.0).color(pal.danger_text)).wrap());
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(20.0);
                    muted(ui, pal, match tab {
                        TodoTab::ForMe => "Không có việc nào đang chờ.",
                        TodoTab::ByMe => "Chưa giao việc cho ai.",
                        TodoTab::Done => "Chưa có việc nào xong.",
                    });
                    ui.add_space(20.0);
                });
            }
        }
        let max_h = (ui.ctx().screen_rect().height() - 260.0).clamp(160.0, 420.0);
        let mut set: Option<(String, bool)> = None;
        // Rows wrap to different heights and the dialog has none of its own, so ask for what the
        // list needed last frame.
        let h_id = Id::new(("todo_list_h", *tab as u8, shown.len()));
        let known_h: Option<f32> = ui.data(|d| d.get_temp(h_id));
        let list = egui::ScrollArea::vertical()
            .id_salt(("todo_list", *tab as u8))
            .max_height(max_h)
            .min_scrolled_height(known_h.unwrap_or(shown.len() as f32 * 70.0).min(max_h))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for t in shown {
                    let mine = t.is_mine(&me);
                    let done = if mine { t.status_for(&me) == api::TODO_DONE } else { t.status == api::TODO_DONE };
                    egui::Frame::none()
                        .fill(pal.bg_input)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                                paint_check_circle(ui.painter(), r.center(), done, pal);
                                if resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(if done { "Mở lại" } else { "Đánh dấu đã xong" })
                                    .clicked()
                                {
                                    set = Some((t.id.clone(), !done));
                                }
                                let by_me = t.creator == me;
                                let tools = if by_me { if done { 28.0 } else { 64.0 } } else { 0.0 };
                                let text_w = (ui.available_width() - tools - 8.0).max(80.0);
                                ui.vertical(|ui| {
                                    ui.set_width(text_w);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    let mut title = RichText::new(&t.content).size(14.0).color(if done { pal.text_secondary } else { pal.text_primary });
                                    if done {
                                        title = title.strikethrough();
                                    }
                                    ui.add(egui::Label::new(title).wrap());
                                    if !t.note.is_empty() {
                                        ui.add(egui::Label::new(RichText::new(&t.note).size(12.0).color(pal.text_secondary)).wrap());
                                    }
                                    let who = if by_me {
                                        let names: Vec<String> = t.assignees.iter().map(|(u, _)| self.work_person(u)).collect();
                                        format!("Giao cho {}", truncate_chars(&names.join(", "), 46))
                                    } else {
                                        format!("{} giao", self.work_person(&t.creator))
                                    };
                                    let mut line = who;
                                    if by_me && t.assignees.len() > 1 {
                                        line.push_str(&format!(" · xong {}/{}", t.done_count(), t.assignees.len()));
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(RichText::new(line).size(12.0).color(pal.text_secondary));
                                        if t.due_ms > 0 {
                                            let late = t.is_overdue(&me, now_ms) && !done;
                                            let label = if late { format!("Quá hạn {}", due_label(t.due_ms)) } else { format!("Hạn {}", due_label(t.due_ms)) };
                                            ui.label(RichText::new(label).size(12.0).color(if late { pal.danger_text } else { pal.primary }));
                                        }
                                    });
                                });
                                if by_me {
                                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if icon_button(ui, pal, lucide::TRASH_2, "Xóa") {
                                            *next = Some(WorkUi::ConfirmDeleteTodo { id: t.id.clone(), content: t.content.clone() });
                                        }
                                        if !done && icon_button(ui, pal, lucide::BELL_RING, "Nhắc người được giao") {
                                            self.send_work_op(WorkOp::DingTodo { id: t.id.clone() });
                                        }
                                    });
                                }
                            });
                        });
                }
            });
        if known_h.is_none_or(|h| (h - list.content_size.y).abs() > 0.5) {
            ui.data_mut(|d| d.insert_temp(h_id, list.content_size.y));
            ui.ctx().request_repaint();
        }
        if let Some((id, done)) = set {
            if let Some(t) = self.work.todos.value.iter_mut().flatten().find(|t| t.id == id) {
                let status = if done { api::TODO_DONE } else { api::TODO_DOING };
                if !t.is_mine(&me) || !done {
                    t.status = status;
                }
                for a in t.assignees.iter_mut().filter(|a| a.0 == me) {
                    a.1 = status;
                }
            }
            self.send_work_op(WorkOp::SetTodo { id, done });
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let cur = self.threads.get(self.selected_thread_index).map(|t| (t.id.clone(), t.name.clone()));
            if let Some((id, name)) = cur {
                if settings_btn_primary(ui, format!("Giao việc trong {}", truncate_chars(&name, 24)), pal).clicked() {
                    self.open_new_todo(&id, None);
                    if let GroupAdminUi::Work(w) = std::mem::take(&mut self.group_admin_ui) {
                        *next = Some(w);
                    }
                }
            }
        });
    }

    fn quick_ui(&mut self, ui: &mut egui::Ui, pal: &ThemePalette, edit: &mut Option<QuickMessage>, keep_open: &mut bool) {
        if let Some(q) = edit {
            dialog_title(ui, pal, if q.id > 0 { "Sửa tin nhắn nhanh" } else { "Thêm tin nhắn nhanh" });
            ui.add(text_box(&mut q.keyword, "Từ khóa, ví dụ: diachi"));
            let key = api::clean_quick_keyword(&q.keyword);
            ui.add_space(2.0);
            ui.label(
                RichText::new(if key.is_empty() { "Gõ / rồi từ khóa trong khung chat để chèn".to_string() } else { format!("Gõ /{key} trong khung chat để chèn") })
                    .size(12.0)
                    .color(pal.text_secondary),
            );
            ui.add_space(6.0);
            ui.add(text_area(&mut q.text, "Nội dung tin nhắn", 4));
            if q.picture_count() > 0 {
                ui.add_space(4.0);
                muted(ui, pal, &format!("Tin này có {} ảnh, ảnh được giữ nguyên.", q.picture_count()));
            }
            let mut stay = true;
            if footer(ui, pal, "Lưu", !key.is_empty() && !q.text.trim().is_empty(), &mut stay) {
                self.send_work_op(WorkOp::SaveQuick(q.clone()));
                stay = false;
            }
            if !stay {
                *edit = None;
            }
            return;
        }
        dialog_title(ui, pal, "Tin nhắn nhanh");
        muted(ui, pal, "Dùng chung với điện thoại. Trong khung chat, gõ / để chọn.");
        ui.add_space(10.0);
        let items = self.work.quick.value.clone().unwrap_or_default();
        if items.is_empty() {
            if self.work.quick.loading {
                loading_row(ui, pal);
            } else if let Some(e) = &self.work.quick.error {
                ui.add(egui::Label::new(RichText::new(e).size(13.0).color(pal.danger_text)).wrap());
            } else {
                muted(ui, pal, "Chưa có tin nhắn nhanh nào.");
            }
        }
        let max_h = (ui.ctx().screen_rect().height() - 260.0).clamp(160.0, 380.0);
        egui::ScrollArea::vertical()
            .id_salt("quick_list")
            .max_height(max_h)
            .min_scrolled_height((items.len() as f32 * 52.0).min(max_h))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for q in &items {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::hover());
                    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, pal.border));
                    let font = FontId::new(14.0, crate::gui::theme::font_family_semibold());
                    let w = r.width() - 72.0;
                    let key = fit_text_to_width(ui, &format!("/{}", q.keyword), &font, w);
                    ui.painter().text(r.left_top() + Vec2::new(2.0, 7.0), egui::Align2::LEFT_TOP, key, font, pal.text_primary);
                    let font = FontId::proportional(13.0);
                    let one_line = q.text.replace('\n', " ");
                    let body = fit_text_to_width(ui, &one_line, &font, w);
                    ui.painter().text(r.left_bottom() + Vec2::new(2.0, -8.0), egui::Align2::LEFT_BOTTOM, body, font, pal.text_secondary);
                    let mut tools = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(Rect::from_min_max(Pos2::new(r.right() - 64.0, r.top()), r.max))
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    tools.push_id(q.id, |ui| {
                        if icon_button(ui, pal, lucide::TRASH_2, "Xóa") {
                            if let Some(v) = &mut self.work.quick.value {
                                v.retain(|x| x.id != q.id);
                            }
                            self.send_work_op(WorkOp::DeleteQuick { id: q.id });
                        }
                        if icon_button(ui, pal, lucide::PENCIL, "Sửa") {
                            *edit = Some(q.clone());
                        }
                    });
                }
            });
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary_button(ui, pal.primary, pal.primary_fg, "Thêm mới", true) {
                *edit = Some(QuickMessage::default());
            }
            if secondary_button(ui, pal, "Đóng") {
                *keep_open = false;
            }
        });
    }

    fn group_setting_ui(&mut self, ui: &mut egui::Ui, pal: &ThemePalette, group_id: &str, group_name: &str, keep_open: &mut bool) {
        dialog_title(ui, pal, "Quyền trong nhóm");
        let st = self.work.group_settings.get(group_id).cloned().unwrap_or_default();
        let can_edit = self.i_manage_group(group_id);
        muted(
            ui,
            pal,
            &match can_edit {
                Some(false) => format!("Chỉ trưởng nhóm và phó nhóm \"{}\" đổi được.", truncate_chars(group_name, 40)),
                _ => truncate_chars(group_name, 60).to_string(),
            },
        );
        ui.add_space(8.0);
        if let Some(setting) = &st.value {
            let mut changed: Option<Value> = None;
            let mut section = |ui: &mut egui::Ui, title: &str, switches: &[GroupSwitch]| {
                ui.add_space(6.0);
                ui.label(RichText::new(title).size(13.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_secondary));
                ui.add_space(2.0);
                for sw in switches {
                    ui.horizontal(|ui| {
                        ui.set_min_height(34.0);
                        ui.label(RichText::new(sw.label).size(14.0).color(pal.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut on = sw.is_on(setting);
                            ui.add_enabled_ui(can_edit != Some(false), |ui| {
                                if render_toggle_switch(ui, &mut on, pal).changed() {
                                    changed = Some(sw.toggled(setting));
                                }
                            });
                        });
                    });
                }
            };
            section(ui, "Thành viên được", &api::MEMBER_SWITCHES);
            section(ui, "Cả nhóm", &api::GROUP_SWITCHES);
            if let Some(next) = changed {
                self.work.group_settings.entry(group_id.to_string()).or_default().value = Some(next.clone());
                self.send_work_op(WorkOp::SetGroupSetting { group_id: group_id.to_string(), setting: next });
            }
        } else if let Some(e) = &st.error {
            ui.add(egui::Label::new(RichText::new(e).size(13.0).color(pal.danger_text)).wrap());
        } else {
            loading_row(ui, pal);
        }
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if secondary_button(ui, pal, "Đóng") {
                *keep_open = false;
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn broadcast_ui(
        &mut self,
        ui: &mut egui::Ui,
        pal: &ThemePalette,
        text: &mut String,
        files: &mut Vec<PathBuf>,
        groups: &mut bool,
        query: &mut String,
        selected: &mut BTreeSet<String>,
        keep_open: &mut bool,
    ) {
        dialog_title(ui, pal, "Gửi tin cho nhiều người");
        muted(ui, pal, "Mỗi người nhận một tin riêng, không thấy ai khác cũng nhận.");
        ui.add_space(8.0);
        ui.add(text_area(text, "Nội dung tin nhắn", 3));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if settings_btn_secondary(ui, format!("{}  Đính kèm", lucide::PAPERCLIP), pal).clicked() {
                if let Some(tx) = WORKER_TX.get() {
                    let _ = tx.send(WorkerCmd::PickAttachments { mode: attachments::PickMode::Files });
                }
            }
            let mut drop = None;
            for (i, f) in files.iter().enumerate() {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if settings_btn_secondary(ui, format!("{}  {}", truncate_chars(&name, 22), lucide::X), pal)
                    .on_hover_text("Bỏ file này")
                    .clicked()
                {
                    drop = Some(i);
                }
            }
            if let Some(i) = drop {
                files.remove(i);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if pill(ui, pal, "Bạn bè", !*groups) {
                *groups = false;
            }
            if pill(ui, pal, "Nhóm", *groups) {
                *groups = true;
            }
        });
        ui.add_space(8.0);
        let friends = self.pickable_friends();
        let rooms = self.pickable_groups();
        self.people_picker(ui, pal, if *groups { "bc_groups" } else { "bc_friends" }, if *groups { &rooms } else { &friends }, query, selected);
        let n = selected.len();
        if n > BROADCAST_MAX {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Mỗi lần gửi tối đa {BROADCAST_MAX} người, đang chọn {n}.")).size(13.0).color(pal.danger_text));
        }
        let ready = (1..=BROADCAST_MAX).contains(&n) && (!text.trim().is_empty() || !files.is_empty());
        let label = if n == 0 { "Gửi".to_string() } else { format!("Gửi ({n})") };
        if footer(ui, pal, &label, ready, keep_open) {
            let targets: Vec<(String, String, bool)> = friends
                .iter()
                .chain(&rooms)
                .filter(|p| selected.contains(&p.uid))
                .map(|p| (p.uid.clone(), p.name.clone(), p.is_group))
                .collect();
            if text.trim() == self.input_message.trim() {
                self.input_message.clear();
            }
            self.work.broadcast = Some((0, targets.len()));
            if let Some(tx) = WORKER_TX.get() {
                let _ = tx.send(WorkerCmd::Broadcast {
                    targets,
                    text: text.trim().to_string(),
                    files: std::mem::take(files),
                    original_hd: self.send_hd_original,
                });
            }
            self.show_toast("Đang gửi lần lượt từng người…");
            *keep_open = false;
        }
    }

    /// Groups offered by the "send to many" picker, by name.
    fn pickable_groups(&self) -> Vec<Pick> {
        let mut v: Vec<Pick> = self
            .threads
            .iter()
            .filter(|t| t.is_group && t.presentation.posting_restricted != Some(true) && !t.presentation.hidden)
            .map(|t| Pick { uid: t.id.clone(), name: t.name.clone(), avatar: t.avatar.clone(), is_group: true })
            .collect();
        v.sort_by_cached_key(|p| fold_vn_search(&p.name));
        v
    }

    /// Replace the typed `/keyword` with the quick message, caret at the end.
    pub(crate) fn insert_quick_message(&mut self, ctx: &egui::Context, composer: Id, q: &QuickMessage) {
        self.input_message.clone_from(&q.text);
        self.work.quick_selected = 0;
        self.work.quick_dismissed.clone_from(&q.text);
        let mut st = egui::TextEdit::load_state(ctx, composer).unwrap_or_default();
        let end = egui::text::CCursor::new(self.input_message.chars().count());
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        st.store(ctx, composer);
        if q.picture_count() > 0 {
            self.show_toast(format!("Tin này có {} ảnh trên điện thoại, ở đây chỉ chèn phần chữ", q.picture_count()));
        }
    }

    /// Take one queued attachment (or all) off the composer.
    pub(crate) fn drop_pending_attachments(&mut self, idx: Option<usize>) {
        let gone: Vec<_> = match idx {
            Some(i) if i < self.pending_attachments.len() => vec![self.pending_attachments.remove(i)],
            Some(_) => Vec::new(),
            None => std::mem::take(&mut self.pending_attachments),
        };
        for a in gone {
            crate::folder_send::discard(&a.path);
        }
    }

    /// The `/keyword` popup above the composer. Returns the text to insert.
    pub(crate) fn render_quick_popover(
        &mut self,
        ctx: &egui::Context,
        composer: Rect,
        items: &[QuickMessage],
        pal: &ThemePalette,
    ) -> Option<QuickMessage> {
        const ROW: f32 = 46.0;
        let shown = items.len().clamp(1, 5) as f32;
        let h = shown * ROW + 44.0;
        let w = composer.width().clamp(260.0, 420.0);
        let pos = Pos2::new(composer.left() + 8.0, (composer.top() - h - 6.0).max(48.0));
        let mut chosen = None;
        let mut manage = false;
        egui::Area::new(Id::new("quick_message_popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(pal.bg_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(Margin::same(6.0))
                    .show(ui, |ui| {
                        ui.set_width(w - 12.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if items.is_empty() {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
                            let note = if self.work.quick.loading {
                                "Đang tải tin nhắn nhanh…"
                            } else if self.work.quick.error.is_some() {
                                "Chưa tải được tin nhắn nhanh"
                            } else {
                                "Chưa có tin nhắn nhanh nào"
                            };
                            ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, note, FontId::proportional(13.0), pal.text_secondary);
                        }
                        egui::ScrollArea::vertical().id_salt("quick_popover").max_height(shown * ROW).auto_shrink([false, true]).show(ui, |ui| {
                            for (i, q) in items.iter().enumerate() {
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
                                let on = i == self.work.quick_selected;
                                if on || resp.hovered() {
                                    ui.painter().rect_filled(r, Rounding::same(6.0), if on { pal.soft_tint(pal.primary) } else { pal.bg_hover });
                                }
                                if on && ctx.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)) {
                                    ui.scroll_to_rect(r, None);
                                }
                                let font = FontId::new(13.0, crate::gui::theme::font_family_semibold());
                                ui.painter().text(r.left_top() + Vec2::new(8.0, 6.0), egui::Align2::LEFT_TOP, format!("/{}", q.keyword), font, pal.primary);
                                let font = FontId::proportional(13.0);
                                let line = fit_text_to_width(ui, &q.text.replace('\n', " "), &font, r.width() - 16.0);
                                ui.painter().text(r.left_bottom() + Vec2::new(8.0, -6.0), egui::Align2::LEFT_BOTTOM, line, font, pal.text_primary);
                                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    chosen = Some(q.clone());
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            ui.label(RichText::new("↑↓ chọn · Enter chèn · Esc đóng").size(11.0).color(pal.text_muted));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                manage = ui
                                    .add(egui::Label::new(RichText::new("Quản lý").size(12.0).color(pal.primary)).sense(Sense::click()))
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked();
                            });
                        });
                    });
            });
        if manage {
            self.work.quick_dismissed = self.input_message.clone();
            self.open_quick_messages();
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_popup_matches_keyword_first() {
        let q = |id, keyword: &str, text: &str| QuickMessage { id, keyword: keyword.into(), text: text.into(), ..Default::default() };
        let items = [q(1, "hocphi", "Học phí theo địa chỉ"), q(2, "diachi", "49A"), q(3, "camon", "Cảm ơn em")];
        let ids = |typed: &str| quick_matches(&items, typed).iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids("/"), vec![3, 2, 1]);
        assert_eq!(ids("/dia"), vec![2, 1]);
        assert_eq!(ids("/cảm"), vec![3]);
        assert!(ids("/không có").is_empty());
        assert!(ids("diachi").is_empty());
    }
}
