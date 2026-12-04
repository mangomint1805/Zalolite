//! The Linux updater picks Zalolite's raw portable binary over the tarball meant for first install.
use zalo_rust::updater::{is_linux_portable_name, select_platform_asset_score, verify_asset_integrity};

#[test]
fn linux_prefers_portable_binary() {
    let bin = "zalolite-1.0.15-portable-linux-x86_64";
    let tar = "zalolite-1.0.15-linux-x86_64.tar.gz";
    assert!(is_linux_portable_name(bin));
    assert!(!is_linux_portable_name(tar));
    assert!(select_platform_asset_score(bin, "linux", "x86_64") > select_platform_asset_score(tar, "linux", "x86_64"));
    assert_eq!(select_platform_asset_score(bin, "windows", "x86_64"), 0);
    assert_eq!(
        select_platform_asset_score("zalolite-1.0.15-portable-windows-x86_64.exe", "linux", "x86_64"),
        0
    );
}

#[test]
fn linux_portable_must_be_elf() {
    let name = "zalolite-1.0.15-portable-linux-x86_64";
    assert!(verify_asset_integrity(name, b"\x7fELF\x02\x01", None).is_ok());
    assert!(verify_asset_integrity(name, b"MZ\x90\x00", None).is_err());
}
