use serde_json::json;
use zalo_rust::people_api::*;

#[test]
fn contact_card_body_matches_zalo_pc() {
    let b = contact_card_body("g77", true, "123", Some("https://qr/x.jpg"), 9, "IMEI");
    assert_eq!(b["grid"], "77");
    assert_eq!(b["msgType"], 6);
    assert_eq!(b["clientId"], "9");
    assert!(b.get("toId").is_none());
    let info: serde_json::Value = serde_json::from_str(b["msgInfo"].as_str().unwrap()).unwrap();
    assert_eq!(info, json!({"contactUid": "123", "qrCodeUrl": "https://qr/x.jpg"}));
    let b = contact_card_body("55", false, "123", None, 9, "IMEI");
    assert_eq!((b["toId"].as_str(), b["imei"].as_str()), (Some("55"), Some("IMEI")));
}

#[test]
fn alias_page() {
    let (m, more) = parse_alias_page(&json!({"items":[{"userId":"1","alias":"Chị Thu"},{"userId":2,"alias":" "}],"hasMore":1}));
    assert_eq!(m.get("1").map(String::as_str), Some("Chị Thu"));
    assert_eq!(m.len(), 1);
    assert!(more);
    assert!(!parse_alias_page(&json!({"items":[]})).1);
}

#[test]
fn pending_and_refused_members() {
    let data = json!({"users":[{"uid":"8","dpn":"An","avatar":"https://a/b.jpg"}]}).to_string();
    let p = parse_pending_members(&json!({"error_code":0,"data":data}));
    assert_eq!(p[0], PendingMember { uid: "8".into(), name: "An".into(), avatar: Some("https://a/b.jpg".into()) });
    assert_eq!(refused_members(&json!({"data":{"errorMembers":["3", 4]}})), vec!["3", "4"]);
    assert!(refused_members(&json!({"data":{}})).is_empty());
}

#[test]
fn requests_come_before_suggestions() {
    let v = json!({"data":{"recommItems":[
        {"recommItemType":1,"dataInfo":{"userId":"1","displayName":"Gợi Ý","recommType":1}},
        {"recommItemType":1,"dataInfo":{"userId":"2","zaloName":"Xin Kết Bạn","recommType":2,"avatar":"https://a/x.jpg","recommInfo":{"message":" Chào thầy "}}}
    ]}});
    let r = parse_requests(&v);
    assert_eq!((r[0].id.as_str(), r[0].suggested, r[0].note.as_str()), ("2", false, "Chào thầy"));
    assert!(r[1].suggested);
}

#[test]
fn sent_blocked_and_group_invites() {
    let sent = parse_sent(&json!({"data":{"9":{"userId":"9","displayName":"An","fReqInfo":{"message":"hi"}}}}));
    assert_eq!((sent[0].id.as_str(), sent[0].note.as_str()), ("9", "hi"));
    let (b, more) = parse_blocked(&json!({"data":{"profiles":[{"userId":5,"dName":"Bình"}],"has_more":true}}));
    assert_eq!((b[0].name.as_str(), more), ("Bình", true));
    let g = parse_group_invites(&json!({"data":{"invitations":[
        {"groupInfo":{"groupId":"77","name":"CLB","fullAvt":"https://a/g.jpg"},"inviterInfo":{"id":"3","dName":"Chi"}}]}}));
    assert_eq!((g[0].id.as_str(), g[0].name.as_str(), g[0].note.as_str()), ("77", "CLB", "Lời mời từ Chi"));
}
