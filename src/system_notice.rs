//! Recognise Zalo's group/system event lines (pin, reminder, join/leave, poll votes…).
//!
//! History synced from the phone stores these events as plain text messages
//! ("Mỹ Linh vừa tham gia nhóm", "Nhắc hẹn: Nộp bài – Hôm nay lúc 21:00"), so the chat
//! would draw them as normal bubbles. Matching is anchored on Zalo's exact phrasing
//! (prefix name + fixed tail) so ordinary chat like "Dạ em tham gia nhóm rồi ạ" is
//! never mistaken for an event.

/// What kind of event a notice line describes; picks its icon and layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeKind {
    Pin,
    /// A reminder (`Nhắc hẹn`): `who` created it (None when it is the reminder firing).
    Reminder { who: Option<String>, title: String, when: String },
    Join,
    Leave,
    Group,
    Poll,
    Friend,
}

/// Longest display name we accept before an event phrase.
const MAX_NAME_CHARS: usize = 64;

fn name_ok(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.chars().count() <= MAX_NAME_CHARS
}

/// `"<name><mid>…"`: returns the name when `mid` follows a plausible display name.
fn name_before<'a>(text: &'a str, mid: &str) -> Option<&'a str> {
    let i = text.find(mid)?;
    let name = &text[..i];
    name_ok(name).then_some(name)
}

fn ends_with_after_name(text: &str, tail: &str) -> bool {
    text.strip_suffix(tail).is_some_and(name_ok)
}

/// Split `"Nộp bài – Hôm nay lúc 21:00"` into title and time.
fn split_reminder(rest: &str) -> (String, String) {
    for sep in [" – ", " - ", " — "] {
        if let Some((t, w)) = rest.rsplit_once(sep) {
            return (t.trim().to_string(), w.trim().to_string());
        }
    }
    (rest.trim().to_string(), String::new())
}

/// Classify a message text as a Zalo event line, or `None` for normal chat.
pub fn classify(text: &str) -> Option<NoticeKind> {
    let t = text.trim();
    if t.is_empty() || t.contains('\n') || t.chars().count() > 240 {
        return None;
    }

    // Reminders.
    if let Some(rest) = t.strip_prefix("Nhắc hẹn: ") {
        let (title, when) = split_reminder(rest);
        return Some(NoticeKind::Reminder { who: None, title, when });
    }
    if let Some(name) = name_before(t, " tạo nhắc hẹn mới ") {
        let rest = &t[name.len() + " tạo nhắc hẹn mới ".len()..];
        let (title, when) = split_reminder(rest);
        return Some(NoticeKind::Reminder { who: Some(name.trim().to_string()), title, when });
    }

    // Pins: "X đã ghim tin nhắn …", "X ghim 1 tin nhắn link …", "X đã bỏ ghim 1 tin nhắn hình ảnh …".
    for mid in [
        " đã ghim 1 tin nhắn",
        " đã ghim tin nhắn",
        " ghim 1 tin nhắn",
        " đã bỏ ghim 1 tin nhắn",
        " đã bỏ ghim tin nhắn",
        " bỏ ghim 1 tin nhắn",
    ] {
        if name_before(t, mid).is_some() {
            return Some(NoticeKind::Pin);
        }
    }

    // Members joining.
    if ends_with_after_name(t, " vừa tham gia nhóm")
        || ends_with_after_name(t, " đã tham gia nhóm")
        || ends_with_after_name(t, " vừa tham gia cộng đồng")
        || ends_with_after_name(t, " đã thêm bạn vào nhóm")
        || (t.ends_with(" vào nhóm") && name_before(t, " đã thêm ").is_some())
        || (t.ends_with(" duyệt vào nhóm.") || t.ends_with(" duyệt vào nhóm"))
            && name_before(t, " được ").is_some()
        || (t.ends_with(" mời tham gia nhóm") && name_before(t, " được ").is_some())
    {
        return Some(NoticeKind::Join);
    }

    // Members leaving.
    if ends_with_after_name(t, " rời khỏi nhóm")
        || ends_with_after_name(t, " đã rời khỏi nhóm")
        || ends_with_after_name(t, " đã rời nhóm")
        || ends_with_after_name(t, " bị xóa khỏi nhóm")
        || (t.ends_with(" khỏi nhóm") && name_before(t, " đã xóa ").is_some())
    {
        return Some(NoticeKind::Leave);
    }

    // Polls.
    for mid in [
        " tạo cuộc bình chọn mới: ",
        " tham gia cuộc bình chọn: ",
        " đổi lựa chọn trong cuộc bình chọn: ",
        " khóa bình chọn: ",
        " chia sẻ cuộc bình chọn: ",
    ] {
        if name_before(t, mid).is_some() {
            return Some(NoticeKind::Poll);
        }
    }

    // Group settings and roles.
    if name_before(t, " đổi tên nhóm từ ").is_some() && t.contains(" thành ")
        || name_before(t, " đã đổi tên nhóm").is_some()
        || ends_with_after_name(t, " đã đổi ảnh đại diện nhóm")
        || ends_with_after_name(t, " tạo link tham gia nhóm")
        || name_before(t, " đã bật tính năng phê duyệt thành viên").is_some()
        || name_before(t, " đã tắt tính năng phê duyệt thành viên").is_some()
        || (name_before(t, " đã bổ nhiệm ").is_some()
            && (t.ends_with("trưởng nhóm mới") || t.ends_with("phó nhóm") || t.ends_with("trưởng nhóm")))
        || (name_before(t, " đã tạo nhóm").is_some() && t.chars().count() <= 120)
    {
        return Some(NoticeKind::Group);
    }

    // Friends.
    if t.strip_prefix("Bạn vừa kết bạn với ").is_some_and(name_ok)
        || (t.starts_with("Bạn và ") && t.ends_with("đã trở thành bạn bè"))
    {
        return Some(NoticeKind::Friend);
    }
    classify_group_line(t)
}

/// First words that open a chat sentence, not a display name.
const CHAT_OPENERS: [&str; 14] = [
    "dạ", "vâng", "mình", "tôi", "tui", "ai", "nếu", "mọi", "các", "cho", "nhờ", "để", "khi", "sao",
];

/// Lines worded as in Zalo's own strings, for groups and communities alike:
/// `"<names> [đã|vừa] <phrase>"` with nothing after the phrase except a full stop.
fn classify_group_line(t: &str) -> Option<NoticeKind> {
    const JOIN: &[&str] = &[
        "tham gia bằng link nhóm",
        "tham gia bằng link mời",
        "tham gia bằng link",
        "tham gia bằng mã QR",
        "tham gia bằng mã QR nhóm",
        "tham gia nhóm bằng link",
        "tham gia nhóm bằng link nhóm",
        "tham gia nhóm bằng link mời",
        "tham gia nhóm bằng mã QR",
        "tham gia nhóm qua link",
        "tham gia nhóm qua link nhóm",
        "được bạn thêm vào nhóm",
    ];
    const LEAVE: &[&str] = &[
        "rời nhóm",
        "được bạn xóa khỏi nhóm",
        "bị bạn chặn khỏi nhóm này",
        "bị bạn xóa khỏi nhóm",
    ];
    const GROUP: &[&str] = &[
        "đổi ảnh đại diện nhóm",
        "trở thành phó nhóm",
        "trở thành trưởng nhóm",
        "được bổ nhiệm thành phó nhóm",
        "được bổ nhiệm thành trưởng nhóm",
        "không còn là phó nhóm",
        "cho phép mọi người xem danh sách thành viên",
        "chỉ cho phép trưởng/phó nhóm xem đầy đủ danh sách thành viên",
    ];
    // `"<names> được|bị <name> <tail>"`.
    const BY_OTHER: &[(&str, &str, NoticeKind)] = &[
        (" được ", " thêm vào nhóm", NoticeKind::Join),
        (" được ", " xóa khỏi nhóm", NoticeKind::Leave),
        (" bị ", " xóa khỏi nhóm", NoticeKind::Leave),
        (" bị ", " chặn khỏi nhóm này", NoticeKind::Leave),
    ];

    let line = t.replace("cộng đồng", "nhóm").replace("xoá", "xóa");
    let line = line.trim_end_matches(['.', ' ']);
    let named = |name: &str| {
        let first = name.split_whitespace().next().unwrap_or("").trim_end_matches(',').to_lowercase();
        name_ok(name) && !CHAT_OPENERS.contains(&first.as_str())
    };
    let after_name = |phrase: &&str| {
        line.strip_suffix(*phrase).and_then(|n| n.strip_suffix(' ')).is_some_and(|n| {
            named(n.strip_suffix(" đã").or_else(|| n.strip_suffix(" vừa")).unwrap_or(n))
        })
    };
    if JOIN.iter().any(after_name) {
        return Some(NoticeKind::Join);
    }
    if LEAVE.iter().any(after_name) {
        return Some(NoticeKind::Leave);
    }
    if GROUP.iter().any(after_name)
        || line == "Nhóm đã được nâng cấp lên nhóm" // "… lên cộng đồng"
        || line == "Ảnh đại diện nhóm đã thay đổi"
        || line.starts_with("Tên nhóm đã đổi thành ")
        || line.starts_with("Hình thức tham gia nhóm được thay đổi thành ")
        || name_before(line, " đổi tên nhóm thành ").is_some_and(named)
    {
        return Some(NoticeKind::Group);
    }
    BY_OTHER.iter().find_map(|(mid, tail, kind)| {
        let (names, by) = line.strip_suffix(tail)?.split_once(mid)?;
        (named(names) && name_ok(by)).then(|| kind.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_event_lines() {
        assert_eq!(classify("Mỹ Linh vừa tham gia nhóm"), Some(NoticeKind::Join));
        assert_eq!(classify("Dì Phượng rời khỏi nhóm"), Some(NoticeKind::Leave));
        assert_eq!(classify("Bảo Châu được Ngọc Anh duyệt vào nhóm."), Some(NoticeKind::Join));
        assert_eq!(
            classify("Hiệp Bi, bạn, Lương Thuỳ Ngân được Lê Đăng Khoa mời tham gia nhóm"),
            Some(NoticeKind::Join)
        );
        assert_eq!(classify("Cao Núi đã ghim 1 tin nhắn hình ảnh."), Some(NoticeKind::Pin));
        assert_eq!(classify("Bạn ghim 1 tin nhắn link https://x.y"), Some(NoticeKind::Pin));
        assert_eq!(classify("Phong Nguyễn đã bỏ ghim tin nhắn @All ĐỀ NGHỊ...."), Some(NoticeKind::Pin));
        assert_eq!(classify("Huyền Phạm đổi tên nhóm từ A thành B"), Some(NoticeKind::Group));
        assert_eq!(classify("Lê Đăng Khoa tạo link tham gia nhóm"), Some(NoticeKind::Group));
        assert_eq!(classify("Cuchuynh đã bổ nhiệm ĐV Chú Hùng làm trưởng nhóm mới"), Some(NoticeKind::Group));
        assert_eq!(classify("Bạn khóa bình chọn: Mưa quá nghỉ"), Some(NoticeKind::Poll));
        assert_eq!(classify("Bạn vừa kết bạn với Bảo Hân"), Some(NoticeKind::Friend));
        assert_eq!(
            classify("Nhắc hẹn: Nộp bài – Hôm nay lúc 21:00"),
            Some(NoticeKind::Reminder { who: None, title: "Nộp bài".into(), when: "Hôm nay lúc 21:00".into() })
        );
        assert_eq!(
            classify("Tiến boi tạo nhắc hẹn mới Gọi dậy – Hôm nay lúc 9:30"),
            Some(NoticeKind::Reminder {
                who: Some("Tiến boi".into()),
                title: "Gọi dậy".into(),
                when: "Hôm nay lúc 9:30".into()
            })
        );
    }

    #[test]
    fn joins_by_link_and_other_group_lines() {
        for (t, kind) in [
            ("thịnh tham gia bằng link nhóm", NoticeKind::Join),
            ("Vũ Trần Hồng Phúc tham gia bằng link nhóm", NoticeKind::Join),
            ("Hoang Anh đã tham gia bằng link cộng đồng.", NoticeKind::Join),
            ("A, B và 3 người nữa được Minto thêm vào nhóm", NoticeKind::Join),
            ("Lan được bạn thêm vào nhóm", NoticeKind::Join),
            ("Lan được Minto xóa khỏi nhóm", NoticeKind::Leave),
            ("Lan bị bạn chặn khỏi cộng đồng này", NoticeKind::Leave),
            ("Bạn đã trở thành phó nhóm", NoticeKind::Group),
            ("Lan đã không còn là phó nhóm", NoticeKind::Group),
            ("Lan đổi tên nhóm thành TOEIC A", NoticeKind::Group),
            ("Lan đổi ảnh đại diện nhóm", NoticeKind::Group),
        ] {
            assert_eq!(classify(t), Some(kind), "{t}");
        }
        for t in [
            "Dạ em tham gia bằng link nhóm",
            "Mọi người tham gia bằng link nhóm",
            "Em tham gia bằng link nhóm rồi thầy",
            "tham gia bằng link nhóm",
            "Bạn nào chưa vào thì tham gia bằng link nhóm nha",
        ] {
            assert_eq!(classify(t), None, "{t}");
        }
    }

    #[test]
    fn ordinary_chat_is_not_an_event() {
        for t in [
            "Dạ em tham gia nhóm rồi ạ chị",
            "Các đ/c đã tham gia xin bỏ qua tin nhắn này",
            "Cảm ơn mng đã tham gia hđ cụm sáng nay  @All",
            "Mọi ng ai tham gia đc  hay không thì cứ bình chọn đi đã",
            "@Lệ Huyền đổi tên gr gấp. Tức thời là trang tuấn kiệt",
            "Hẹn gặp cả lớp T7",
            "thầy ơi duyệt em vô với",
            "Nó lên thành đh chính quy nó đổi tên á",
            "Mấy bạn rời khỏi nhóm\nrồi đó",
        ] {
            assert_eq!(classify(t), None, "{t}");
        }
    }
}
