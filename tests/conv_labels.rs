//! Account conversation labels ("Phân loại") from `convlabel/get`.
use serde_json::json;
use zalo_rust::chat::{conv_label_key, ConvLabels};

fn sample() -> ConvLabels {
    let label_data = json!([
        {"id":1,"textKey":"STR_LABEL_CUST","color":"#D91B1B","offset":0,"conversations":["g111","222"],"createTime":1},
        {"id":7,"text":"Lớp TOEIC","color":"#39C5BB","emoji":"📚","offset":1,"conversations":[]}
    ]);
    let resp = json!({"error_code":0,"data":{"labelData": label_data.to_string(),"version":12,"lastUpdateTime":5}});
    ConvLabels::from_response(&resp).expect("parse")
}

#[test]
fn parses_names_colours_and_assignments() {
    let l = sample();
    assert_eq!(l.version, 12);
    let v = l.views();
    assert_eq!(v[0].name, "Khách hàng");
    assert_eq!(v[0].color, [0xD9, 0x1B, 0x1B]);
    assert_eq!(v[1].name, "Lớp TOEIC");
    assert_eq!(l.label_of(&conv_label_key("111", true)), Some(1));
    assert_eq!(l.label_of(&conv_label_key("222", false)), Some(1));
    assert_eq!(l.label_of("333"), None);
}

#[test]
fn moving_a_conversation_keeps_other_fields() {
    let l = sample().with_assignment("g111", Some(7));
    assert_eq!(l.label_of("g111"), Some(7));
    assert_eq!(l.label_of("222"), Some(1));
    assert_eq!(l.raw[0]["createTime"], 1);
    let cleared = l.with_assignment("g111", None);
    assert_eq!(cleared.label_of("g111"), None);
}
