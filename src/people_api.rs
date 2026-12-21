//! Account-side people operations that Zalo PC offers and the core chat module did not have:
//! nicknames, contact cards, adding/approving group members, group roles and closing a poll.
//!
//! Endpoints and field names follow Zalo PC's `inviteMemberV2`, `addGroupAdmin`,
//! `changeGroupOwner`, `getPendingMember`, `updateAlias`, `forwardMessage` and `lockPoll`.

use crate::chat::{bare_group_id, board_reject_nonzero, friend_host, get_group_action, pick_str, post_group_action};
use crate::session::Session;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;

/// `MSGTYPE_FORWARD_CONTACT`.
const FORWARD_CONTACT: i64 = 6;
const ALIAS_PAGE: usize = 100;

/// `data` of an answer, unpacked when the server sent it as a JSON string.
fn data_of(resp: &Value) -> Value {
    let d = resp.get("data").unwrap_or(resp);
    match d.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()) {
        Some(v) => v,
        None => d.clone(),
    }
}

fn id_of(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Add people to a group (cmd 12444). Returns the uids the server refused.
pub async fn add_group_members(s: &Session, grid: &str, members: &[String]) -> Result<Vec<String>> {
    if members.is_empty() {
        bail!("Chưa chọn người nào");
    }
    let body = json!({
        "grid": bare_group_id(grid)?,
        "members": members,
        // MEMBERS_TRACKING_SOURCE.friend
        "memberTypes": vec![-1; members.len()],
        "imei": s.imei,
        "clientLang": "vi",
    });
    let resp = post_group_action(s, "invite/v2", &body, "Không thêm được thành viên").await?;
    Ok(refused_members(&resp))
}

/// `errorMembers` of an invite answer.
pub fn refused_members(resp: &Value) -> Vec<String> {
    data_of(resp)
        .get("errorMembers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| id_of(Some(v)))
        .collect()
}

/// Make a member deputy (cmd 11814) or take the role back (cmd 11815).
pub async fn set_group_admin(s: &Session, grid: &str, uid: &str, admin: bool) -> Result<()> {
    let body = json!({ "grid": bare_group_id(grid)?, "members": [uid], "imei": s.imei });
    let (path, fail) = if admin {
        ("admins/add", "Không phong được phó nhóm")
    } else {
        ("admins/remove", "Không gỡ được quyền phó nhóm")
    };
    get_group_action(s, path, &body, fail).await.map(drop)
}

/// Hand the group over to another member (cmd 10063).
pub async fn change_group_owner(s: &Session, grid: &str, uid: &str) -> Result<()> {
    let body = json!({ "grid": bare_group_id(grid)?, "newAdminId": uid, "imei": s.imei, "language": "vi" });
    post_group_action(s, "change-owner", &body, "Không chuyển được trưởng nhóm").await.map(drop)
}

/// Someone waiting for approval to join a group.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingMember {
    pub uid: String,
    pub name: String,
    pub avatar: Option<String>,
}

/// People waiting to join (cmd 10064); only the owner and deputies may ask.
pub async fn pending_members(s: &Session, grid: &str) -> Result<Vec<PendingMember>> {
    let body = json!({ "grid": bare_group_id(grid)?, "imei": s.imei });
    let resp = get_group_action(s, "pending-mems/list", &body, "Không lấy được danh sách chờ duyệt").await?;
    Ok(parse_pending_members(&resp))
}

pub fn parse_pending_members(resp: &Value) -> Vec<PendingMember> {
    data_of(resp)
        .get("users")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|u| {
            Some(PendingMember {
                uid: id_of(u.get("uid"))?,
                name: pick_str(u, &["dpn", "dName", "displayName", "zaloName"]).unwrap_or_else(|| "Người dùng Zalo".into()),
                avatar: pick_str(u, &["avatar", "avt"]).filter(|a| a.starts_with("http")),
            })
        })
        .collect()
}

/// Accept or decline someone waiting to join (cmd 10065).
pub async fn review_pending_member(s: &Session, grid: &str, uid: &str, approve: bool) -> Result<()> {
    let body = json!({ "grid": bare_group_id(grid)?, "members": [uid], "isApprove": i32::from(approve) });
    get_group_action(s, "pending-mems/review", &body, "Không duyệt được thành viên").await.map(drop)
}

async fn alias_get(s: &Session, path: &str, body: &Value) -> Result<Value> {
    if s.login.is_none() {
        bail!("chưa đăng nhập");
    }
    let params = s.encoded_params(body)?;
    let resp = s.get_endpoint("alias", &format!("/api/alias/{path}?{}&params={params}", s.common_params())).await?;
    board_reject_nonzero(s.maybe_decrypt(resp, s.session_key_bytes()).await)
}

/// Every nickname I gave a friend ("tên gợi nhớ"), `uid → alias` (cmd 12205).
pub async fn list_aliases(s: &Session) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for page in 1..=20 {
        let body = json!({ "page": page, "count": ALIAS_PAGE, "src": -1, "imei": s.imei });
        let data = data_of(&alias_get(s, "list/v2", &body).await?);
        let (items, more) = parse_alias_page(&data);
        out.extend(items);
        if !more {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    Ok(out)
}

/// `(uid → alias, has more)` of one alias page.
pub fn parse_alias_page(data: &Value) -> (HashMap<String, String>, bool) {
    let items = data.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let more = match data.get("hasMore") {
        Some(v) => v.as_bool().unwrap_or(false) || v.as_i64().is_some_and(|n| n != 0),
        None => items.len() == ALIAS_PAGE,
    };
    let map = items
        .iter()
        .filter_map(|i| {
            let alias = i.get("alias")?.as_str()?.trim();
            (!alias.is_empty()).then_some((id_of(i.get("userId"))?, alias.to_string()))
        })
        .collect();
    (map, more)
}

/// Set (cmd 12201) or, with an empty name, remove (cmd 12202) a friend's nickname.
pub async fn set_alias(s: &Session, uid: &str, alias: &str) -> Result<()> {
    let alias = alias.trim();
    if alias.is_empty() {
        alias_get(s, "remove", &json!({ "friendId": uid })).await.map(drop)
    } else {
        alias_get(s, "update", &json!({ "friendId": uid, "alias": alias, "imei": s.imei })).await.map(drop)
    }
}

/// QR image of someone's profile, shown on contact cards (cmd 12128). Best effort.
async fn profile_qr(s: &Session, uid: &str) -> Option<String> {
    let params = s.encoded_params(&json!({ "fids": [uid] })).ok()?;
    let url = format!("{}/api/friend/mget-qr?{}", friend_host(s), s.common_params());
    let resp = s.post_form(&url, format!("params={params}")).await.ok()?;
    let resp = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    data_of(&resp).get(uid)?.as_str().filter(|u| u.starts_with("http")).map(str::to_string)
}

/// Body of a contact-card message (`forwardMessage` with `MSGTYPE_FORWARD_CONTACT`).
pub fn contact_card_body(
    target_id: &str,
    is_group: bool,
    contact_uid: &str,
    qr: Option<&str>,
    client_id: u64,
    imei: &str,
) -> Value {
    let mut info = json!({ "contactUid": contact_uid });
    if let Some(qr) = qr {
        info["qrCodeUrl"] = json!(qr);
    }
    let mut body = json!({
        "ttl": 0,
        "msgType": FORWARD_CONTACT,
        "clientId": client_id.to_string(),
        "msgInfo": info.to_string(),
    });
    if is_group {
        body["grid"] = json!(target_id.trim_start_matches("group_").trim_start_matches('g'));
        body["visibility"] = json!(0);
    } else {
        body["toId"] = json!(target_id);
        body["imei"] = json!(imei);
    }
    body
}

/// Send someone's contact card to a chat.
pub async fn send_contact_card(s: &Session, target_id: &str, is_group: bool, contact_uid: &str, client_id: u64) -> Result<Value> {
    if s.login.is_none() {
        bail!("chưa đăng nhập");
    }
    if contact_uid.is_empty() {
        bail!("Danh thiếp này không có ID người dùng");
    }
    let qr = profile_qr(s, contact_uid).await;
    let params = s.encoded_params(&contact_card_body(target_id, is_group, contact_uid, qr.as_deref(), client_id, &s.imei))?;
    let path = if is_group { "/api/group/forward" } else { "/api/message/forward" };
    let url = format!("{}{path}?{}", s.domains.file, s.common_params());
    let resp = s.post_form(&url, format!("params={params}")).await?;
    board_reject_nonzero(s.maybe_decrypt(resp, s.session_key_bytes()).await)
}

/// Close a poll so nobody can vote any more (cmd 12089).
pub async fn lock_poll(s: &Session, poll_id: &str) -> Result<()> {
    if s.login.is_none() {
        bail!("chưa đăng nhập");
    }
    let params = s.encoded_params(&json!({ "poll_id": poll_id, "imei": s.imei }))?;
    let path = format!("/api/poll/end?{}", s.common_params());
    let resp = s.post_endpoint_form("group_poll", &path, format!("params={params}")).await?;
    board_reject_nonzero(s.maybe_decrypt(resp, s.session_key_bytes()).await).map(drop)
}

// ─── Contact lists: requests, suggestions, group invitations, block list ────────────────────

/// Which list of the contacts view to load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContactList {
    /// Friend requests I received, plus Zalo's suggestions.
    Requests,
    /// Friend requests I sent that are still waiting.
    Sent,
    GroupInvites,
    Blocked,
}

/// One row of a [`ContactList`]. For group invitations `id` is the group.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContactEntry {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    /// Greeting, inviter… shown under the name.
    pub note: String,
    /// A suggestion rather than a request someone sent me.
    pub suggested: bool,
}

fn entry(v: &Value, id_keys: &[&str]) -> Option<ContactEntry> {
    let id = id_keys.iter().find_map(|k| id_of(v.get(*k)))?;
    Some(ContactEntry {
        id,
        name: pick_str(v, &["displayName", "dName", "dpn", "zaloName", "name"])
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Người dùng Zalo".into()),
        avatar: pick_str(v, &["fullAvt", "avatar", "avt"]).filter(|a| a.starts_with("http")),
        ..Default::default()
    })
}

const USER_ID: [&str; 3] = ["userId", "uid", "id"];

/// `recommendsv2/list`: `recommType` 2 is a request sent to me, everything else a suggestion.
pub fn parse_requests(resp: &Value) -> Vec<ContactEntry> {
    let mut v: Vec<ContactEntry> = data_of(resp)
        .get("recommItems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let info = item.get("dataInfo")?;
            let mut e = entry(info, &USER_ID)?;
            e.suggested = info.get("recommType").and_then(Value::as_i64) != Some(2);
            e.note = info
                .pointer("/recommInfo/message")
                .or_else(|| info.pointer("/recommInfo/customText"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            Some(e)
        })
        .collect();
    v.sort_by_key(|e| e.suggested);
    v
}

/// `requested/list`: an object keyed by uid.
pub fn parse_sent(resp: &Value) -> Vec<ContactEntry> {
    data_of(resp)
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|u| {
            let mut e = entry(u, &USER_ID)?;
            e.note = u.pointer("/fReqInfo/message").and_then(Value::as_str).unwrap_or("").trim().to_string();
            Some(e)
        })
        .collect()
}

pub fn parse_group_invites(resp: &Value) -> Vec<ContactEntry> {
    data_of(resp)
        .get("invitations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let mut e = entry(i.get("groupInfo")?, &["groupId", "grid", "userId", "id"])
                .or_else(|| entry(i, &["groupId", "grid"]))?;
            e.id = e.id.trim_start_matches('g').to_string();
            if let Some(by) = i.get("inviterInfo").and_then(|v| entry(v, &USER_ID)) {
                e.note = format!("Lời mời từ {}", by.name);
            }
            Some(e)
        })
        .collect()
}

pub fn parse_blocked(resp: &Value) -> (Vec<ContactEntry>, bool) {
    let d = data_of(resp);
    let list = d
        .get("profiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|u| entry(u, &USER_ID))
        .collect();
    let more = d.get("has_more").is_some_and(|v| v.as_bool().unwrap_or(false) || v.as_i64().is_some_and(|n| n != 0));
    (list, more)
}

async fn friend_get(s: &Session, path: &str, body: &Value) -> Result<Value> {
    if s.login.is_none() {
        bail!("chưa đăng nhập");
    }
    let params = s.encoded_params(body)?;
    let url = format!("{}/api/friend/{path}?{}&params={params}", friend_host(s), s.common_params());
    let resp = s.get(&url).await?;
    board_reject_nonzero(s.maybe_decrypt(resp, s.session_key_bytes()).await)
}

/// Load one list (cmds 11437, 12203, 12170, 11429).
pub async fn load_contact_list(s: &Session, which: ContactList) -> Result<Vec<ContactEntry>> {
    match which {
        ContactList::Requests => Ok(parse_requests(&friend_get(s, "recommendsv2/list", &json!({ "imei": s.imei })).await?)),
        ContactList::Sent => match friend_get(s, "requested/list", &json!({ "imei": s.imei })).await {
            Ok(v) => Ok(parse_sent(&v)),
            // 112: nothing pending.
            Err(e) if e.to_string().contains("112") => Ok(Vec::new()),
            Err(e) => Err(e),
        },
        ContactList::GroupInvites => {
            let body = json!({
                "mpage": 1, "page": 0, "invPerPage": 30, "mcount": 10,
                "lastGroupId": Value::Null, "avatar_size": 120, "member_avatar_size": 120,
            });
            let resp = get_group_action(s, "inv-box/list", &body, "Không lấy được lời mời vào nhóm").await?;
            Ok(parse_group_invites(&resp))
        }
        ContactList::Blocked => {
            let mut all = Vec::new();
            for page in 1..=10 {
                let resp = friend_get(s, "blocklistv2", &json!({ "page": page, "count": 50, "avatar": 120 })).await?;
                let (mut list, more) = parse_blocked(&resp);
                all.append(&mut list);
                if !more {
                    break;
                }
            }
            Ok(all)
        }
    }
}

/// Accept (cmd 12172) or drop (cmd 12171) an invitation to a group.
pub async fn answer_group_invite(s: &Session, group_id: &str, accept: bool) -> Result<()> {
    let grid = bare_group_id(group_id)?;
    let (path, body, fail) = if accept {
        ("inv-box/join", json!({ "grid": grid, "lang": "vi" }), "Không vào được nhóm")
    } else {
        let list = json!([{ "grid": grid }]).to_string();
        ("inv-box/mdel-inv", json!({ "invitations": list, "block": 0 }), "Không từ chối được lời mời")
    };
    get_group_action(s, path, &body, fail).await.map(drop)
}
