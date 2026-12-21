use zalo_rust::chat::SidebarMember;
use zalo_rust::member_index::{group_member_uids, MemberIndex};
use zalo_rust::store::MessageStore;

fn m(id: &str, name: &str, avatar: Option<&str>) -> SidebarMember {
    SidebarMember { id: id.into(), name: name.into(), avatar: avatar.map(str::to_string), role: "member".into() }
}

#[test]
fn directory_round_trip_and_shared_groups() {
    let mut st = MessageStore::open(":memory:").unwrap();
    st.save_group_directory("g1", &[m("1", "Kim Ngân", None), m("2", "Kim Yến", Some("https://a/110/786e4a5f582118038fbd.jpg?t=1"))]).unwrap();
    st.save_group_directory("g2", &[m("1", "Kim Ngân", None)]).unwrap();
    let idx = MemberIndex::build(st.load_group_directory().unwrap());
    assert_eq!(idx.people.len(), 2);
    assert_eq!(idx.get("1").unwrap().groups.len(), 2);
    // A card is matched by photo first, then by an unambiguous name.
    let by_photo = idx.find_card("Tên khác", Some("https://b/240/786e4a5f582118038fbd.jpg?t=9"));
    assert_eq!(by_photo.map(|p| p.uid.as_str()), Some("2"));
    assert_eq!(idx.find_card("Kim Ngân", None).map(|p| p.uid.as_str()), Some("1"));
    // Left members disappear when the group is saved again.
    st.save_group_directory("g1", &[m("2", "Kim Yến", None)]).unwrap();
    assert_eq!(MemberIndex::build(st.load_group_directory().unwrap()).get("1").unwrap().groups, vec!["g2"]);
}

#[test]
fn namesakes_are_not_guessed() {
    let idx = MemberIndex::build(vec![("g1".into(), m("1", "Kim Ngân", None)), ("g2".into(), m("2", "Kim Ngân", None))]);
    assert!(idx.find_card("Kim Ngân", None).is_none());
}

#[test]
fn stale_groups() {
    let mut st = MessageStore::open(":memory:").unwrap();
    st.save_group_directory("a", &[m("1", "x", None)]).unwrap();
    let all = vec!["a".to_string(), "b".to_string()];
    assert_eq!(st.stale_directory_groups(&all, 0).unwrap(), vec!["b"]);
    assert_eq!(st.stale_directory_groups(&all, i64::MAX).unwrap(), all);
}

#[test]
fn member_uids_keep_owner_and_admins() {
    let v = serde_json::json!({"memVerList":["5_1","6_2"],"creatorId":"9","adminIds":["7","5"]});
    let (uids, creator, admins) = group_member_uids(&v);
    assert_eq!(uids, vec!["9", "5", "6", "7"]);
    assert_eq!(creator, "9");
    assert_eq!(admins, vec!["7", "5"]);
}
