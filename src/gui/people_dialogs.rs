//! Dialogs over [`crate::people_api`]: add members, approve join requests, group roles,
//! nicknames and sharing a contact card. Plugged into the group-admin dialog/worker plumbing.

use std::collections::BTreeSet;

use super::group_admin::{dialog_frame, primary_button, secondary_button, send_op, GroupAdminOp, GroupAdminUi};
use super::modals::{settings_btn_primary, settings_btn_secondary};
use super::workspace::fit_text_to_width;
use super::*;
use super::contact_lists::{ContactAct, ContactListState};
use crate::people_api::{ContactList, PendingMember};

/// Requests that go through [`GroupAdminOp::People`].
#[derive(Debug, Clone)]
pub(crate) enum PeopleOp {
    AddMembers { group_id: String, members: Vec<String> },
    SetAdmin { group_id: String, uid: String, name: String, admin: bool },
    ChangeOwner { group_id: String, uid: String, name: String },
    ListPending { group_id: String },
    ReviewPending { group_id: String, uid: String, name: String, approve: bool },
    SetAlias { uid: String, alias: String },
    SendCard { thread_id: String, is_group: bool, uid: String, name: String },
    LockPoll { poll_id: String },
    LoadList(ContactList),
    ContactAct { list: ContactList, id: String, name: String, act: ContactAct },
}

impl PeopleOp {
    fn label(&self) -> &'static str {
        match self {
            Self::AddMembers { .. } => "Thêm thành viên",
            Self::SetAdmin { admin: true, .. } => "Phong phó nhóm",
            Self::SetAdmin { .. } => "Gỡ quyền phó nhóm",
            Self::ChangeOwner { .. } => "Chuyển trưởng nhóm",
            Self::ListPending { .. } => "Lấy danh sách chờ duyệt",
            Self::ReviewPending { .. } => "Duyệt thành viên",
            Self::SetAlias { .. } => "Đặt tên gợi nhớ",
            Self::SendCard { .. } => "Gửi danh thiếp",
            Self::LockPoll { .. } => "Khóa bình chọn",
            Self::LoadList(_) => "Tải danh sách",
            Self::ContactAct { .. } => "Thao tác",
        }
    }
}

/// Run one [`PeopleOp`]; `Ok` may carry a JSON payload for the GUI.
pub(crate) async fn run_people_op(s: &crate::session::Session, op: &PeopleOp) -> anyhow::Result<Option<String>> {
    use crate::people_api as api;
    match op {
        PeopleOp::AddMembers { group_id, members } => {
            let refused = api::add_group_members(s, group_id, members).await?;
            Ok(Some(refused.len().to_string()))
        }
        PeopleOp::SetAdmin { group_id, uid, admin, .. } => {
            api::set_group_admin(s, group_id, uid, *admin).await.map(|_| None)
        }
        PeopleOp::ChangeOwner { group_id, uid, .. } => api::change_group_owner(s, group_id, uid).await.map(|_| None),
        PeopleOp::ListPending { group_id } => {
            Ok(Some(serde_json::to_string(&api::pending_members(s, group_id).await?)?))
        }
        PeopleOp::ReviewPending { group_id, uid, approve, .. } => {
            api::review_pending_member(s, group_id, uid, *approve).await.map(|_| None)
        }
        PeopleOp::SetAlias { uid, alias } => api::set_alias(s, uid, alias).await.map(|_| None),
        PeopleOp::SendCard { thread_id, is_group, uid, .. } => {
            let cid = crate::chat::next_client_message_id();
            api::send_contact_card(s, thread_id, *is_group, uid, cid).await.map(|_| None)
        }
        PeopleOp::LockPoll { poll_id } => api::lock_poll(s, poll_id).await.map(|_| None),
        PeopleOp::LoadList(which) => Ok(Some(serde_json::to_string(&api::load_contact_list(s, *which).await?)?)),
        PeopleOp::ContactAct { id, act, .. } => {
            super::contact_lists::run_contact_act(s, id, *act).await.map(|_| None)
        }
    }
}

/// Which people dialog is open.
#[derive(Debug, Clone)]
pub(crate) enum PeopleUi {
    AddMembers { group_id: String, query: String, selected: BTreeSet<String> },
    ShareCard { thread_id: String, is_group: bool, query: String, selected: BTreeSet<String> },
    Alias { uid: String, name: String, alias: String, focus: bool },
    ConfirmOwner { group_id: String, uid: String, name: String },
    Pending { group_id: String },
}

/// Join requests of one group, as last loaded.
#[derive(Debug, Clone, Default)]
pub(crate) struct PendingState {
    pub loading: bool,
    pub error: Option<String>,
    pub users: Vec<PendingMember>,
}

/// One person in a picker.
pub(crate) struct Pick {
    pub uid: String,
    pub name: String,
    pub avatar: Option<String>,
    pub is_group: bool,
}

pub(crate) fn dialog_title(ui: &mut egui::Ui, pal: &ThemePalette, title: &str) {
    ui.label(
        RichText::new(title)
            .font(FontId::new(16.0, crate::gui::theme::font_family_semibold()))
            .color(pal.text_primary),
    );
    ui.add_space(10.0);
}

impl ZaloGuiApp {
    pub(crate) fn send_people_op(&self, op: PeopleOp) {
        send_op(GroupAdminOp::People(op));
    }

    pub(crate) fn open_people_ui(&mut self, ui: PeopleUi) {
        self.group_admin_ui = GroupAdminUi::People(ui);
    }

    /// Append `@name ` to the composer as a real mention (the person gets notified), with the
    /// caret after it and the suggestion popup closed.
    pub(crate) fn insert_mention(&mut self, ctx: &egui::Context, name: &str, uid: Option<String>) {
        let Some(thread_id) = self.threads.get(self.selected_thread_index).map(|t| t.id.clone()) else { return };
        let uid = uid.or_else(|| {
            let mut same = self.group_members_map.get(&thread_id)?.iter().filter(|m| m.name == name);
            let first = same.next()?;
            same.next().is_none().then(|| first.id.clone())
        });
        let tag = format!("@{name} ");
        if !self.input_message.contains(&tag) {
            if !self.input_message.is_empty() && !self.input_message.ends_with(' ') {
                self.input_message.push(' ');
            }
            self.input_message.push_str(&tag);
        }
        if let Some(uid) = uid.filter(|u| !u.is_empty()) {
            self.composer_mention_picks.push((name.to_string(), uid));
        }
        let end = self.input_message.chars().count();
        let composer = Id::new(("chat_composer_input", &thread_id));
        let mut st = egui::TextEdit::load_state(ctx, composer).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(end))));
        st.store(ctx, composer);
        self.dismissed_mention_suggest_for = super::workspace::mention_query_at_cursor(&self.input_message, end);
        self.composer_focus_pending = true;
    }

    pub(crate) fn open_pending_members(&mut self, group_id: String) {
        self.pending_members.insert(group_id.clone(), PendingState { loading: true, ..Default::default() });
        self.send_people_op(PeopleOp::ListPending { group_id: group_id.clone() });
        self.open_people_ui(PeopleUi::Pending { group_id });
    }

    pub(crate) fn open_alias_dialog(&mut self, uid: &str, name: &str) {
        self.open_people_ui(PeopleUi::Alias {
            uid: uid.to_string(),
            name: name.to_string(),
            alias: self.aliases.get(uid).cloned().unwrap_or_default(),
            focus: true,
        });
    }

    /// 1-1 contacts offered by the pickers, by name.
    pub(crate) fn pickable_friends(&self) -> Vec<Pick> {
        let mut v: Vec<Pick> = self
            .threads
            .iter()
            .filter(|t| !t.is_group && !t.name.contains("Cloud của tôi") && t.presentation.is_oa != Some(true))
            .filter(|t| !t.id.is_empty() && t.id.bytes().all(|b| b.is_ascii_digit()) && t.id != self.user_uin)
            .map(|t| Pick { uid: t.id.clone(), name: t.name.clone(), avatar: t.avatar.clone(), is_group: false })
            .collect();
        v.sort_by_cached_key(|p| fold_vn_search(&p.name));
        v
    }

    /// Searchable list of people with avatars and checkboxes.
    pub(crate) fn people_picker(
        &mut self,
        ui: &mut egui::Ui,
        pal: &ThemePalette,
        id: &str,
        people: &[Pick],
        query: &mut String,
        selected: &mut BTreeSet<String>,
    ) {
        ui.add(
            egui::TextEdit::singleline(query)
                .hint_text("Tìm theo tên…")
                .margin(Margin::symmetric(10.0, 7.0))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        let q = fold_vn_search(query.trim());
        let shown: Vec<&Pick> = people
            .iter()
            .filter(|p| q.is_empty() || fold_vn_search(&p.name).contains(&q))
            .collect();
        const ROW: f32 = 44.0;
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(300.0)
            // The dialog has no fixed height, so ask for the room explicitly.
            .min_scrolled_height((shown.len() as f32 * ROW).min(300.0))
            .auto_shrink([false, true])
            .show_rows(ui, ROW, shown.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for p in &shown[range] {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
                    let on = selected.contains(&p.uid);
                    if resp.hovered() || on {
                        let fill = if on { pal.soft_tint(pal.primary) } else { pal.bg_hover };
                        ui.painter().rect_filled(r, Rounding::same(8.0), fill);
                    }
                    paint_check_circle(ui.painter(), Pos2::new(r.left() + 16.0, r.center().y), on, pal);
                    paint_user_avatar(
                        ui.painter(),
                        Pos2::new(r.left() + 50.0, r.center().y),
                        16.0,
                        &p.name,
                        p.is_group,
                        p.avatar.as_deref(),
                        &self.sticker_textures,
                        &mut self.loading_stickers,
                    );
                    let font = FontId::proportional(14.0);
                    let name = fit_text_to_width(ui, &p.name, &font, r.width() - 84.0);
                    ui.painter().text(
                        Pos2::new(r.left() + 76.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        name,
                        font,
                        pal.text_primary,
                    );
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        if on {
                            selected.remove(&p.uid);
                        } else {
                            selected.insert(p.uid.clone());
                        }
                    }
                }
            });
        if shown.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(14.0);
                ui.label(RichText::new("Không tìm thấy ai").size(13.0).color(pal.text_muted));
                ui.add_space(14.0);
            });
        }
    }

    /// Apply a finished [`PeopleOp`].
    pub(crate) fn on_people_op_done(&mut self, op: PeopleOp, result: Result<Option<String>, String>) {
        let payload = match result {
            Ok(p) => p.unwrap_or_default(),
            Err(err) => {
                if let PeopleOp::ListPending { group_id } = &op {
                    self.pending_members
                        .insert(group_id.clone(), PendingState { error: Some(err), ..Default::default() });
                    return;
                }
                if let PeopleOp::LoadList(which) = &op {
                    self.contact_lists.insert(*which, ContactListState { error: Some(err), ..Default::default() });
                    return;
                }
                self.show_toast(format!("{} thất bại: {err}", op.label()));
                return;
            }
        };
        match op {
            PeopleOp::AddMembers { group_id, members } => {
                let refused: usize = payload.parse().unwrap_or(0);
                let added = members.len().saturating_sub(refused);
                self.show_toast(match (added, refused) {
                    (n, 0) => format!("Đã mời {n} người vào nhóm"),
                    (0, _) => "Không thêm được ai: họ có thể đã ở trong nhóm hoặc chặn người lạ mời".to_string(),
                    (n, r) => format!("Đã mời {n} người, {r} người không thêm được"),
                });
                if self.fetching_group_members.insert(group_id.clone()) {
                    if let Some(tx) = WORKER_TX.get() {
                        let _ = tx.send(WorkerCmd::FetchGroupMembers { group_id });
                    }
                }
            }
            PeopleOp::SetAdmin { group_id, uid, name, admin } => {
                self.set_member_role(&group_id, &uid, if admin { "admin" } else { "member" });
                self.show_toast(if admin {
                    format!("{name} đã là phó nhóm")
                } else {
                    format!("Đã gỡ quyền phó nhóm của {name}")
                });
            }
            PeopleOp::ChangeOwner { group_id, uid, name } => {
                let me = self.user_uin.clone();
                self.set_member_role(&group_id, &me, "member");
                self.set_member_role(&group_id, &uid, "creator");
                self.show_toast(format!("{name} đã là trưởng nhóm"));
            }
            PeopleOp::ListPending { group_id } => {
                let users = serde_json::from_str(&payload).unwrap_or_default();
                self.pending_members.insert(group_id, PendingState { users, ..Default::default() });
            }
            PeopleOp::ReviewPending { group_id, uid, name, approve } => {
                if let Some(st) = self.pending_members.get_mut(&group_id) {
                    st.users.retain(|u| u.uid != uid);
                }
                self.show_toast(if approve {
                    format!("Đã duyệt {name} vào nhóm")
                } else {
                    format!("Đã từ chối {name}")
                });
            }
            PeopleOp::SetAlias { uid, alias } => {
                let alias = alias.trim().to_string();
                let thread = self.threads.iter_mut().find(|t| t.id == uid && !t.is_group);
                if alias.is_empty() {
                    self.aliases.remove(&uid);
                    if let Some(t) = thread {
                        // Let the next friend sync put the real Zalo name back.
                        t.presentation.contact_name = false;
                        if let Some(p) = self.member_index.get(&uid) {
                            t.name = p.name.clone();
                        }
                    }
                    if let Some(tx) = WORKER_TX.get() {
                        let _ = tx.send(WorkerCmd::RefreshThreads);
                    }
                    self.show_toast("Đã xóa tên gợi nhớ");
                } else {
                    if let Some(t) = thread {
                        t.name = alias.clone();
                        t.presentation.contact_name = true;
                    }
                    self.show_toast(format!("Đã đặt tên gợi nhớ: {alias}"));
                    self.aliases.insert(uid, alias);
                }
                self.persist_threads_async();
            }
            PeopleOp::LoadList(which) => {
                let items = serde_json::from_str(&payload).unwrap_or_default();
                self.contact_lists.insert(which, ContactListState { items, ..Default::default() });
            }
            PeopleOp::ContactAct { list, id, name, act } => self.on_contact_act_done(list, &id, &name, act),
            PeopleOp::SendCard { name, .. } => self.show_toast(format!("Đã gửi danh thiếp của {name}")),
            PeopleOp::LockPoll { poll_id } => {
                self.show_toast("Đã khóa bình chọn");
                if let Some(tx) = WORKER_TX.get() {
                    let _ = tx.send(WorkerCmd::FetchPoll { poll_id });
                }
            }
        }
    }

    fn set_member_role(&mut self, group_id: &str, uid: &str, role: &str) {
        if let Some(m) = self
            .group_members_map
            .get_mut(group_id)
            .and_then(|ms| ms.iter_mut().find(|m| m.id == uid))
        {
            m.role = role.to_string();
        }
    }

    /// Nicknames win over Zalo names in the chat list.
    pub(crate) fn apply_aliases(&mut self, aliases: HashMap<String, String>) {
        let mut changed = false;
        for t in self.threads.iter_mut().filter(|t| !t.is_group) {
            if let Some(a) = aliases.get(&t.id) {
                if t.name != *a || !t.presentation.contact_name {
                    t.name = a.clone();
                    t.presentation.contact_name = true;
                    changed = true;
                }
            }
        }
        self.aliases = aliases;
        if changed {
            self.persist_threads_async();
        }
    }

    /// Draw a people dialog. Returns whether it stays open.
    pub(crate) fn render_people_dialog(&mut self, ctx: &egui::Context, pal: &ThemePalette, width: f32, state: &mut PeopleUi) -> bool {
        let mut keep_open = true;
        egui::Window::new("people_dialog")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(width, 0.0))
            .frame(dialog_frame(pal))
            .show(ctx, |ui| match state {
                PeopleUi::AddMembers { group_id, query, selected } => {
                    dialog_title(ui, pal, "Thêm thành viên");
                    let inside: HashSet<String> = self
                        .group_members_map
                        .get(group_id.as_str())
                        .into_iter()
                        .flatten()
                        .map(|m| m.id.clone())
                        .collect();
                    let mut people = self.pickable_friends();
                    people.retain(|p| !inside.contains(&p.uid));
                    self.people_picker(ui, pal, "add_members_list", &people, query, selected);
                    let label = if selected.is_empty() { "Thêm".to_string() } else { format!("Thêm ({})", selected.len()) };
                    if footer(ui, pal, &label, !selected.is_empty(), &mut keep_open) {
                        self.send_people_op(PeopleOp::AddMembers {
                            group_id: group_id.clone(),
                            members: selected.iter().cloned().collect(),
                        });
                        keep_open = false;
                    }
                }
                PeopleUi::ShareCard { thread_id, is_group, query, selected } => {
                    dialog_title(ui, pal, "Gửi danh thiếp");
                    let people = self.pickable_friends();
                    self.people_picker(ui, pal, "share_card_list", &people, query, selected);
                    let label = if selected.is_empty() { "Gửi".to_string() } else { format!("Gửi ({})", selected.len()) };
                    if footer(ui, pal, &label, !selected.is_empty(), &mut keep_open) {
                        for p in people.iter().filter(|p| selected.contains(&p.uid)) {
                            self.send_people_op(PeopleOp::SendCard {
                                thread_id: thread_id.clone(),
                                is_group: *is_group,
                                uid: p.uid.clone(),
                                name: p.name.clone(),
                            });
                        }
                        keep_open = false;
                    }
                }
                PeopleUi::Alias { uid, name, alias, focus } => {
                    dialog_title(ui, pal, "Đặt tên gợi nhớ");
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Chỉ mình anh thấy tên này. Để trống để dùng lại tên Zalo của {name}."))
                                .size(13.0)
                                .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(alias)
                            .hint_text("Tên gợi nhớ")
                            .margin(Margin::symmetric(10.0, 7.0))
                            .desired_width(f32::INFINITY),
                    );
                    if std::mem::take(focus) {
                        r.request_focus();
                    }
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if footer(ui, pal, "Lưu", true, &mut keep_open) || enter {
                        self.send_people_op(PeopleOp::SetAlias { uid: uid.clone(), alias: alias.clone() });
                        keep_open = false;
                    }
                }
                PeopleUi::ConfirmOwner { group_id, uid, name } => {
                    dialog_title(ui, pal, &format!("Chuyển trưởng nhóm cho {name}?"));
                    ui.add(
                        egui::Label::new(
                            RichText::new("Anh sẽ thành thành viên thường và không tự lấy lại quyền được.")
                                .size(13.0)
                                .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                    if footer(ui, pal, "Chuyển", true, &mut keep_open) {
                        self.send_people_op(PeopleOp::ChangeOwner {
                            group_id: group_id.clone(),
                            uid: uid.clone(),
                            name: name.clone(),
                        });
                        keep_open = false;
                    }
                }
                PeopleUi::Pending { group_id } => {
                    dialog_title(ui, pal, "Chờ duyệt vào nhóm");
                    let st = self.pending_members.get(group_id.as_str()).cloned().unwrap_or_default();
                    if st.loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Đang tải…").size(13.0).color(pal.text_secondary));
                        });
                    } else if let Some(e) = &st.error {
                        ui.add(egui::Label::new(RichText::new(e).size(13.0).color(pal.danger_text)).wrap());
                    } else if st.users.is_empty() {
                        ui.label(RichText::new("Không có ai đang chờ duyệt.").size(13.0).color(pal.text_secondary));
                    }
                    egui::ScrollArea::vertical().id_salt("pending_members").max_height(320.0).min_scrolled_height((st.users.len() as f32 * 48.0).min(320.0)).show(ui, |ui| {
                        for u in &st.users {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                                paint_user_avatar(
                                    ui.painter(),
                                    r.center(),
                                    16.0,
                                    &u.name,
                                    false,
                                    u.avatar.as_deref(),
                                    &self.sticker_textures,
                                    &mut self.loading_stickers,
                                );
                                ui.label(RichText::new(truncate_chars(&u.name, 22)).size(14.0).color(pal.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let mut review = None;
                                    if settings_btn_primary(ui, "Duyệt", pal).clicked() {
                                        review = Some(true);
                                    }
                                    if settings_btn_secondary(ui, "Từ chối", pal).clicked() {
                                        review = Some(false);
                                    }
                                    if let Some(approve) = review {
                                        self.send_people_op(PeopleOp::ReviewPending {
                                            group_id: group_id.clone(),
                                            uid: u.uid.clone(),
                                            name: u.name.clone(),
                                            approve,
                                        });
                                    }
                                });
                            });
                        }
                    });
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, pal, "Đóng") {
                            keep_open = false;
                        }
                    });
                }
            });
        keep_open
    }
}

/// Cancel + confirm row. Returns whether confirm was pressed.
pub(crate) fn footer(ui: &mut egui::Ui, pal: &ThemePalette, confirm: &str, enabled: bool, keep_open: &mut bool) -> bool {
    ui.add_space(14.0);
    let mut confirmed = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        confirmed = primary_button(ui, pal.primary, pal.primary_fg, confirm, enabled);
        if secondary_button(ui, pal, "Hủy") {
            *keep_open = false;
        }
    });
    confirmed
}

/// Round checkbox used by the pickers and message selection.
pub(crate) fn paint_check_circle(p: &egui::Painter, c: Pos2, on: bool, pal: &ThemePalette) {
    if on {
        p.circle_filled(c, 9.0, pal.primary);
        p.add(egui::Shape::line(
            vec![c + Vec2::new(-4.0, 0.0), c + Vec2::new(-1.0, 3.2), c + Vec2::new(4.4, -3.2)],
            Stroke::new(1.8_f32, pal.primary_fg),
        ));
    } else {
        p.circle(c, 8.5, pal.bg_elevated, Stroke::new(1.5_f32, pal.text_muted));
    }
}
