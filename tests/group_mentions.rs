//! `mentionInfo` for tagged group messages: UTF-16 positions, @All type, word boundaries.
use zalo_rust::chat::build_mention_info;

fn picks(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn all_and_member_positions() {
    let m = build_mention_info("@All họp nè @Ngọc Anh ơi", &picks(&[("All", "-1"), ("Ngọc Anh", "123")]));
    assert_eq!(m.len(), 2);
    assert_eq!(m[0]["uid"], "-1");
    assert_eq!(m[0]["type"], 1);
    assert_eq!(m[0]["pos"], 0);
    assert_eq!(m[0]["len"], 4);
    assert_eq!(m[1]["uid"], "123");
    assert_eq!(m[1]["type"], 0);
    assert_eq!(m[1]["pos"], 12);
    assert_eq!(m[1]["len"], 9);
}

#[test]
fn utf16_positions_after_emoji() {
    let m = build_mention_info("😔 @An", &picks(&[("An", "9")]));
    assert_eq!(m[0]["pos"], 3);
}

#[test]
fn needs_word_boundary_and_prefers_longer_name() {
    assert!(build_mention_info("@Anh khỏe", &picks(&[("An", "1")])).is_empty());
    let m = build_mention_info("@An Bình", &picks(&[("An", "1"), ("An Bình", "2")]));
    assert_eq!(m.len(), 1);
    assert_eq!(m[0]["uid"], "2");
    assert!(build_mention_info("mail a@All.vn", &picks(&[("All", "-1")])).is_empty());
}
