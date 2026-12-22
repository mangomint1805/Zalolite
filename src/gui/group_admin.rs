//! Group creation and management dialogs: create, rename, invite link, remove member, disband.
//!
//! The UI only collects input and confirmation; every network call goes through
//! [`WorkerCmd::GroupAdmin`] and the result comes back as [`GuiEvent::GroupAdminDone`].

use std::collections::BTreeSet;

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Key, Layout, Margin, RichText, Rounding, Stroke, Vec2,
};

use super::theme::ThemePalette;
use super::worker::{WorkerCmd, WORKER_TX};
use super::ZaloGuiApp;
use crate::chat::GroupLinkAction;

/// A group-management request for the worker.
#[derive(Debug, Clone)]
pub(crate) enum GroupAdminOp {
    Create { name: String, members: Vec<String> },
    Rename { group_id: String, name: String },
    Kick { group_id: String, member_id: String, member_name: String },
    Disperse { group_id: String },
    Link { group_id: String, action: GroupLinkAction },
    /// Zalo's server-side `Nhắc hẹn` in a chat (group or 1-1).
    CreateReminder { thread_id: String, is_group: bool, title: String, start_ms: i64, repeat: i32 },
    CreatePoll { group_id: String, question: String, options: Vec<String>, multi: bool, allow_add: bool, anonymous: bool },
    Block { uid: String, name: String, blocked: bool },
    Unfriend { uid: String, name: String },
    People(super::people_dialogs::PeopleOp),
    Work(super::work_dialogs::WorkOp),
}

/// Run one [`GroupAdminOp`]; `Ok` carries the new group ID or the current invite link.
pub(crate) async fn run_group_admin_op(
    s: &crate::session::Session,
    op: &GroupAdminOp,
) -> anyhow::Result<Option<String>> {
    match op {
        GroupAdminOp::Create { name, members } => {
            crate::chat::create_group(s, name, members).await.map(Some)
        }
        GroupAdminOp::Rename { group_id, name } => {
            crate::chat::rename_group(s, group_id, name).await.map(|_| None)
        }
        GroupAdminOp::Kick { group_id, member_id, .. } => {
            crate::chat::remove_group_members(s, group_id, std::slice::from_ref(member_id))
                .await
                .map(|_| None)
        }
        GroupAdminOp::Disperse { group_id } => {
            crate::chat::disperse_group(s, group_id).await.map(|_| None)
        }
        GroupAdminOp::Link { group_id, action } => crate::chat::group_link(s, group_id, *action).await,
        GroupAdminOp::CreateReminder { thread_id, is_group, title, start_ms, repeat } => {
            crate::chat::create_reminder(s, thread_id, *is_group, title, *start_ms, *repeat)
                .await
                .map(|_| None)
        }
        GroupAdminOp::CreatePoll { group_id, question, options, multi, allow_add, anonymous } => {
            crate::chat::create_poll(s, group_id, question, options, *multi, *allow_add, *anonymous)
                .await
                .map(|_| None)
        }
        GroupAdminOp::Block { uid, blocked, .. } => {
            crate::chat::set_user_blocked(s, uid, *blocked).await.map(|_| None)
        }
        GroupAdminOp::Unfriend { uid, .. } => crate::chat::remove_friend(s, uid).await.map(|_| None),
        GroupAdminOp::People(op) => super::people_dialogs::run_people_op(s, op).await,
        GroupAdminOp::Work(op) => super::work_dialogs::run_work_op(s, op).await,
    }
}

/// Which group dialog is open.
#[derive(Debug, Clone, Default)]
pub(crate) enum GroupAdminUi {
    #[default]
    Closed,
    Create {
        name: String,
        query: String,
        selected: BTreeSet<String>,
    },
    Rename {
        group_id: String,
        name: String,
    },
    Link {
        group_id: String,
        group_name: String,
    },
    ConfirmDisperse {
        group_id: String,
        group_name: String,
    },
    ConfirmKick {
        group_id: String,
        member_id: String,
        member_name: String,
    },
    Reminder {
        thread_id: String,
        is_group: bool,
        title: String,
        when: String,
        repeat: i32,
        error: Option<String>,
    },
    Poll {
        group_id: String,
        question: String,
        options: Vec<String>,
        multi: bool,
        allow_add: bool,
        anonymous: bool,
    },
    ConfirmBlock {
        uid: String,
        name: String,
        block: bool,
    },
    ConfirmUnfriend {
        uid: String,
        name: String,
    },
    People(super::people_dialogs::PeopleUi),
    Work(super::work_dialogs::WorkUi),
}

/// Invite-link state per group shown in the link dialog.
#[derive(Debug, Clone, Default)]
pub(crate) struct GroupLinkState {
    pub loading: bool,
    pub link: Option<String>,
    pub error: Option<String>,
}

pub(super) fn send_op(op: GroupAdminOp) {
    if let Some(tx) = WORKER_TX.get() {
        let _ = tx.send(WorkerCmd::GroupAdmin(op));
    }
}

pub(super) fn dialog_frame(pal: &ThemePalette) -> egui::Frame {
    egui::Frame::none()
        .fill(pal.bg_elevated)
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(Margin::same(18.0))
}

pub(super) fn secondary_button(ui: &mut egui::Ui, pal: &ThemePalette, text: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(text).color(pal.text_primary))
            .fill(pal.bg_input)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(88.0, 32.0)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

pub(super) fn primary_button(ui: &mut egui::Ui, fill: Color32, fg: Color32, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(fg).family(crate::gui::theme::font_family_semibold()))
            .fill(fill)
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(104.0, 32.0)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

impl ZaloGuiApp {
    /// Open the link dialog and load the current invite link.
    pub(super) fn open_group_link_dialog(&mut self, group_id: String, group_name: String) {
        self.group_links.insert(
            group_id.clone(),
            GroupLinkState {
                loading: true,
                ..Default::default()
            },
        );
        send_op(GroupAdminOp::Link {
            group_id: group_id.clone(),
            action: GroupLinkAction::Detail,
        });
        self.group_admin_ui = GroupAdminUi::Link {
            group_id,
            group_name,
        };
    }

    /// Apply a finished [`GroupAdminOp`] to local state and tell the user.
    pub(super) fn on_group_admin_done(&mut self, op: GroupAdminOp, result: Result<Option<String>, String>) {
        match (op, result) {
            (GroupAdminOp::People(op), result) => self.on_people_op_done(op, result),
            (GroupAdminOp::Work(op), result) => self.on_work_op_done(op, result),
            (GroupAdminOp::Link { group_id, .. }, Ok(link)) => {
                self.group_links.insert(
                    group_id,
                    GroupLinkState {
                        loading: false,
                        link,
                        error: None,
                    },
                );
            }
            (GroupAdminOp::Link { group_id, .. }, Err(err)) => {
                self.group_links.insert(
                    group_id,
                    GroupLinkState {
                        loading: false,
                        link: None,
                        error: Some(err),
                    },
                );
            }
            (GroupAdminOp::Create { name, .. }, Ok(_)) => {
                let label = if name.trim().is_empty() { "nhóm mới".to_string() } else { format!("nhóm \"{}\"", name.trim()) };
                self.show_toast(format!("Đã tạo {label}"));
                if let Some(tx) = WORKER_TX.get() {
                    let _ = tx.send(WorkerCmd::RefreshThreads);
                }
            }
            (GroupAdminOp::Rename { group_id, name }, Ok(_)) => {
                if let Some(t) = self.threads.iter_mut().find(|t| t.id == group_id) {
                    t.name = name.trim().to_string();
                }
                self.persist_threads_async();
                self.show_toast("Đã đổi tên nhóm");
            }
            (GroupAdminOp::Kick { group_id, member_id, member_name }, Ok(_)) => {
                if let Some(list) = self.group_members_map.get_mut(&group_id) {
                    list.retain(|m| m.id != member_id);
                }
                self.show_toast(format!("Đã xóa {member_name} khỏi nhóm"));
            }
            (GroupAdminOp::Disperse { group_id }, Ok(_)) => {
                if let Some(pos) = self.threads.iter().position(|t| t.id == group_id) {
                    self.threads.remove(pos);
                    if self.selected_thread_index >= self.threads.len() && !self.threads.is_empty() {
                        self.selected_thread_index = self.threads.len() - 1;
                    }
                }
                self.persist_threads_async();
                self.show_toast("Đã giải tán nhóm");
            }
            (GroupAdminOp::CreateReminder { title, .. }, Ok(_)) => {
                self.show_toast(format!("⏰ Đã tạo nhắc hẹn \"{}\"", title.trim()));
            }
            (GroupAdminOp::CreatePoll { .. }, Ok(_)) => self.show_toast("📊 Đã tạo bình chọn"),
            (GroupAdminOp::Block { uid, name, blocked }, Ok(_)) => {
                if let Some(st) = self.contact_lists.get_mut(&crate::people_api::ContactList::Blocked) {
                    st.items.retain(|e| e.id != uid);
                    if blocked {
                        st.items.push(crate::people_api::ContactEntry { id: uid, name: name.clone(), ..Default::default() });
                    }
                }
                self.show_toast(if blocked {
                    format!("Đã chặn tin nhắn từ {name}")
                } else {
                    format!("Đã bỏ chặn {name}")
                });
            }
            (GroupAdminOp::Unfriend { name, .. }, Ok(_)) => {
                self.show_toast(format!("Đã hủy kết bạn với {name}"));
            }
            (op, Err(err)) => {
                let what = match op {
                    GroupAdminOp::CreateReminder { .. } => "Tạo nhắc hẹn",
                    GroupAdminOp::CreatePoll { .. } => "Tạo bình chọn",
                    GroupAdminOp::Block { blocked: true, .. } => "Chặn",
                    GroupAdminOp::Block { .. } => "Bỏ chặn",
                    GroupAdminOp::Unfriend { .. } => "Hủy kết bạn",
                    GroupAdminOp::Create { .. } => "Tạo nhóm",
                    GroupAdminOp::Rename { .. } => "Đổi tên nhóm",
                    GroupAdminOp::Kick { .. } => "Xóa thành viên",
                    GroupAdminOp::Disperse { .. } => "Giải tán nhóm",
                    GroupAdminOp::Link { .. } => "Link nhóm",
                    GroupAdminOp::People(_) | GroupAdminOp::Work(_) => "Thao tác",
                };
                self.show_toast(format!("{what} thất bại: {err}"));
            }
        }
    }

    /// Take the account's labels from Zalo as the source of truth for "Phân loại".
    pub(super) fn apply_conv_labels(&mut self, labels: crate::chat::ConvLabels) {
        let views = labels.views();
        if !views.is_empty() {
            let names: std::collections::HashMap<i64, String> =
                views.iter().map(|v| (v.id, v.name.clone())).collect();
            let mut map = std::collections::HashMap::new();
            for t in &self.threads {
                let key = crate::chat::conv_label_key(&t.id, t.is_group);
                if let Some(name) = labels.label_of(&key).and_then(|id| names.get(&id)) {
                    map.insert(t.id.clone(), name.clone());
                }
            }
            if map != self.settings.thread_labels {
                self.settings.thread_labels = map;
                self.settings.save();
            }
        }
        self.conv_labels = Some(labels);
    }

    /// Draw whichever group dialog is open.
    pub(super) fn render_group_admin_dialogs(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let width = (ctx.screen_rect().width() - 32.0).clamp(280.0, 420.0);
        let mut state = std::mem::take(&mut self.group_admin_ui);
        let mut keep_open = !ctx.input(|i| i.key_pressed(Key::Escape));
        if !matches!(state, GroupAdminUi::Closed) {
            // Dim everything behind the dialog.
            ctx.layer_painter(egui::LayerId::new(egui::Order::PanelResizeLine, egui::Id::new("group_admin_scrim")))
                .rect_filled(ctx.screen_rect(), Rounding::ZERO, Color32::from_black_alpha(90));
        }
        match &mut state {
            GroupAdminUi::Closed => keep_open = false,
            GroupAdminUi::People(people) => keep_open &= self.render_people_dialog(ctx, pal, width, people),
            GroupAdminUi::Work(work) => keep_open &= self.render_work_dialog(ctx, pal, work),
            GroupAdminUi::Create { name, query, selected } => {
                let friends = self.pickable_friends();
                egui::Window::new("Tạo nhóm")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(RichText::new("Tạo nhóm").size(16.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_primary));
                        ui.add_space(8.0);
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("Tên nhóm (để trống: Zalo tự đặt)")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        self.people_picker(ui, pal, "group_create_members", &friends, query, selected);
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(format!("Đã chọn {} người", selected.len()))
                                .size(13.0)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_button(ui, pal.primary, pal.primary_fg, "Tạo nhóm", !selected.is_empty()) {
                                    send_op(GroupAdminOp::Create {
                                        name: name.trim().to_string(),
                                        members: selected.iter().cloned().collect(),
                                    });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::Rename { group_id, name } => {
                egui::Window::new("Đổi tên nhóm")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(RichText::new("Đổi tên nhóm").size(16.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_primary));
                        ui.add_space(8.0);
                        let resp = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ok = !name.trim().is_empty();
                                if (primary_button(ui, pal.primary, pal.primary_fg, "Lưu", ok) || enter) && ok {
                                    send_op(GroupAdminOp::Rename {
                                        group_id: group_id.clone(),
                                        name: name.trim().to_string(),
                                    });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::Link { group_id, group_name } => {
                let st = self.group_links.get(group_id.as_str()).cloned().unwrap_or_default();
                egui::Window::new("Link tham gia nhóm")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new(format!("Link tham gia \"{group_name}\""))
                                .size(15.0)
                                .family(crate::gui::theme::font_family_semibold())
                                .color(pal.text_primary),
                        );
                        ui.add_space(10.0);
                        if st.loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Đang tải…").color(pal.text_secondary));
                            });
                        } else if let Some(err) = &st.error {
                            ui.label(RichText::new(err).color(pal.danger_text));
                        } else if let Some(link) = &st.link {
                            ui.label(RichText::new(link).monospace().color(pal.link_text));
                        } else {
                            ui.label(RichText::new("Nhóm đang tắt link tham gia.").color(pal.text_secondary));
                        }
                        ui.add_space(12.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(link) = st.link.as_ref().filter(|_| !st.loading) {
                                if primary_button(ui, pal.primary, pal.primary_fg, "Sao chép", true) {
                                    ui.output_mut(|o| o.copied_text = link.clone());
                                    keep_open = false;
                                    self.show_toast("Đã sao chép link nhóm");
                                }
                            }
                            let enabled = !st.loading;
                            let renew_label = if st.link.is_some() { "Tạo link mới" } else { "Bật link" };
                            if ui.add_enabled(enabled, egui::Button::new(renew_label)).clicked() {
                                self.group_links.insert(group_id.clone(), GroupLinkState { loading: true, ..Default::default() });
                                send_op(GroupAdminOp::Link { group_id: group_id.clone(), action: GroupLinkAction::Renew });
                            }
                            if st.link.is_some()
                                && ui
                                    .add_enabled(enabled, egui::Button::new(RichText::new("Tắt link").color(pal.danger_text)))
                                    .clicked()
                            {
                                self.group_links.insert(group_id.clone(), GroupLinkState { loading: true, ..Default::default() });
                                send_op(GroupAdminOp::Link { group_id: group_id.clone(), action: GroupLinkAction::Disable });
                            }
                            if secondary_button(ui, pal, "Đóng") {
                                keep_open = false;
                            }
                        });
                    });
            }
            GroupAdminUi::ConfirmDisperse { group_id, group_name } => {
                egui::Window::new("Giải tán nhóm")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new(format!("Giải tán nhóm \"{group_name}\"?"))
                                .size(14.0)
                                .family(crate::gui::theme::font_family_semibold())
                                .color(pal.text_primary),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Mọi thành viên sẽ bị xóa khỏi nhóm và tin nhắn nhóm sẽ mất. Chỉ trưởng nhóm làm được. Không thể hoàn tác.",
                            )
                            .size(13.0)
                            .color(pal.text_secondary),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_button(ui, pal.danger, Color32::WHITE, "Giải tán", true) {
                                    send_op(GroupAdminOp::Disperse { group_id: group_id.clone() });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::ConfirmKick { group_id, member_id, member_name } => {
                egui::Window::new("Xóa thành viên")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new(format!("Xóa {member_name} khỏi nhóm?"))
                                .size(14.0)
                                .family(crate::gui::theme::font_family_semibold())
                                .color(pal.text_primary),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_button(ui, pal.danger, Color32::WHITE, "Xóa khỏi nhóm", true) {
                                    send_op(GroupAdminOp::Kick {
                                        group_id: group_id.clone(),
                                        member_id: member_id.clone(),
                                        member_name: member_name.clone(),
                                    });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::Reminder { thread_id, is_group, title, when, repeat, error } => {
                egui::Window::new("Tạo nhắc hẹn")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(RichText::new("Tạo nhắc hẹn").size(16.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_primary));
                        ui.label(
                            RichText::new("Lưu trên máy chủ Zalo: tới giờ cả cuộc trò chuyện được nhắc, dù máy tính tắt.")
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::TextEdit::singleline(title)
                                .hint_text("Nội dung nhắc (vd: Nộp bài Mock test 1)")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::singleline(when)
                                .hint_text("Thời gian: 21:00, +2h, 12/12/2026 08:00")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Lặp lại:").size(13.0).color(pal.text_secondary));
                            for (v, label) in [(0, "Không"), (1, "Hằng ngày"), (2, "Hằng tuần"), (3, "Hằng tháng")] {
                                ui.selectable_value(repeat, v, label);
                            }
                        });
                        let now = crate::login::unix_now() as i64;
                        let parsed = crate::scheduler::parse_custom_schedule_input(when, now);
                        if let Ok(ts) = &parsed {
                            ui.label(
                                RichText::new(format!("→ {}", crate::scheduler::format_schedule_time(*ts)))
                                    .size(13.0)
                                    .color(pal.primary_hover),
                            );
                        }
                        if let Some(e) = error {
                            ui.label(RichText::new(e.as_str()).size(13.0).color(pal.danger));
                        }
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ok = !title.trim().is_empty();
                                if primary_button(ui, pal.primary, pal.primary_fg, "Tạo nhắc hẹn", ok) {
                                    match parsed {
                                        Ok(ts) if ts > now => {
                                            send_op(GroupAdminOp::CreateReminder {
                                                thread_id: thread_id.clone(),
                                                is_group: *is_group,
                                                title: title.trim().to_string(),
                                                start_ms: ts * 1000,
                                                repeat: *repeat,
                                            });
                                            keep_open = false;
                                        }
                                        Ok(_) => *error = Some("Thời gian phải ở tương lai".into()),
                                        Err(e) => *error = Some(e),
                                    }
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::Poll { group_id, question, options, multi, allow_add, anonymous } => {
                egui::Window::new("Tạo bình chọn")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(RichText::new("Tạo bình chọn").size(16.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_primary));
                        ui.add_space(8.0);
                        ui.add(
                            egui::TextEdit::singleline(question)
                                .hint_text("Đặt câu hỏi bình chọn")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        let mut remove: Option<usize> = None;
                        for (i, opt) in options.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(opt)
                                        .hint_text(format!("Lựa chọn {}", i + 1))
                                        .desired_width(ui.available_width() - 30.0),
                                );
                                if ui.small_button("✕").on_hover_text("Bỏ lựa chọn này").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            if options.len() > 2 {
                                options.remove(i);
                            }
                        }
                        if options.len() < 30 && ui.button("+ Thêm lựa chọn").clicked() {
                            options.push(String::new());
                        }
                        ui.add_space(6.0);
                        ui.checkbox(multi, "Cho chọn nhiều phương án");
                        ui.checkbox(allow_add, "Cho thành viên thêm phương án");
                        ui.checkbox(anonymous, "Ẩn người bình chọn");
                        let filled: Vec<String> = {
                            let mut v: Vec<String> = Vec::new();
                            for o in options.iter().map(|o| o.trim()).filter(|o| !o.is_empty()) {
                                if !v.iter().any(|x| x == o) {
                                    v.push(o.to_string());
                                }
                            }
                            v
                        };
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ok = !question.trim().is_empty() && filled.len() >= 2;
                                if primary_button(ui, pal.primary, pal.primary_fg, "Tạo bình chọn", ok) {
                                    send_op(GroupAdminOp::CreatePoll {
                                        group_id: group_id.clone(),
                                        question: question.trim().to_string(),
                                        options: filled.clone(),
                                        multi: *multi,
                                        allow_add: *allow_add,
                                        anonymous: *anonymous,
                                    });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::ConfirmBlock { uid, name, block } => {
                let title = if *block { format!("Chặn tin nhắn từ {name}?") } else { format!("Bỏ chặn {name}?") };
                egui::Window::new("Chặn")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(RichText::new(&title).size(14.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_primary));
                        if *block {
                            ui.label(
                                RichText::new("Người này sẽ không nhắn tin hay gọi cho anh được nữa.")
                                    .size(13.0)
                                    .color(pal.text_secondary),
                            );
                        }
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (fill, label) = if *block { (pal.danger, "Chặn") } else { (pal.primary, "Bỏ chặn") };
                                if primary_button(ui, fill, Color32::WHITE, label, true) {
                                    send_op(GroupAdminOp::Block { uid: uid.clone(), name: name.clone(), blocked: *block });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            GroupAdminUi::ConfirmUnfriend { uid, name } => {
                egui::Window::new("Hủy kết bạn")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .fixed_size(Vec2::new(width, 0.0))
                    .frame(dialog_frame(pal))
                    .show(ctx, |ui| {
                        ui.label(RichText::new(format!("Hủy kết bạn với {name}?")).size(14.0).family(crate::gui::theme::font_family_semibold()).color(pal.text_primary));
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, pal, "Hủy") {
                                keep_open = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_button(ui, pal.danger, Color32::WHITE, "Hủy kết bạn", true) {
                                    send_op(GroupAdminOp::Unfriend { uid: uid.clone(), name: name.clone() });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
        }
        if keep_open {
            // A handler above may have opened a different dialog; keep that one.
            if matches!(self.group_admin_ui, GroupAdminUi::Closed) {
                self.group_admin_ui = state;
            }
        }
    }
}
