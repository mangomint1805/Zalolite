use serde_json::json;
use zalo_rust::chat::{extract_seen_receipts, parse_clear_unreads, SELF_READ_UID};

#[test]
fn parses_clear_unreads_push() {
    let v = json!({"clearUnreads": [
        {"idTo": "123", "lastMsgId": "900", "isGroup": 0},
        {"idTo": 456, "lastMsgId": 901, "isGroup": true}
    ]});
    let ev = extract_seen_receipts(&v);
    assert_eq!(ev.len(), 2);
    assert_eq!(ev[0].thread_id, "123");
    assert_eq!(ev[0].uid, SELF_READ_UID);
    assert_eq!(ev[1].thread_id, "g456");
    assert_eq!(ev[1].msg_id.as_deref(), Some("901"));
}

#[test]
fn parses_nested_last_seen_answer() {
    let inner = json!({"error_code": 0, "data": {"clearUnreadInfo": [{"idTo": "7", "lastMsgId": "55"}]}});
    let v = json!({"error_code": 0, "data": inner.to_string()});
    assert_eq!(parse_clear_unreads(&v), vec![("7".to_string(), "55".to_string())]);
}
