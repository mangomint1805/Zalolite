use std::fs;
use zalo_rust::folder_send::*;

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("zalolite-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn folder_round_trip_keeps_names_and_subfolders() {
    let root = scratch("folder");
    let src = root.join("Tài liệu lớp A");
    fs::create_dir_all(src.join("Đáp án/trống")).unwrap();
    fs::write(src.join("Đề số 1.txt"), "đề").unwrap();
    fs::write(src.join("Đáp án/key.png"), [1, 2, 3]).unwrap();

    let zip = zip_folder(&src).unwrap();
    assert_eq!(zip.file_name().unwrap().to_str(), Some("Tài liệu lớp A.zip"));
    let info = info_for(&zip).unwrap();
    assert_eq!((info.files, info.images), (2, 1));
    let fdata: serde_json::Value = serde_json::from_str(&info.fdata()).unwrap();
    assert_eq!((fdata["type"].as_i64(), fdata["total"].as_i64(), fdata["cntImg"].as_i64(), fdata["ver"].as_i64()), (Some(1), Some(2), Some(1), Some(2)));

    let out = root.join("tải về");
    fs::create_dir_all(&out).unwrap();
    let first = unpack(&zip, &out, "Tài liệu lớp A").unwrap();
    // Contents land directly in the folder, not in a second one of the same name.
    assert_eq!(fs::read_to_string(first.join("Đề số 1.txt")).unwrap(), "đề");
    assert_eq!(fs::read(first.join("Đáp án/key.png")).unwrap(), [1, 2, 3]);
    assert!(first.join("Đáp án/trống").is_dir());
    let second = unpack(&zip, &out, "Tài liệu lớp A").unwrap();
    assert_ne!(first, second);

    discard(&zip);
    assert!(!zip.exists() && info_for(&zip).is_none());
    // Files that are not our temporary zips are never deleted.
    discard(&src.join("Đề số 1.txt"));
    assert!(src.join("Đề số 1.txt").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn unpack_never_writes_outside_the_new_folder() {
    use std::io::Write;
    let root = scratch("slip");
    let zip = root.join("evil.zip");
    let mut w = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    w.start_file("../../escaped.txt", o).unwrap();
    w.write_all(b"x").unwrap();
    w.start_file("ok.txt", o).unwrap();
    w.write_all(b"y").unwrap();
    w.finish().unwrap();
    let dest = root.join("a/b");
    fs::create_dir_all(&dest).unwrap();
    let out = unpack(&zip, &dest, "../x/..").unwrap();
    assert_eq!(out.parent(), Some(dest.as_path()));
    assert!(out.join("ok.txt").exists());
    assert!(!root.join("escaped.txt").exists() && !root.join("a/escaped.txt").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn refuses_empty_folders_and_cleans_names() {
    let root = scratch("empty");
    fs::create_dir_all(root.join("rỗng/con")).unwrap();
    assert!(zip_folder(&root.join("rỗng")).is_err());
    assert_eq!(display_name("Ảnh lớp[ZaloPC_Folder].zip"), "Ảnh lớp");
    assert_eq!(display_name("Ảnh lớp.zip"), "Ảnh lớp");
    assert_eq!(display_name(".zip"), ".zip");
    let _ = fs::remove_dir_all(root);
}
