//! Shared locations (`chat.location.new`): pull the coordinates out of the attachment and keep
//! them as a Google Maps link card, which every store and cache already knows how to save.

use crate::chat::{ChatMessage, Thread};
use serde_json::Value;

/// `link_src` marker of a shared location.
pub const LOCATION_SRC: &str = "Vị trí Zalo";

#[derive(Debug, Clone, PartialEq)]
pub struct SharedLocation {
    pub lat: f64,
    pub lon: f64,
    pub title: Option<String>,
    pub description: Option<String>,
    pub place_id: Option<String>,
}

fn text_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn number(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| match v.get(*k)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

/// A JSON object, also when it arrives encoded as a string.
fn object(v: &Value) -> Option<Value> {
    match v {
        Value::Object(_) => Some(v.clone()),
        Value::String(s) if s.trim_start().starts_with('{') => serde_json::from_str(s.trim()).ok(),
        _ => None,
    }
}

impl SharedLocation {
    /// Read a location attachment: `{title, description, params: {latitude, longitude, placeId}}`.
    pub fn from_content(content: &Value) -> Option<Self> {
        let content = object(content)?;
        let params = content.get("params").and_then(object).unwrap_or(Value::Null);
        let coord = |keys: &[&str], max: f64| {
            number(&params, keys)
                .or_else(|| number(&content, keys))
                .filter(|n| n.is_finite() && n.abs() <= max)
        };
        let lat = coord(&["latitude", "lat"], 90.0)?;
        let lon = coord(&["longitude", "lo", "lon", "lng"], 180.0)?;
        if lat == 0.0 && lon == 0.0 {
            return None;
        }
        Some(Self {
            lat,
            lon,
            title: text_field(&content, "title"),
            description: text_field(&content, "description").or_else(|| text_field(&content, "desc")),
            place_id: text_field(&params, "placeId").or_else(|| text_field(&content, "placeId")),
        })
    }

    pub fn map_url(&self) -> String {
        let mut url = format!("{}&query={},{}", crate::endpoints::MAP_SEARCH, self.lat, self.lon);
        let safe = |p: &&String| p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if let Some(place) = self.place_id.as_ref().filter(safe) {
            url.push_str(&format!("&query_place_id={place}"));
        }
        url
    }

    /// Chat text, also used for previews and notifications.
    pub fn label(&self) -> String {
        match self.title.as_ref().or(self.description.as_ref()) {
            Some(t) => format!("[Vị trí] {t}"),
            None => "[Vị trí]".into(),
        }
    }
}

/// `"10.8,106.6"` from a card made by [`SharedLocation::map_url`].
pub fn coordinates(msg: &ChatMessage) -> Option<&str> {
    if msg.link_src.as_deref() != Some(LOCATION_SRC) {
        return None;
    }
    let query = msg.link_url.as_deref()?.strip_prefix(crate::endpoints::MAP_SEARCH)?.strip_prefix("&query=")?;
    query.split('&').next().filter(|c| c.contains(','))
}

/// Turn `msg` into a location card.
pub(crate) fn apply(msg: &mut ChatMessage, loc: SharedLocation) {
    msg.kind = crate::message_model::MessageKind::Location;
    msg.text = loc.label();
    msg.link_url = Some(loc.map_url());
    msg.link_src = Some(LOCATION_SRC.into());
    msg.link_title = loc.title;
    msg.link_desc = loc.description;
    msg.link_thumb = None;
    msg.oa_card = None;
}

/// Cached messages from builds that dropped the coordinates still hold the raw attachment.
pub(crate) fn repair_cached(threads: &mut [Thread]) {
    for msg in threads.iter_mut().flat_map(|t| t.messages.iter_mut()) {
        let is_location = msg
            .wire_ref
            .original_type
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|t| t.starts_with("chat.location"));
        let recalled = msg.kind == crate::message_model::MessageKind::Recall || msg.text.starts_with("[Tin nhắn đã thu hồi]") || msg.text.starts_with("[Đã thu hồi]");
        if !is_location || recalled || coordinates(msg).is_some() {
            continue;
        }
        if let Some(loc) = msg.wire_ref.fields.get("content").and_then(SharedLocation::from_content) {
            apply(msg, loc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_coordinates_from_params() {
        let params = json!({"latitude": 10.8017, "longitude": "106.6793", "placeId": "ChIJ_a-1"}).to_string();
        let loc = SharedLocation::from_content(&json!({"title": "Nhà sách", "description": "49A Phan Đăng Lưu", "href": "", "params": params})).unwrap();
        assert_eq!(loc.map_url(), "https://www.google.com/maps/search/?api=1&query=10.8017,106.6793&query_place_id=ChIJ_a-1");
        assert_eq!(loc.label(), "[Vị trí] Nhà sách");

        let mut m = ChatMessage::default();
        apply(&mut m, loc);
        assert_eq!(coordinates(&m), Some("10.8017,106.6793"));
    }

    #[test]
    fn rejects_missing_or_bad_values() {
        for c in [json!({"title": "x"}), json!({"lat": 0, "lo": 0}), json!({"lat": 200, "lo": 10}), json!("abc")] {
            assert_eq!(SharedLocation::from_content(&c), None, "{c}");
        }
        let odd = SharedLocation::from_content(&json!({"lat": 1.5, "lo": 2.5, "placeId": "a&b=c"})).unwrap();
        assert!(!odd.map_url().contains("place_id"));
        assert_eq!(odd.label(), "[Vị trí]");
    }
}
