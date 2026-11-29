//! Incoming Zalo rich text (`action: rtf`): styles resolve into drawable runs.
use serde_json::json;
use zalo_rust::chat::{zalo_rich_segments, zalo_rich_text_from_content, ZaloRichText};

fn rt(title: &str, styles: serde_json::Value) -> ZaloRichText {
    ZaloRichText {
        title: title.into(),
        params: json!({ "styles": styles, "ver": 0 }).to_string(),
    }
}

#[test]
fn colour_size_and_bold_ranges_split_into_runs() {
    let segs = zalo_rich_segments(&rt(
        "Mưa quá học online",
        json!([{"start":0,"len":3,"st":"b,c_db342e"},{"start":8,"len":3,"st":"f_18"}]),
    ));
    assert_eq!(segs[0].text, "Mưa");
    assert!(segs[0].bold);
    assert_eq!(segs[0].color, Some([0xdb, 0x34, 0x2e]));
    assert_eq!(segs[1].text, " quá ");
    assert_eq!(segs[2].text, "học");
    assert_eq!(segs[2].size, Some(18));
    let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(joined, "Mưa quá học online");
}

#[test]
fn list_lines_get_markers() {
    let segs = zalo_rich_segments(&rt(
        "a\nb\nc",
        json!([{"start":0,"len":3,"st":"lst_2"},{"start":4,"len":1,"st":"lst_1"}]),
    ));
    let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(joined, "1. a\n2. b\n• c");
}

#[test]
fn utf16_offsets_after_emoji() {
    let segs = zalo_rich_segments(&rt("😔 buồn", json!([{"start":3,"len":4,"st":"i"}])));
    assert_eq!(segs.last().unwrap().text, "buồn");
    assert!(segs.last().unwrap().italic);
}

#[test]
fn only_rtf_with_styles_is_kept() {
    let ok = json!({"action":"rtf","title":"x","params":"{\"styles\":[{\"start\":0,\"len\":1,\"st\":\"b\"}]}"});
    assert!(zalo_rich_text_from_content(&ok).is_some());
    let empty = json!({"action":"rtf","title":"x","params":"{\"styles\":[]}"});
    assert!(zalo_rich_text_from_content(&empty).is_none());
    assert!(zalo_rich_text_from_content(&json!({"title":"x"})).is_none());
}
