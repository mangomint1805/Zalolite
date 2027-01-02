//! Call entries in a chat (`recommened.misscall`, `recommened.calltime`, …). Zalo sends who
//! called, voice or video, the duration and why it failed next to a bare label such as
//! "Cuộc gọi nhỡ"; keep all of it in the call text the bubble already knows how to draw.

use crate::chat::{ChatMessage, Thread};
use crate::message_model::MessageKind;
use serde_json::Value;

/// The label without its icon or brackets.
fn plain(text: &str) -> &str {
    text.trim().trim_start_matches(['📞', '📹', '[', ' ']).trim_end_matches([']', ' '])
}

/// "Cuộc gọi nhỡ" and nothing else: a missed call saved without its details.
pub(crate) fn is_missed_label(text: &str) -> bool {
    matches!(plain(text), "Cuộc gọi nhỡ" | "Cuộc gọi thoại nhỡ" | "Cuộc gọi video nhỡ")
}

fn is_bare_label(text: &str) -> bool {
    is_missed_label(text) || matches!(plain(text), "Cuộc gọi" | "Cuộc gọi thoại" | "Cuộc gọi video")
}

/// One short line for the chat list, notifications and quotes, e.g. "Cuộc gọi thoại nhỡ"
/// for `📞 Cuộc gọi thoại đến (0s) — Bạn bị nhỡ`. `None` when `text` is not a call.
pub(crate) fn summary(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text.strip_prefix("Bạn: ").unwrap_or(text);
    let rest = text.strip_prefix(['📞', '📹'])?.trim_start();
    if !rest.starts_with("Cuộc gọi") {
        return None;
    }
    let kind = if text.starts_with('📹') || rest.contains("video") { "video" } else { "thoại" };
    let ended = if is_missed_label(text) || rest.contains("— Bạn bị nhỡ") {
        " nhỡ"
    } else if rest.starts_with("Cuộc gọi đi") || rest.contains(" đi (") || rest.ends_with(" đi") {
        " đi"
    } else if rest.contains("đến") {
        " đến"
    } else {
        ""
    };
    Some(format!("Cuộc gọi {kind}{ended}"))
}

/// Full call text for a call attachment, or `None` when `content` is something else.
pub(crate) fn text_from_content(content: &Value, label: &str, is_outgoing: bool) -> Option<String> {
    let parsed;
    let obj = match content {
        Value::Object(o) => o,
        Value::String(s) if s.trim_start().starts_with('{') => {
            parsed = serde_json::from_str::<Value>(s.trim()).ok()?;
            parsed.as_object()?
        }
        _ => return None,
    };
    let action = obj.get("action").and_then(Value::as_str)?.trim().to_ascii_lowercase();
    let what = action.strip_prefix("recommened.").or_else(|| action.strip_prefix("recommended."))?;
    if !matches!(what, "misscall" | "calltime" | "calling" | "receivecall") {
        return None;
    }
    let params = match obj.get("params") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(v @ Value::Object(_)) => Some(v.to_string()),
        _ => None,
    };
    let description = obj.get("description").and_then(Value::as_str);
    let (text, _, _) = crate::history_sync::format_sync_v2_call_text(
        label,
        Some(&action),
        params.as_deref(),
        description,
        is_outgoing,
    );
    Some(text)
}

pub(crate) fn apply(msg: &mut ChatMessage, text: String) {
    msg.kind = MessageKind::Text;
    msg.text = text;
    msg.link_url = None;
    msg.link_title = None;
    msg.link_desc = None;
    msg.link_thumb = None;
    msg.link_src = None;
}

/// A bare label saved earlier takes the details when the same message arrives again.
pub(crate) fn upgrade(existing: &mut ChatMessage, incoming: &ChatMessage) {
    let detailed = incoming.text.starts_with(['📞', '📹']) && !is_bare_label(&incoming.text);
    if detailed && is_bare_label(&existing.text) {
        apply(existing, incoming.text.clone());
    }
}

/// Cached messages from older builds still hold the raw attachment.
pub(crate) fn repair_cached(threads: &mut [Thread]) {
    for msg in threads.iter_mut().flat_map(|t| t.messages.iter_mut()) {
        if !is_bare_label(&msg.text) {
            continue;
        }
        let text = msg
            .wire_ref
            .fields
            .get("content")
            .and_then(|c| text_from_content(c, &msg.text, msg.is_outgoing));
        if let Some(text) = text {
            apply(msg, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(action: &str, label: &str, params: Value, out: bool) -> String {
        let c = json!({"title": "sendBubbleMessage", "description": label, "action": action, "params": params.to_string()});
        text_from_content(&c, label, out).unwrap()
    }

    #[test]
    fn keeps_direction_kind_and_reason() {
        let p = |reason: i32, video: i32, caller: i32| json!({"reason": reason, "calltype": video, "isCaller": caller, "duration": 0});
        assert_eq!(text("recommened.misscall", "Cuộc gọi nhỡ", p(2, 0, 1), true), "📞 Cuộc gọi thoại đi (0s) — Người nhận không nghe máy");
        assert_eq!(text("recommened.misscall", "Cuộc gọi nhỡ", p(4, 1, 1), true), "📹 Cuộc gọi video đi (0s) — Bạn đã hủy");
        assert_eq!(text("recommened.misscall", "Cuộc gọi nhỡ", p(2, 0, 0), false), "📞 Cuộc gọi thoại đến (0s) — Bạn bị nhỡ");
        assert_eq!(text("recommened.calltime", "Cuộc gọi", json!({"duration": 75, "isCaller": 1}), true), "📞 Cuộc gọi thoại đi (75s)");
        // No details at all: do not invent who hung up.
        assert_eq!(text("recommened.misscall", "Cuộc gọi nhỡ", json!({}), true), "📞 Cuộc gọi thoại đi (0s) — Cuộc gọi nhỡ");
    }

    #[test]
    fn short_line_for_lists() {
        for (text, want) in [
            ("📞 Cuộc gọi thoại đến (0s) — Bạn bị nhỡ", "Cuộc gọi thoại nhỡ"),
            ("📹 Cuộc gọi video đi (0s) — Bạn đã hủy", "Cuộc gọi video đi"),
            ("Bạn: 📞 Cuộc gọi đi (12s)", "Cuộc gọi thoại đi"),
            ("📞 Cuộc gọi thoại đến (75s)", "Cuộc gọi thoại đến"),
            ("📞 Cuộc gọi nhỡ", "Cuộc gọi thoại nhỡ"),
        ] {
            assert_eq!(summary(text).as_deref(), Some(want), "{text}");
        }
        assert_eq!(summary("📞 gọi anh nha"), None);
        assert_eq!(summary("Cuộc gọi đi chơi"), None);
    }

    #[test]
    fn ignores_other_attachments() {
        for c in [json!({"action": "recommened.link", "title": "x"}), json!({"title": "x"}), json!("Cuộc gọi nhỡ")] {
            assert_eq!(text_from_content(&c, "x", false), None);
        }
        assert!(is_missed_label("[Cuộc gọi nhỡ]") && is_missed_label("📞 Cuộc gọi nhỡ"));
        assert!(!is_missed_label("Cuộc gọi nhỡ nè em"));
    }
}
