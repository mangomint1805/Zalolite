//! Request bodies for Zalo reminders and polls (shapes from Zalo PC 26.11.20).
use zalo_rust::chat::{create_poll_body, group_reminder_body, oneone_reminder_body, REMINDER_COLOR};

#[test]
fn reminder_bodies_match_zalo_pc() {
    assert_eq!(REMINDER_COLOR, -16245706);
    let g = group_reminder_body("g123", "Nộp bài", 1_800_000_000_000, 0, "imei");
    assert_eq!(g["grid"], "123");
    assert_eq!(g["type"], 0);
    assert_eq!(g["emoji"], "⏰");
    assert_eq!(g["params"], r#"{"title":"Nộp bài"}"#);
    assert_eq!(g["pinAct"], 0);
    let o = oneone_reminder_body("456", "789", "Gọi", 1, 1, "imei");
    let obj: serde_json::Value = serde_json::from_str(o["objectData"].as_str().unwrap()).unwrap();
    assert_eq!(obj["toUid"], "456");
    assert_eq!(obj["creatorUid"], "789");
    assert_eq!(obj["params"]["title"], "Gọi");
    assert_eq!(obj["repeat"], 1);
}

#[test]
fn poll_body_matches_zalo_pc() {
    let p = create_poll_body("g9", "Đi đâu?", &["A".into(), "B".into()], true, true, false, "imei");
    assert_eq!(p["group_id"], "9");
    assert_eq!(p["options"], serde_json::json!(["A", "B"]));
    assert_eq!(p["poll_type"], 0);
    assert_eq!(p["allow_multi_choices"], true);
}
