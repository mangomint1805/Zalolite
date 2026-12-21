//! "Chọn nhiều tin nhắn": pick several messages of one chat, then copy, share or delete them.

use std::collections::BTreeSet;

use super::people_dialogs::paint_check_circle;
use super::*;

/// Messages picked in one chat. Empty `thread_id` means selection mode is off.
#[derive(Debug, Clone, Default)]
pub(crate) struct MessageSelection {
    thread_id: String,
    ids: BTreeSet<String>,
}

impl MessageSelection {
    pub(crate) fn start(&mut self, thread_id: &str, msg_id: &str) {
        self.thread_id = thread_id.to_string();
        self.ids = BTreeSet::from([msg_id.to_string()]);
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn active_in(&self, thread_id: &str) -> bool {
        !self.thread_id.is_empty() && self.thread_id == thread_id
    }

    pub(crate) fn contains_all(&self, ids: &[String]) -> bool {
        ids.iter().all(|i| self.ids.contains(i))
    }

    /// Toggle one row; an album row carries every photo it shows.
    pub(crate) fn toggle(&mut self, ids: Vec<String>) {
        if self.contains_all(&ids) {
            for i in &ids {
                self.ids.remove(i);
            }
        } else {
            self.ids.extend(ids);
        }
    }
}

/// Text of the picked messages. Names are added only when more than one person is quoted.
pub(crate) fn copy_text_of(msgs: &[ChatMessage]) -> String {
    let who = |m: &ChatMessage| if m.is_outgoing { "Tôi".to_string() } else { m.sender.trim().to_string() };
    let several = msgs.iter().map(who).collect::<BTreeSet<_>>().len() > 1;
    msgs.iter()
        .map(|m| if several { format!("{}: {}", who(m), m.text.trim()) } else { m.text.trim().to_string() })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cover a message row while selecting: tint, checkbox on the free side, one click target.
pub(crate) fn render_select_row(ui: &mut egui::Ui, row: Rect, msg: &ChatMessage, on: bool, pal: &ThemePalette) -> bool {
    let clip = ui.clip_rect();
    let r = Rect::from_x_y_ranges(clip.x_range(), row.y_range());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let resp = ui.interact(r, Id::new(("select_msg", &msg.id)), Sense::click());
    if on {
        ui.painter().rect_filled(r, Rounding::ZERO, pal.primary.gamma_multiply(0.10));
    } else if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::ZERO, pal.primary.gamma_multiply(0.05));
    }
    let x = if msg.is_outgoing { clip.left() + 32.0 } else { clip.right() - 32.0 };
    paint_check_circle(ui.painter(), Pos2::new(x, r.center().y), on, pal);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

impl ZaloGuiApp {
    /// Action bar floating over the bottom of the message list while selecting.
    pub(crate) fn render_select_bar(&mut self, ui: &mut egui::Ui, area: Rect, thread_id: &str, is_group: bool, pal: &ThemePalette) {
        if !self.select_msgs.active_in(thread_id) {
            return;
        }
        // The share dialog closes on Escape by itself.
        if self.forward_msg.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.select_msgs.clear();
            return;
        }
        let picked: Vec<ChatMessage> = self
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| t.messages.iter().filter(|m| self.select_msgs.ids.contains(&m.id)).cloned().collect())
            .unwrap_or_default();
        let any = !picked.is_empty();
        let (mut copy, mut share, mut delete, mut cancel) = (false, false, false, false);
        egui::Area::new(Id::new("select_msgs_bar"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(Pos2::new(area.center().x, area.bottom() - 10.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::none()
                    .fill(pal.bg_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .rounding(Rounding::same(12.0))
                    .shadow(ui.visuals().popup_shadow)
                    .inner_margin(Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            // Same height as the buttons, so the row stays on one line.
                            let (r, _) = ui.allocate_exact_size(Vec2::new(82.0, 30.0), Sense::hover());
                            ui.painter().text(
                                r.left_center(),
                                egui::Align2::LEFT_CENTER,
                                format!("Đã chọn {}", picked.len()),
                                FontId::proportional(13.0),
                                pal.text_primary,
                            );
                            let btn = |ui: &mut egui::Ui, icon: &str, label: &str, color: Color32, on: bool| {
                                ui.add_enabled(
                                    on,
                                    egui::Button::new(RichText::new(format!("{icon} {label}")).size(13.0).color(color))
                                        .fill(pal.bg_hover)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(0.0, 30.0)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            };
                            share = btn(ui, lucide::FORWARD, "Chia sẻ", pal.text_primary, any);
                            copy = btn(ui, lucide::COPY, "Copy", pal.text_primary, any);
                            delete = btn(ui, lucide::TRASH_2, "Xóa ở phía tôi", pal.danger_text, any);
                            cancel = btn(ui, lucide::X, "Hủy", pal.text_secondary, true);
                        });
                    });
            });
        if copy {
            ui.ctx().copy_text(copy_text_of(&picked));
            self.show_toast(format!("Đã copy {} tin nhắn", picked.len()));
            self.select_msgs.clear();
        } else if share {
            let mut rest = picked.into_iter();
            self.forward_msg = rest.next();
            self.forward_more = rest.collect();
            self.forward_filter.clear();
            self.forward_tab = 0;
            self.forward_category = None;
            self.forward_selected_ids.clear();
            self.forward_note.clear();
            self.select_msgs.clear();
        } else if delete {
            if let Some(tx) = WORKER_TX.get() {
                for msg in picked {
                    let _ = tx.send(WorkerCmd::DeleteForMe { to_id: thread_id.to_string(), is_group, msg });
                }
            }
            self.select_msgs.clear();
        } else if cancel {
            self.select_msgs.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, sender: &str, text: &str, out: bool) -> ChatMessage {
        ChatMessage { id: id.into(), sender: sender.into(), text: text.into(), is_outgoing: out, ..Default::default() }
    }

    #[test]
    fn copy_names_only_when_mixed() {
        let a = msg("1", "An", "xin chào ", false);
        let b = msg("2", "", "ừ", true);
        assert_eq!(copy_text_of(&[a.clone()]), "xin chào");
        assert_eq!(copy_text_of(&[a, b]), "An: xin chào\nTôi: ừ");
    }

    #[test]
    fn album_rows_toggle_together() {
        let mut s = MessageSelection::default();
        s.start("t", "1");
        s.toggle(vec!["1".into(), "2".into()]);
        assert!(s.contains_all(&["1".into(), "2".into()]));
        s.toggle(vec!["1".into(), "2".into()]);
        assert!(!s.contains_all(&["1".into()]));
        assert!(s.active_in("t") && !s.active_in("u"));
    }
}
