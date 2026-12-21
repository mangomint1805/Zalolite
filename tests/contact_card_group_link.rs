use serde_json::json;
use zalo_rust::chat::{is_zalo_group_link, parse_contact_card, parse_group_link_info};

#[test]
fn contact_card_uid() {
    let v = json!({"title":"Kim Thu","description":"{\"qrCodeUrl\":\"https://qr-talk.zdn.vn/x.jpg\"}",
        "href":"https://zalo.me","thumb":"https://s120-ava-talk.zadn.vn/a.jpg","action":"recommened.user","params":"1463961870000"});
    let (uid, name, av) = parse_contact_card(v.as_object().unwrap()).unwrap();
    assert_eq!(uid, "1463961870000");
    assert_eq!(name, "Kim Thu");
    assert!(av.is_some());
    let link = json!({"action":"recommened.link","href":"https://zalo.me/g/abc"});
    assert!(parse_contact_card(link.as_object().unwrap()).is_none());
}

#[test]
fn group_links() {
    assert!(is_zalo_group_link("https://zalo.me/g/abcxyz123"));
    assert!(is_zalo_group_link("zalo.me/g/abc?src=x"));
    assert!(!is_zalo_group_link("https://zalo.me"));
    assert!(!is_zalo_group_link("https://zalo.me/0901234567"));
    let info = parse_group_link_info(&json!({"error_code":0,"data":{"groupId":"55","name":"Lớp A","totalMember":12}})).unwrap();
    assert_eq!(info.group_id, "55");
    assert_eq!(info.total_member, 12);
}
