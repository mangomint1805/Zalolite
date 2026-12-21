//! Sidebar search rows for people known only through shared groups, plus the pieces that
//! lean on the same directory: match highlighting, shared groups and contact-card lookup.

use super::workspace::fit_text_to_width;
use super::*;
use crate::gui::theme::font_family_semibold;

/// Rows shown before "Xem thêm".
const PEOPLE_PREVIEW: usize = 6;
/// How long a contact card without a uid waits for the server to resend the message.
const CARD_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Char range of `query_folded` in `text`, ignoring case and Vietnamese accents.
pub(super) fn match_char_range(text: &str, query_folded: &str) -> Option<std::ops::Range<usize>> {
    if query_folded.is_empty() {
        return None;
    }
    // One source char can fold to several, so remember where each folded byte came from.
    let mut folded = String::new();
    let mut origin: Vec<usize> = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let f = fold_vn_search(c.encode_utf8(&mut [0; 4]));
        origin.extend(std::iter::repeat(i).take(f.len()));
        folded.push_str(&f);
    }
    let at = folded.find(query_folded)?;
    Some(origin[at]..origin[at + query_folded.len() - 1] + 1)
}

/// Single-line text with the search match tinted, as Zalo PC does.
pub(super) fn highlight_match(
    text: &str,
    query_folded: &str,
    font: FontId,
    color: Color32,
    match_color: Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let fmt = |c| egui::TextFormat::simple(font.clone(), c);
    match match_char_range(text, query_folded) {
        Some(r) => {
            let part = |a: usize, b: usize| text.chars().skip(a).take(b - a).collect::<String>();
            job.append(&part(0, r.start), 0.0, fmt(color));
            job.append(&part(r.start, r.end), 0.0, fmt(match_color));
            job.append(&part(r.end, text.chars().count().max(r.end)), 0.0, fmt(color));
        }
        None => job.append(text, 0.0, fmt(color)),
    }
    job
}

/// One line of `text` that starts a little before the match, so the match is visible.
pub(super) fn text_around_match(text: &str, query_folded: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match match_char_range(&flat, query_folded) {
        Some(r) if r.start > 18 => format!("…{}", flat.chars().skip(r.start - 12).collect::<String>()),
        _ => flat,
    }
}

impl ZaloGuiApp {
    /// Names of the groups we share with `uid`, by thread id.
    pub(super) fn shared_groups(&self, uid: &str) -> Vec<(String, String)> {
        let Some(p) = self.member_index.get(uid) else { return Vec::new() };
        self.threads
            .iter()
            .filter(|t| t.is_group && p.groups.contains(&t.id) && !self.is_thread_hidden(&t.id, t.presentation.hidden))
            .map(|t| (t.id.clone(), t.name.clone()))
            .collect()
    }

    /// Open the 1-1 chat with `uid`, creating an empty one if we never talked.
    pub(super) fn open_dm_with(&mut self, uid: &str, name: &str, avatar: Option<String>) {
        let idx = match self.threads.iter().position(|t| t.id == uid && !t.is_group) {
            Some(idx) => idx,
            None => {
                self.threads.push(Thread {
                    presentation: Default::default(),
                    unread: Default::default(),
                    id: uid.to_string(),
                    name: name.to_string(),
                    preview: "Bắt đầu cuộc trò chuyện".to_string(),
                    time: crate::ui::clock(),
                    avatar,
                    is_group: false,
                    messages: Vec::new(),
                    vanish: None,
                });
                self.persist_threads_async();
                self.threads.len() - 1
            }
        };
        self.switch_thread_with_draft(idx);
    }

    /// People matching the query who are not already listed as a 1-1 chat; words that start
    /// with the query come first.
    fn people_matches(&mut self, query_folded: &str) -> Vec<usize> {
        let key = (query_folded.to_string(), self.member_index.people.len(), self.threads.len());
        if let Some((k, hits)) = &self.people_search_cache {
            if *k == key {
                return hits.clone();
            }
        }
        let chats: HashSet<&str> = self.threads.iter().filter(|t| !t.is_group).map(|t| t.id.as_str()).collect();
        let mut hits: Vec<(bool, usize)> = self
            .member_index
            .people
            .iter()
            .enumerate()
            .filter(|(_, p)| p.uid != self.user_uin && !chats.contains(p.uid.as_str()))
            .filter_map(|(i, p)| {
                let folded = fold_vn_search(&p.name);
                let at = folded.find(query_folded)?;
                let mid_word = at > 0 && !folded[..at].ends_with(' ');
                Some((mid_word, i))
            })
            .collect();
        hits.sort();
        let hits: Vec<usize> = hits.into_iter().map(|(_, i)| i).collect();
        self.people_search_cache = Some((key, hits.clone()));
        hits
    }

    /// Search section "Người trong nhóm chung". Returns whether anything was shown.
    pub(super) fn render_people_matches(&mut self, ui: &mut egui::Ui, pal: &ThemePalette, query_folded: &str, row_w: f32) -> bool {
        if query_folded.chars().count() < 2 {
            return false;
        }
        let hits = self.people_matches(query_folded);
        if hits.is_empty() {
            return false;
        }
        search_section_header(ui, pal, "Người trong nhóm chung", hits.len());
        let shown = if self.people_search_expanded.as_deref() == Some(query_folded) {
            hits.len()
        } else {
            PEOPLE_PREVIEW
        };
        let mut open_chat: Option<crate::member_index::IndexedPerson> = None;
        let mut open_profile: Option<crate::member_index::IndexedPerson> = None;
        for &i in hits.iter().take(shown) {
            let (alloc, resp) = ui.allocate_exact_size(Vec2::new(row_w, 58.0), Sense::click());
            let r = alloc.translate(Vec2::new(4.0, 0.0));
            if !ui.is_rect_visible(r) {
                continue;
            }
            let p = self.member_index.people[i].clone();
            if resp.hovered() {
                ui.painter().rect_filled(r, Rounding::same(6.0), pal.bg_hover);
            }
            paint_user_avatar(
                ui.painter(),
                Pos2::new(r.left() + 29.0, r.center().y),
                22.0,
                &p.name,
                false,
                p.avatar.as_deref(),
                &self.sticker_textures,
                &mut self.loading_stickers,
            );
            let groups: Vec<String> = self.shared_groups(&p.uid).into_iter().map(|(_, n)| n).collect();
            let sub = format!("Chung nhóm: {}", groups.join(", "));
            paint_two_line_row(ui, r, &p.name, &sub, query_folded, pal);
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let resp = if groups.len() > 1 { resp.on_hover_text(groups.join("\n")) } else { resp };
            resp.context_menu(|ui| {
                style_context_menu(ui, pal, 164.0);
                if context_menu_item(ui, Some(lucide::MESSAGE_SQUARE), "Nhắn tin", pal, false).clicked() {
                    open_chat = Some(p.clone());
                    ui.close_menu();
                }
                if context_menu_item(ui, Some(lucide::USER), "Xem thông tin", pal, false).clicked() {
                    open_profile = Some(p.clone());
                    ui.close_menu();
                }
            });
            if resp.clicked() {
                open_chat = Some(p);
            }
        }
        if hits.len() > shown {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(row_w, 32.0), Sense::click());
            let color = if resp.hovered() { pal.primary_hover } else { pal.link_text };
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                format!("Xem thêm {} người", hits.len() - shown),
                FontId::proportional(13.0),
                color,
            );
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.people_search_expanded = Some(query_folded.to_string());
            }
        }
        if let Some(p) = open_chat {
            self.open_dm_with(&p.uid, &p.name, p.avatar);
        }
        if let Some(p) = open_profile {
            self.open_person_sheet(p.uid, p.name, p.avatar, String::new());
        }
        true
    }

    pub(super) fn open_person_sheet(&mut self, uid: String, name: String, avatar: Option<String>, thread_id: String) {
        self.mention_profile_sheet = Some(MentionProfileSheet {
            uid,
            name,
            avatar,
            role_label: String::new(),
            role_kind: String::new(),
            thread_id,
            is_group_context: false,
        });
    }

    /// Whose card is this, from what we already have locally.
    fn uid_for_card(&self, name: &str, avatar: Option<&str>) -> Option<String> {
        if let Some(key) = crate::chat::avatar_file_key(avatar) {
            let same_photo = |t: &&Thread| {
                !t.is_group && crate::chat::avatar_file_key(t.avatar.as_deref()).as_deref() == Some(key.as_str())
            };
            if let Some(t) = self.threads.iter().find(same_photo) {
                return Some(t.id.clone());
            }
        }
        if let Some(p) = self.member_index.find_card(name, avatar) {
            return Some(p.uid.clone());
        }
        let mut same = self.threads.iter().filter(|t| !t.is_group && t.name.trim() == name.trim());
        match (same.next(), same.next()) {
            (Some(t), None) => Some(t.id.clone()),
            _ => None,
        }
    }

    /// Open the profile behind a contact card. Cards saved before 1.0.36 have no uid: look the
    /// person up locally, else ask the server to resend recent messages and wait a moment.
    pub(super) fn open_contact_card(&mut self, thread_id: &str, msg: &ChatMessage, uid: String, name: String, avatar: Option<String>) {
        let uid = if uid.is_empty() {
            self.uid_for_card(&name, avatar.as_deref()).unwrap_or_default()
        } else {
            uid
        };
        if !uid.is_empty() {
            self.open_person_sheet(uid, name, avatar, thread_id.to_string());
            return;
        }
        let is_group = self.threads.iter().any(|t| t.id == thread_id && t.is_group);
        let cmd = if is_group { crate::socket::CMD_PULL_MSG_GROUP } else { crate::socket::CMD_PULL_MSG_1_1 };
        let pull = serde_json::json!({ "first": true, "reqId": "req_card", "lastId": 1, "preIds": [] });
        crate::socket::send_ws_frame(cmd, 1, 1, Some(&pull));
        self.pending_contact_card = Some(PendingContactCard {
            thread_id: thread_id.to_string(),
            msg_id: msg.id.clone(),
            name,
            avatar,
            asked_at: std::time::Instant::now(),
        });
        self.show_toast("Đang tìm lại danh thiếp…");
    }

    /// Finish [`Self::open_contact_card`] once the message came back, or fall back to its QR code.
    pub(super) fn poll_pending_contact_card(&mut self, ctx: &egui::Context) {
        let Some(p) = self.pending_contact_card.clone() else { return };
        let msg = self
            .threads
            .iter()
            .find(|t| t.id == p.thread_id)
            .and_then(|t| t.messages.iter().find(|m| m.id == p.msg_id));
        let uid = msg
            .and_then(messages::contact_card_view)
            .map(|(uid, _, _)| uid)
            .filter(|u| !u.is_empty());
        if let Some(uid) = uid {
            self.pending_contact_card = None;
            self.open_person_sheet(uid, p.name, p.avatar, p.thread_id);
            return;
        }
        if p.asked_at.elapsed() < CARD_WAIT {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        let qr = msg.and_then(|m| card_qr_url(m.link_desc.as_deref()));
        self.pending_contact_card = None;
        match qr {
            Some(url) => {
                let hd_tex_key = self.request_hd_texture(&url);
                self.image_viewer = Some(ImageViewerModal {
                    tex_key: hd_tex_key.clone().unwrap_or_default(),
                    hd_tex_key,
                    full_url: url,
                    title: format!("Mã QR của {}", p.name),
                    sender: p.name,
                    time: String::new(),
                    zoom: 1.0,
                    pan: Vec2::ZERO,
                    gallery: Vec::new(),
                    gallery_index: 0,
                });
                self.show_toast("Danh thiếp cũ chưa lưu ID, quét mã QR này bằng Zalo điện thoại nhé");
            }
            None => self.show_toast("Danh thiếp cũ chưa lưu ID, nhờ người gửi gửi lại nhé"),
        }
    }
}

/// `qrCodeUrl` of a contact card's description JSON.
pub(super) fn card_qr_url(desc: Option<&str>) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(desc?).ok()?;
    v.get("qrCodeUrl")?.as_str().filter(|u| u.starts_with("https://")).map(str::to_string)
}

/// Section title inside the search results.
pub(super) fn search_section_header(ui: &mut egui::Ui, pal: &ThemePalette, title: &str, count: usize) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
    ui.painter().text(
        Pos2::new(r.left() + 12.0, r.center().y + 2.0),
        egui::Align2::LEFT_CENTER,
        format!("{title} ({count})"),
        FontId::new(13.0, font_family_semibold()),
        pal.text_primary,
    );
}

/// Name + secondary line of a 58 px list row, centred as a block next to the avatar.
fn paint_two_line_row(ui: &egui::Ui, r: Rect, name: &str, sub: &str, query_folded: &str, pal: &ThemePalette) {
    let left = r.left() + 62.0;
    let max_w = (r.right() - 8.0 - left).max(24.0);
    let name_font = FontId::proportional(14.0);
    let sub_font = FontId::proportional(13.0);
    let name = fit_text_to_width(ui, name, &name_font, max_w);
    let sub = fit_text_to_width(ui, sub, &sub_font, max_w);
    let name_g = ui.fonts(|f| {
        f.layout_job(highlight_match(&name, query_folded, name_font, pal.text_primary, pal.link_text))
    });
    ui.painter().galley(Pos2::new(left, r.top() + ROW_NAME_CY - name_g.size().y / 2.0), name_g, pal.text_primary);
    ui.painter().text(
        Pos2::new(left, r.top() + ROW_SUB_CY),
        egui::Align2::LEFT_CENTER,
        sub,
        sub_font,
        pal.text_secondary,
    );
}

/// Vertical centres of the two text lines in a 58 px conversation row.
pub(super) const ROW_NAME_CY: f32 = 19.0;
pub(super) const ROW_SUB_CY: f32 = 40.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_ignores_accents_and_case() {
        assert_eq!(match_char_range("Trần Kim Ngân", "ngan"), Some(9..13));
        assert_eq!(match_char_range("ĐỖ Kim", "do"), Some(0..2));
        assert_eq!(match_char_range("Kim", "xyz"), None);
        assert_eq!(match_char_range("Kim", ""), None);
    }

    #[test]
    fn long_messages_show_the_match() {
        assert_eq!(text_around_match("ngắn  thôi", "ngan"), "ngắn thôi");
        let s = text_around_match("Mai em lên sớm chuẩn bị máy chiếu cho lớp", "may chieu");
        assert!(s.starts_with('…') && s.contains("máy chiếu"), "{s}");
    }

    #[test]
    fn qr_url_from_description() {
        let d = r#"{"qrCodeUrl":"https:\/\/qr-talk.zdn.vn\/1\/a.jpg"}"#;
        assert_eq!(card_qr_url(Some(d)).as_deref(), Some("https://qr-talk.zdn.vn/1/a.jpg"));
        assert_eq!(card_qr_url(Some("xin chào")), None);
    }
}
