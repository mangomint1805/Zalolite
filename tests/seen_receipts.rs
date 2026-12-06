//! Read receipts from WS cmd 502 (`seens`) and 522 (`groupSeens`).
use serde_json::json;
use zalo_rust::chat::extract_seen_receipts;

#[test]
fn parses_user_and_group_seens() {
    let v = extract_seen_receipts(&json!({
        "seens": [{"idTo": "111", "msgId": "900", "realMsgId": "0"}],
        "groupSeens": [{"groupId": "555", "msgId": 901, "seenUids": ["1", "2"]}]
    }));
    assert_eq!(v.len(), 3);
    assert_eq!((v[0].thread_id.as_str(), v[0].uid.as_str(), v[0].msg_id.as_deref()), ("111", "111", Some("900")));
    assert_eq!(v[1].thread_id, "g555");
    assert_eq!(v[2].uid, "2");
    assert_eq!(v[2].msg_id.as_deref(), Some("901"));
}
