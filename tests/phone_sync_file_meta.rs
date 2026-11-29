//! Phone-sync file rows: recover the file link from the `BinNet` blob.
use zalo_rust::history_sync::sync_file_meta_from_binnet;

#[test]
fn picks_file_link_and_thumb_from_binnet() {
    let mut blob = vec![0x0b, 0x00, 0x01];
    blob.extend_from_slice(b"\x00\x00\x00\x3ahttps://f14-zpcloud.zdn.vn/391/36f5.jpg\x0b\x00\x02");
    blob.extend_from_slice(
        b"\x00\x00\x00\x40https://f37-zfcloud.zdn.vn/7631/6035/report.xls\"}\x00",
    );
    let meta = sync_file_meta_from_binnet(&blob, Some("DS HS.xls"));
    assert_eq!(meta.title.as_deref(), Some("DS HS.xls"));
    assert_eq!(
        meta.url.as_deref(),
        Some("https://f37-zfcloud.zdn.vn/7631/6035/report.xls")
    );
    assert_eq!(
        meta.thumb.as_deref(),
        Some("https://f14-zpcloud.zdn.vn/391/36f5.jpg")
    );
}

#[test]
fn keeps_title_when_blob_has_no_link() {
    let meta = sync_file_meta_from_binnet(b"\x00\x01\x02", Some(" a.pdf "));
    assert_eq!(meta.title.as_deref(), Some("a.pdf"));
    assert!(meta.url.is_none() && meta.thumb.is_none());
}
