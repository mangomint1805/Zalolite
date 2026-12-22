use serde_json::{json, Value};
use zalo_rust::chat::*;

#[test]
fn urgency_mark_on_incoming_messages() {
    assert_eq!(urgency_from_wire(&json!({"specialMsgType":1})), URGENCY_IMPORTANT);
    assert_eq!(urgency_from_wire(&json!({"specialMsgType":"2"})), URGENCY_URGENT);
    // 3 only says "you were mentioned".
    assert_eq!(urgency_from_wire(&json!({"specialMsgType":3})), 0);
    assert_eq!(urgency_from_wire(&json!({})), 0);
}

fn file(link_src: &str, url: &str) -> ChatMessage {
    ChatMessage {
        text: "[Tập tin] Bài tập.docx".into(),
        link_url: Some(url.into()),
        link_title: Some("Bài tập.docx (1.2 MB)".into()),
        link_src: Some(link_src.into()),
        file_size: Some(1_258_291),
        ..Default::default()
    }
}

#[test]
fn files_are_forwarded_as_files() {
    let mut m = file("Tập tin Zalo", "https://file-1.dlfl.vn/x/1440518446182191248");
    let (ty, info) = forward_media_info(&m).unwrap();
    assert_eq!(ty, 1);
    assert_eq!((info["fileName"].as_str(), info["extension"].as_str(), info["fType"].as_i64()), (Some("Bài tập.docx"), Some("docx"), Some(1)));
    assert!(info.get("checksum").is_none());

    m.is_folder = true;
    let params = json!({"checksum":"0123456789abcdef0123456789ABCDEF","fileExt":"zip","fdata":"{\"type\":1}"}).to_string();
    m.wire_ref.fields.insert("content".into(), json!({ "params": params }));
    let (_, info) = forward_media_info(&m).unwrap();
    assert_eq!((info["fType"].as_i64(), info["fdata"].as_str(), info["extension"].as_str()), (Some(2), Some("{\"type\":1}"), Some("zip")));
    assert_eq!(info["checksum"], "0123456789abcdef0123456789ABCDEF");
}

#[test]
fn voice_and_video_keep_their_type_and_text_is_left_alone() {
    let (ty, info) = forward_media_info(&file("Thoại Zalo", "https://voice-aac-dl.zdn.vn/1/a.aac")).unwrap();
    assert_eq!((ty, info["voiceUrl"].as_str()), (3, Some("https://voice-aac-dl.zdn.vn/1/a.aac")));
    let mut v = file("Video Zalo", "https://video-1.dlmd.me/a.mp4");
    v.media_size = Some([640, 360]);
    let (ty, info) = forward_media_info(&v).unwrap();
    assert_eq!((ty, info["width"].as_i64()), (5, Some(640)));
    assert!(forward_media_info(&ChatMessage { text: "chào".into(), ..Default::default() }).is_none());
    assert!(forward_media_info(&file("Hình ảnh Zalo", "https://photo-1.zdn.vn/a.jpg")).is_none());
}

#[test]
fn folder_flag_from_params() {
    assert!(is_folder_content(&json!({"params":"{\"fType\":2,\"fileSize\":\"9\"}"})));
    assert!(!is_folder_content(&json!({"params":{"fType":1}})));
    assert!(!is_folder_content(&Value::Null));
}
