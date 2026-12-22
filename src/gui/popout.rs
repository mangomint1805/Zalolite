//! A chat in its own window ("Mở cửa sổ riêng").
//!
//! The window runs the same chat screen as the main one, without the navigation rail and chat
//! list. That screen reads and writes the per-chat fields of [`ZaloGuiApp`], so each window owns
//! a second set of them ([`ChatView`]) that is swapped in while it draws.

use super::*;

macro_rules! chat_view {
    ($($field:ident: $ty:ty),* $(,)?) => {
        /// Everything on screen that belongs to one open chat rather than to the account.
        #[derive(Default)]
        pub(super) struct ChatView { $($field: $ty),* }

        impl ZaloGuiApp {
            fn swap_chat_view(&mut self, v: &mut ChatView) {
                $(std::mem::swap(&mut self.$field, &mut v.$field);)*
            }
        }
    };
}

chat_view! {
    input_message: String,
    replying_to: Option<ChatMessage>,
    editing_message: Option<EditingMessage>,
    pending_attachments: Vec<attachments::PendingAttachment>,
    composer_urgency: u8,
    composer_mention_picks: Vec<(String, String)>,
    composer_mention_selected: usize,
    composer_sticker_selected: Option<usize>,
    composer_focus_pending: bool,
    dismissed_mention_suggest_for: String,
    dismissed_sticker_suggest_for: String,
    dismissed_link_preview_for: String,
    last_composer_text: String,
    measured_composer_h: f32,
    sticker_picker_open: bool,
    forward_msg: Option<ChatMessage>,
    forward_more: Vec<ChatMessage>,
    forward_filter: String,
    forward_tab: u8,
    forward_category: Option<String>,
    forward_selected_ids: Vec<String>,
    forward_note: String,
    select_msgs: message_select::MessageSelection,
    mention_profile_sheet: Option<MentionProfileSheet>,
    sheet_profile_requested: String,
    unread_jump: Option<(String, String, usize)>,
    reactions_dialog: Option<(String, String)>,
    reactions_tab: Option<i32>,
    filter_starred_only: bool,
    image_viewer: Option<ImageViewerModal>,
    video_player: Option<VideoPlayerModal>,
    doc_viewer: Option<(String, String, String)>,
    info_drawer_open: bool,
    in_chat_search_open: bool,
    in_chat_search_query: String,
    in_chat_search_focus_pending: bool,
    vanish_picker_open: bool,
    group_admin_ui: group_admin::GroupAdminUi,
    pending_delete_thread: Option<(usize, String, String, bool, String)>,
    pending_leave_group: Option<(usize, String, String)>,
    edit_history_open: Option<(String, String)>,
    schedule_modal_open: bool,
    remind_pick_msg: Option<(String, String, String)>,
    remind_custom_open: bool,
    remind_custom_input: String,
    reminder_modal_open: bool,
    chat_render_window: (String, usize),
    quote_jump: Option<QuoteJump>,
    force_scroll_to_bottom: bool,
    last_sidebar_rail: bool,
    contacts_view_open: bool,
    feed_modal_open: bool,
}

pub(super) struct ChatPopout {
    thread_id: String,
    view: ChatView,
    /// Bring the window forward on its next frame.
    raise: bool,
}

impl ZaloGuiApp {
    pub(super) fn is_popped_out(&self, thread_id: &str) -> bool {
        self.popouts.iter().any(|p| p.thread_id == thread_id)
    }

    /// Open `thread_id` in its own window, taking along what is typed in the main one.
    pub(super) fn open_popout(&mut self, thread_id: &str) {
        if let Some(p) = self.popouts.iter_mut().find(|p| p.thread_id == thread_id) {
            p.raise = true;
            return;
        }
        let mut view = ChatView {
            chat_render_window: (thread_id.to_string(), CHAT_RENDER_STEP),
            force_scroll_to_bottom: true,
            composer_focus_pending: true,
            last_sidebar_rail: true,
            ..Default::default()
        };
        let current = self.threads.get(self.selected_thread_index).is_some_and(|t| t.id == thread_id);
        if current {
            view.input_message = std::mem::take(&mut self.input_message);
            view.replying_to = self.replying_to.take();
            view.pending_attachments = std::mem::take(&mut self.pending_attachments);
            view.composer_mention_picks = std::mem::take(&mut self.composer_mention_picks);
            view.composer_urgency = std::mem::take(&mut self.composer_urgency);
        } else if let Some(draft) = self.draft_map.get(thread_id) {
            view.input_message.clone_from(draft);
        }
        self.popouts.push(ChatPopout { thread_id: thread_id.to_string(), view, raise: true });
    }

    /// Another account is about to be shown: drop its windows and everything loaded for it.
    pub(super) fn reset_chat_windows(&mut self) {
        self.popouts.clear();
        self.popout_focus = None;
        self.work = Default::default();
        self.composer_urgency = 0;
    }

    /// Close the window of `thread_id`; unsent text goes back to the main window as a draft.
    pub(super) fn close_popout(&mut self, thread_id: &str) {
        let Some(i) = self.popouts.iter().position(|p| p.thread_id == thread_id) else { return };
        let p = self.popouts.remove(i);
        self.keep_popout_draft(p);
    }

    fn keep_popout_draft(&mut self, mut p: ChatPopout) {
        let text = p.view.editing_message.take().map_or_else(|| std::mem::take(&mut p.view.input_message), |e| e.draft);
        if self.popout_focus.as_deref() == Some(p.thread_id.as_str()) {
            self.popout_focus = None;
        }
        let current = self.threads.get(self.selected_thread_index).is_some_and(|t| t.id == p.thread_id);
        if current && self.input_message.trim().is_empty() {
            self.input_message = text;
            if self.replying_to.is_none() {
                self.replying_to = p.view.replying_to.take();
            }
            if self.pending_attachments.is_empty() {
                self.pending_attachments = std::mem::take(&mut p.view.pending_attachments);
            }
        } else if !text.trim().is_empty() {
            self.draft_threads.insert(p.thread_id.clone());
            self.draft_map.insert(p.thread_id, text);
        }
    }

    /// Files picked while a chat window had the focus belong to that window.
    pub(super) fn popout_view_for_files(&mut self) -> Option<&mut ChatView> {
        let id = self.popout_focus.clone()?;
        self.popouts.iter_mut().find(|p| p.thread_id == id).map(|p| &mut p.view)
    }

    /// Run `f` with the per-chat state of the focused chat window, or of the main window.
    pub(super) fn with_focused_view<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(view) = self.popout_view_for_files().map(std::mem::take) else {
            return f(self);
        };
        let mut view = view;
        self.swap_chat_view(&mut view);
        let r = f(self);
        self.swap_chat_view(&mut view);
        if let Some(slot) = self.popout_view_for_files() {
            *slot = view;
        }
        r
    }

    /// Draw every open chat window.
    pub(super) fn render_popouts(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        if ctx.input(|i| i.focused) {
            self.popout_focus = None;
        }
        let mut open_chat: Option<usize> = None;
        for mut p in std::mem::take(&mut self.popouts) {
            if self.render_popout(ctx, pal, &mut p, &mut open_chat) {
                self.popouts.push(p);
            } else {
                self.keep_popout_draft(p);
            }
        }
        // Something in a window asked for another chat ("Nhắn tin" on a profile…): show it in
        // the main window.
        if let Some(idx) = open_chat {
            self.switch_thread_with_draft(idx);
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// Returns whether the window stays open.
    fn render_popout(&mut self, ctx: &egui::Context, pal: &ThemePalette, p: &mut ChatPopout, open_chat: &mut Option<usize>) -> bool {
        let Some(t) = self.threads.iter().find(|t| t.id == p.thread_id) else { return false };
        let unread = self.unread_counts.get(&p.thread_id).copied().unwrap_or(0);
        let title = if unread > 0 { format!("({unread}) {}", t.name) } else { t.name.clone() };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(Vec2::new(620.0, 700.0))
            .with_min_inner_size(Vec2::new(440.0, 440.0));
        static ICON: std::sync::OnceLock<Option<std::sync::Arc<egui::IconData>>> = std::sync::OnceLock::new();
        if let Some(icon) = ICON.get_or_init(|| load_app_icon().map(std::sync::Arc::new)) {
            builder = builder.with_icon(icon.clone());
        }
        let id = egui::ViewportId::from_hash_of(("chat_popout", &p.thread_id));
        let mut keep = true;
        ctx.show_viewport_immediate(id, builder, |ctx, _class| {
            // The main window may have reordered the list since this window was drawn.
            let main_id = self.threads.get(self.selected_thread_index).map(|t| t.id.clone());
            let Some(idx) = self.threads.iter().position(|t| t.id == p.thread_id) else {
                keep = false;
                return;
            };
            if std::mem::take(&mut p.raise) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if ctx.input(|i| i.focused) {
                self.popout_focus = Some(p.thread_id.clone());
            }
            self.track_ime(ctx);
            self.selected_thread_index = idx;
            self.swap_chat_view(&mut p.view);
            self.popout_active = true;
            self.mark_active_thread_read_if_focused(ctx);
            self.render_chat_workspace(ctx, pal);
            self.render_popout_toast(ctx, pal);
            if !ctx.will_discard() {
                self.color_emoji.paint(ctx);
            }
            self.popout_active = false;
            // Views only make sense for a chat; leave these to the main window.
            let left_chat = self.contacts_view_open || self.feed_modal_open;
            self.contacts_view_open = false;
            self.feed_modal_open = false;
            let now = self.threads.get(self.selected_thread_index).map(|t| t.id.clone());
            if now.is_some() && now.as_deref() != Some(p.thread_id.as_str()) && !left_chat {
                *open_chat = Some(self.selected_thread_index);
            }
            self.swap_chat_view(&mut p.view);
            self.selected_thread_index = main_id
                .and_then(|id| self.threads.iter().position(|t| t.id == id))
                .unwrap_or_else(|| self.selected_thread_index.min(self.threads.len().saturating_sub(1)));
            if ctx.input(|i| i.viewport().close_requested()) {
                keep = false;
            }
        });
        keep && self.threads.iter().any(|t| t.id == p.thread_id)
    }

    /// The main window draws toasts with its own extras; a chat window only needs the text.
    fn render_popout_toast(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some((text, at)) = &self.toast_notice else { return };
        if at.elapsed() > Duration::from_secs(4) {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        egui::Area::new(Id::new("popout_toast"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -96.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(pal.bg_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(Margin::symmetric(14.0, 9.0))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.text_primary)).wrap());
                    });
            });
    }
}
