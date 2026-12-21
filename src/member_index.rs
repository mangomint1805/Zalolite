//! People known only through shared groups, for the sidebar search ("Chung nhóm: …").
//!
//! Zalo has no "search strangers by name" API; Zalo PC searches the member lists of the
//! groups it already knows. We do the same: member lists are cached per group in the
//! account's history DB (`group_directory`) and refreshed in the background.

use crate::chat::SidebarMember;
use std::collections::HashMap;

/// Re-read a group's member list after this long (seconds).
pub const GROUP_STALE_SECS: i64 = 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexedPerson {
    pub uid: String,
    pub name: String,
    pub avatar: Option<String>,
    /// Thread ids of the groups we share.
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MemberIndex {
    pub people: Vec<IndexedPerson>,
    by_uid: HashMap<String, usize>,
}

impl MemberIndex {
    pub fn build(rows: Vec<(String, SidebarMember)>) -> Self {
        let mut idx = Self::default();
        for (group_id, m) in rows {
            if m.id.is_empty() {
                continue;
            }
            let at = *idx.by_uid.entry(m.id.clone()).or_insert_with(|| {
                idx.people.push(IndexedPerson { uid: m.id.clone(), ..Default::default() });
                idx.people.len() - 1
            });
            let p = &mut idx.people[at];
            if p.name.is_empty() || p.name == "Thành viên" {
                p.name = m.name;
            }
            if p.avatar.is_none() {
                p.avatar = m.avatar;
            }
            if !p.groups.contains(&group_id) {
                p.groups.push(group_id);
            }
        }
        idx
    }

    pub fn get(&self, uid: &str) -> Option<&IndexedPerson> {
        self.by_uid.get(uid).map(|i| &self.people[*i])
    }

    /// Who a contact card without a uid is about: same avatar file, else the only person
    /// carrying exactly that name (two namesakes are not a match).
    pub fn find_card(&self, name: &str, avatar: Option<&str>) -> Option<&IndexedPerson> {
        if let Some(key) = crate::chat::avatar_file_key(avatar) {
            if let Some(p) = self
                .people
                .iter()
                .find(|p| crate::chat::avatar_file_key(p.avatar.as_deref()).as_deref() == Some(key.as_str()))
            {
                return Some(p);
            }
        }
        let name = name.trim();
        let mut same = self.people.iter().filter(|p| !name.is_empty() && p.name.trim() == name);
        match (same.next(), same.next()) {
            (Some(p), None) => Some(p),
            _ => None,
        }
    }
}

/// `(member uids, creator uid, admin uids)` of a `getmg-v2` group info object.
pub fn group_member_uids(info: &serde_json::Value) -> (Vec<String>, String, Vec<String>) {
    use serde_json::Value;
    let mut seen = std::collections::HashSet::new();
    let mut uids: Vec<String> = Vec::new();
    let creator = crate::chat::pick_str(info, &["creatorId"]).unwrap_or_default();
    let listed = info.get("memVerList").and_then(Value::as_array).into_iter().flatten();
    for uid in listed.filter_map(Value::as_str).map(|s| s.split('_').next().unwrap_or("").trim()) {
        if !uid.is_empty() && seen.insert(uid.to_string()) {
            uids.push(uid.to_string());
        }
    }
    if !creator.is_empty() && seen.insert(creator.clone()) {
        uids.insert(0, creator.clone());
    }
    let admins: Vec<String> = info
        .get("adminIds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    for a in &admins {
        if seen.insert(a.clone()) {
            uids.push(a.clone());
        }
    }
    (uids, creator, admins)
}

/// Build the member rows of a group from its uids and a `uid → (name, avatar)` lookup.
pub fn members_from(
    uids: &[String],
    creator: &str,
    admins: &[String],
    lookup: &HashMap<String, (String, Option<String>)>,
) -> Vec<SidebarMember> {
    uids.iter()
        .map(|uid| {
            let (name, avatar) = lookup.get(uid).cloned().unwrap_or_else(|| ("Thành viên".into(), None));
            let role = if uid == creator {
                "creator"
            } else if admins.contains(uid) {
                "admin"
            } else {
                "member"
            };
            SidebarMember { id: uid.clone(), name, avatar, role: role.into() }
        })
        .collect()
}

/// `(display name, usable avatar)` of a mini profile.
pub fn profile_name_avatar(p: &serde_json::Value) -> (String, Option<String>) {
    let name = crate::chat::pick_str(p, &["displayName", "zaloName", "name"])
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Thành viên".into());
    let avatar = crate::chat::pick_str(p, &["avatar", "avt"])
        .filter(|a| !a.is_empty() && !a.ends_with("/default"));
    (name, avatar)
}

/// Refresh the cached member lists of the stale groups among `group_ids`. Returns `true` when
/// anything was written. Requests are spaced out and capped so a big account never bursts.
pub async fn refresh(s: &crate::session::Session, db: &str, group_ids: &[String]) -> anyhow::Result<bool> {
    use crate::store::MessageStore;
    const MAX_PROFILE_CALLS: usize = 80;
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(400));

    let (stale, mut known) = {
        let store = MessageStore::open(db)?;
        let known: HashMap<String, (String, Option<String>)> = store
            .load_group_directory()?
            .into_iter()
            .filter(|(_, m)| m.name != "Thành viên")
            .map(|(_, m)| (m.id, (m.name, m.avatar)))
            .collect();
        (store.stale_directory_groups(group_ids, crate::login::unix_now() as i64 - GROUP_STALE_SECS)?, known)
    };
    let mut calls = 0usize;
    let mut wrote = false;
    for batch in stale.chunks(10) {
        let (infos, _) = crate::chat::fetch_group_profiles(s, batch).await?;
        pause().await;
        for gid in batch {
            let Some(info) = infos.get(gid) else { continue };
            let (uids, creator, admins) = group_member_uids(info);
            let missing: Vec<String> = uids.iter().filter(|u| !known.contains_key(*u)).cloned().collect();
            for chunk in missing.chunks(50) {
                if calls >= MAX_PROFILE_CALLS {
                    // The rest stays stale and is picked up by the next run.
                    return Ok(wrote);
                }
                calls += 1;
                for (uid, p) in crate::chat::get_mini_profiles(s, chunk).await? {
                    let uid = uid.split('_').next().unwrap_or("").to_string();
                    known.insert(uid, profile_name_avatar(&p));
                }
                pause().await;
            }
            let members = members_from(&uids, &creator, &admins, &known);
            if !members.is_empty() {
                MessageStore::open_no_migrate(db)?.save_group_directory(gid, &members)?;
                wrote = true;
            }
        }
    }
    Ok(wrote)
}
