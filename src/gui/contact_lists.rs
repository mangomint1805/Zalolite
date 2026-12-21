//! Contacts view lists that come from Zalo's servers: friend requests (received, sent,
//! suggested), group invitations and blocked people.

use super::modals::{settings_btn_primary, settings_btn_secondary};
use super::people_dialogs::PeopleOp;
use super::people_search::search_section_header;
use super::workspace::fit_text_to_width;
use super::*;
use crate::people_api::{ContactEntry, ContactList};

#[derive(Debug, Clone, Default)]
pub(crate) struct ContactListState {
    pub loading: bool,
    pub error: Option<String>,
    pub items: Vec<ContactEntry>,
}

/// What a row button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContactAct {
    Accept,
    Reject,
    AddFriend,
    Undo,
    JoinGroup,
    DeclineGroup,
    Unblock,
}

impl ZaloGuiApp {
    pub(crate) fn load_contact_list(&mut self, which: ContactList) {
        let st = self.contact_lists.entry(which).or_default();
        st.loading = true;
        st.error = None;
        self.send_people_op(PeopleOp::LoadList(which));
    }

    /// One tab of server-side lists.
    pub(crate) fn render_contact_lists(&mut self, ui: &mut egui::Ui, pal: &ThemePalette, tab: ContactsSubTab) {
        let lists: &[ContactList] = match tab {
            ContactsSubTab::FriendRequests => &[ContactList::Requests, ContactList::Sent],
            ContactsSubTab::GroupInvites => &[ContactList::GroupInvites],
            ContactsSubTab::Blocked => &[ContactList::Blocked],
            _ => return,
        };
        // Reload whenever the tab is opened; the lists change on the phone too.
        if self.contact_lists_tab != Some(tab) {
            self.contact_lists_tab = Some(tab);
            for w in lists {
                self.load_contact_list(*w);
            }
        }
        let mut act: Option<(ContactList, ContactEntry, ContactAct)> = None;
        let mut nothing = true;
        for &which in lists {
            let st = self.contact_lists.get(&which).cloned().unwrap_or_default();
            if let Some(e) = &st.error {
                nothing = false;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e).size(13.0).color(pal.danger_text));
                    if settings_btn_secondary(ui, "Thử lại", pal).clicked() {
                        self.load_contact_list(which);
                    }
                });
            }
            if st.loading && st.items.is_empty() {
                nothing = false;
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Đang tải…").size(13.0).color(pal.text_secondary));
                });
            }
            let (suggested, main): (Vec<_>, Vec<_>) = st.items.into_iter().partition(|e| e.suggested);
            let title = match which {
                ContactList::Requests => "Lời mời đã nhận",
                ContactList::Sent => "Lời mời đã gửi",
                ContactList::GroupInvites => "Lời mời vào nhóm",
                ContactList::Blocked => "Đang chặn",
            };
            for (title, rows) in [(title, main), ("Gợi ý kết bạn", suggested)] {
                if rows.is_empty() {
                    continue;
                }
                nothing = false;
                search_section_header(ui, pal, title, rows.len());
                for e in rows {
                    let acts: &[(ContactAct, &str)] = match which {
                        ContactList::Requests if e.suggested => &[(ContactAct::AddFriend, "Kết bạn")],
                        ContactList::Requests => &[(ContactAct::Accept, "Đồng ý"), (ContactAct::Reject, "Từ chối")],
                        ContactList::Sent => &[(ContactAct::Undo, "Thu hồi")],
                        ContactList::GroupInvites => {
                            &[(ContactAct::JoinGroup, "Tham gia"), (ContactAct::DeclineGroup, "Từ chối")]
                        }
                        ContactList::Blocked => &[(ContactAct::Unblock, "Bỏ chặn")],
                    };
                    if let Some(a) = self.contact_row(ui, pal, &e, which == ContactList::GroupInvites, acts) {
                        act = Some((which, e, a));
                    }
                }
                ui.add_space(8.0);
            }
        }
        if nothing {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.label(
                    RichText::new(match tab {
                        ContactsSubTab::Blocked => "Anh chưa chặn ai.",
                        ContactsSubTab::GroupInvites => "Không có lời mời vào nhóm nào.",
                        _ => "Không có lời mời kết bạn nào.",
                    })
                    .size(14.0)
                    .color(pal.text_muted),
                );
            });
        }
        if let Some((which, e, a)) = act {
            self.send_people_op(PeopleOp::ContactAct { list: which, id: e.id, name: e.name, act: a });
        }
    }

    fn contact_row(
        &mut self,
        ui: &mut egui::Ui,
        pal: &ThemePalette,
        e: &ContactEntry,
        is_group: bool,
        acts: &[(ContactAct, &str)],
    ) -> Option<ContactAct> {
        let mut out = None;
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 60.0), Sense::click());
        if !ui.is_rect_visible(r) {
            return None;
        }
        if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::same(8.0), pal.bg_hover);
        }
        paint_user_avatar(
            ui.painter(),
            Pos2::new(r.left() + 32.0, r.center().y),
            21.0,
            &e.name,
            is_group,
            e.avatar.as_deref(),
            &self.sticker_textures,
            &mut self.loading_stickers,
        );
        let btns = r.with_min_x(r.right() - 104.0 * acts.len() as f32).shrink2(Vec2::new(8.0, 0.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(btns).layout(Layout::right_to_left(Align::Center)), |ui| {
            for (i, (a, label)) in acts.iter().enumerate() {
                let main = i == 0 && !matches!(a, ContactAct::Undo | ContactAct::Unblock);
                let b = if main {
                    settings_btn_primary(ui, *label, pal)
                } else {
                    settings_btn_secondary(ui, *label, pal)
                };
                if b.clicked() {
                    out = Some(*a);
                }
            }
        });
        let x = r.left() + 66.0;
        let w = (btns.left() - x - 8.0).max(40.0);
        let font = FontId::proportional(14.0);
        let name = fit_text_to_width(ui, &e.name, &font, w);
        let has_note = !e.note.is_empty();
        ui.painter().text(
            Pos2::new(x, r.center().y - if has_note { 10.0 } else { 0.0 }),
            egui::Align2::LEFT_CENTER,
            name,
            font,
            pal.text_primary,
        );
        if has_note {
            let font = FontId::proportional(13.0);
            let note = fit_text_to_width(ui, &e.note.replace('\n', " "), &font, w);
            ui.painter().text(
                Pos2::new(x, r.center().y + 10.0),
                egui::Align2::LEFT_CENTER,
                note,
                font,
                pal.text_secondary,
            );
        }
        if !is_group && out.is_none() && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open_person_sheet(e.id.clone(), e.name.clone(), e.avatar.clone(), String::new());
        }
        out
    }

    /// Apply a finished row action: drop the row and refresh what it changed.
    pub(crate) fn on_contact_act_done(&mut self, list: ContactList, id: &str, name: &str, act: ContactAct) {
        if let Some(st) = self.contact_lists.get_mut(&list) {
            st.items.retain(|e| e.id != id);
        }
        self.show_toast(match act {
            ContactAct::Accept => format!("Đã kết bạn với {name}"),
            ContactAct::Reject => format!("Đã từ chối {name}"),
            ContactAct::AddFriend => format!("Đã gửi lời mời kết bạn tới {name}"),
            ContactAct::Undo => format!("Đã thu hồi lời mời tới {name}"),
            ContactAct::JoinGroup => format!("Đã tham gia {name}"),
            ContactAct::DeclineGroup => format!("Đã từ chối vào {name}"),
            ContactAct::Unblock => format!("Đã bỏ chặn {name}"),
        });
        match act {
            ContactAct::Accept | ContactAct::JoinGroup => {
                if let Some(tx) = WORKER_TX.get() {
                    let _ = tx.send(WorkerCmd::RefreshThreads);
                }
            }
            ContactAct::AddFriend => self.load_contact_list(ContactList::Sent),
            _ => {}
        }
    }
}

/// Run one row action.
pub(crate) async fn run_contact_act(s: &crate::session::Session, id: &str, act: ContactAct) -> anyhow::Result<()> {
    use crate::{chat, people_api};
    let resp = match act {
        ContactAct::Accept => chat::accept_friend_request(s, id).await?,
        ContactAct::Reject => chat::reject_friend_request(s, id).await?,
        ContactAct::AddFriend => chat::send_friend_request(s, id, "Xin chào, mình kết bạn nhé!").await?,
        ContactAct::Undo => chat::undo_friend_request(s, id).await?,
        ContactAct::Unblock => chat::set_user_blocked(s, id, false).await?,
        ContactAct::JoinGroup => return people_api::answer_group_invite(s, id, true).await,
        ContactAct::DeclineGroup => return people_api::answer_group_invite(s, id, false).await,
    };
    chat::board_reject_nonzero(resp).map(drop)
}
