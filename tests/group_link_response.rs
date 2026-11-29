//! Group invite-link responses: `data` may be an object or a JSON string.
use serde_json::json;
use zalo_rust::chat::group_link_from_response;

#[test]
fn reads_link_from_object_or_string_data() {
    let obj = json!({"error_code":0,"data":{"link":"https://zalo.me/g/abc123","enabled":1}});
    assert_eq!(group_link_from_response(&obj).as_deref(), Some("https://zalo.me/g/abc123"));
    let s = json!({"data":"{\"link\":\"https://zalo.me/g/xyz\",\"enabled\":1}"});
    assert_eq!(group_link_from_response(&s).as_deref(), Some("https://zalo.me/g/xyz"));
}

#[test]
fn disabled_link_is_none() {
    let off = json!({"data":{"link":"https://zalo.me/g/abc","enabled":0}});
    assert!(group_link_from_response(&off).is_none());
}
