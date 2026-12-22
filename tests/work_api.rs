use serde_json::json;
use zalo_rust::work_api::*;

#[test]
fn todo_body_matches_zalo_pc() {
    let mut t = NewTodo {
        content: " Chấm bài ".into(),
        note: String::new(),
        assignees: vec!["11".into(), "12".into()],
        due_ms: 0,
        source: TodoSource { chat_id: "g77".into(), is_group: true, ..Default::default() },
    };
    let b = new_todo_body(&t, "IMEI");
    // Lists travel as JSON strings.
    assert_eq!(b["assignees"], r#"["11","12"]"#);
    assert_eq!(b["watchers"], "[]");
    assert_eq!((b["content"].as_str(), b["dueDate"].as_i64(), b["dateDefaultType"].as_i64()), (Some("Chấm bài"), Some(-1), Some(0)));
    assert_eq!((b["status"].as_i64(), b["src"].as_i64(), b["imei"].as_str()), (Some(-1), Some(5), Some("IMEI")));
    let extra: serde_json::Value = serde_json::from_str(b["extra"].as_str().unwrap()).unwrap();
    assert_eq!(extra, json!({"toUid":"77","isGroup":true,"msgId":-1,"cliMsgId":-1}));

    t.due_ms = 1_800_000_000_000;
    t.source.msg_id = "555".into();
    t.source.cli_msg_id = "444".into();
    t.source.owner = "11".into();
    let b = new_todo_body(&t, "IMEI");
    assert_eq!((b["dueDate"].as_i64(), b["dateDefaultType"].as_i64(), b["src"].as_i64()), (Some(1_800_000_000_000), Some(5), Some(2)));
    let extra: serde_json::Value = serde_json::from_str(b["extra"].as_str().unwrap()).unwrap();
    assert_eq!((extra["msgId"].as_str(), extra["ownerMsgUId"].as_str()), (Some("555"), Some("11")));
}

#[test]
fn parses_tasks_whatever_their_lists_look_like() {
    let t = parse_todo(&json!({
        "id": 9, "creator": "1", "content": "In đề", "description": "", "dueDate": 1000, "status": 0,
        "assignees": [{"userId":"2","status":1},{"userId":"3","status":-1}],
        "extra": "{\"toUid\":\"g77\",\"isGroup\":true}", "createTime": 5,
    }))
    .unwrap();
    assert_eq!((t.id.as_str(), t.chat_id.as_str(), t.in_group), ("9", "77", true));
    assert_eq!((t.done_count(), t.status_for("2"), t.status_for("3"), t.status_for("1")), (1, TODO_DONE, TODO_WAITING, TODO_DOING));
    assert!(t.is_overdue("3", 2000) && !t.is_overdue("2", 2000));

    let t = parse_todo(&json!({"id":"a","assignees":"[\"2\"]","dueDate":-1,"status":1})).unwrap();
    assert_eq!((t.assignees.len(), t.due_ms, t.status_for("2")), (1, 0, TODO_DONE));
    assert!(parse_todo(&json!({"content":"không id"})).is_none());
}

#[test]
fn task_notice_in_chat() {
    let c = json!({"action":"create","params":"{\"id\":\"9\",\"content\":\"Chấm bài\",\"status\":-1}"});
    assert_eq!(todo_notice_text(&c, "An").as_deref(), Some("📋 An giao việc: Chấm bài"));
    let c = json!({"action":"update_status","params":{"content":"Chấm bài","status":1}});
    assert_eq!(todo_notice_text(&c, "An").as_deref(), Some("📋 An đã hoàn thành công việc: Chấm bài"));
    assert_eq!(todo_notice_text(&json!({"action":"create"}), "An"), None);
}

#[test]
fn quick_messages_from_the_phone() {
    let data = json!({"version":3,"items":[
        {"id":7,"keyword":"diachi","type":0,"message":{"title":"49A Phan Đăng Lưu","params":null},"media":null},
        {"id":8,"keyword":"menu","type":1,"message":"{\"title\":\"Menu nè\"}","media":{"items":[{"photoId":1}]}}
    ]})
    .to_string();
    let q = parse_quick_messages(&json!({"error_code":0,"data":data}));
    assert_eq!((q[0].id, q[0].keyword.as_str(), q[0].text.as_str(), q[0].picture_count()), (7, "diachi", "49A Phan Đăng Lưu", 0));
    assert_eq!((q[1].text.as_str(), q[1].kind, q[1].picture_count()), ("Menu nè", 1, 1));
    assert_eq!(clean_quick_keyword(" /địa chỉ "), "địachỉ");
}

#[test]
fn group_switches_read_and_write_the_whole_setting() {
    let setting = json!({"blockName":1,"joinAppr":1,"lockSendMsg":0,"addMemberOnly":1,"somethingNew":5});
    let name = MEMBER_SWITCHES[0];
    // Stored as "members may not", shown as "members may".
    assert!(!name.is_on(&setting));
    let next = name.toggled(&setting);
    assert!(name.is_on(&next));
    assert!(GROUP_SWITCHES[0].is_on(&next));
    let b = group_setting_body(&next, "77", "IMEI");
    assert_eq!((b["blockName"].as_i64(), b["joinAppr"].as_i64(), b["addMemberOnly"].as_i64()), (Some(0), Some(1), Some(1)));
    assert_eq!((b["grid"].as_str(), b["lockViewMember"].as_i64()), (Some("77"), Some(0)));
    assert_eq!(b["blocked_members"], json!([]));
}

#[test]
fn service_hosts_survive_a_restart() {
    let mut d = zalo_rust::session::Domains::default();
    assert!(d.candidates("quick_message").is_empty());
    // Tasks have a known host even in sessions from older builds.
    assert_eq!(d.candidates("boards").len(), 1);
    d.apply_service_map(&json!({
        "quick_message": ["https://quick.chat.zalo.me/"],
        "ai_features": "https://ai.chat.zalo.me",
        "boards": ["https://evil.example.com", "http://board.zalo.me"],
    }));
    let d: zalo_rust::session::Domains = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(d.candidates("quick_message"), vec!["https://quick.chat.zalo.me"]);
    assert_eq!(d.candidates("ai_features"), vec!["https://ai.chat.zalo.me"]);
    assert_eq!(d.candidates("boards").len(), 1);
}

#[test]
fn control_pushes() {
    let ws = json!({"controls":[
        {"content":{"act_type":"voice2text","act":"convert_finish","data":"{\"req_id\":\"r1\",\"err\":0,\"text\":\"chào anh\",\"has_more\":true}"}},
        {"content":{"act_type":"voice2text","act":"other","data":{"req_id":"r2","err":0}}},
        {"content":{"act_type":"quick_message","act":"update","data":{}}}
    ]});
    let v = parse_voice_results(&ws);
    assert_eq!(v, vec![VoiceText { request_id: "r1".into(), error: 0, text: "chào anh".into(), truncated: true }]);
    assert!(quick_messages_changed(&ws));
    // Long-poll wraps the same controls in a list.
    let lp = json!([{"controls":[{"content":{"act_type":"voice2text","act":"convert_finish","data":{"req_id":5,"err":212}}}]}]);
    assert_eq!((parse_voice_results(&lp)[0].request_id.as_str(), parse_voice_results(&lp)[0].error), ("5", 212));
    assert!(!quick_messages_changed(&lp));
}
