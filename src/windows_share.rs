//! Share one Zalo login between Zalolite on Windows and on Linux (dual boot).
//!
//! Zalo allows a single PC/web session per account: a fresh QR login on one OS logs the
//! other out. Both installs can instead reuse the same session files, which is safe on a
//! dual-boot laptop because the two never run at the same time. Linux can reach the
//! Windows install through the mounted NTFS partition, so the copy runs from Linux in
//! either direction.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// A Zalolite install found on a mounted Windows partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsInstall {
    /// Zalolite's folder on Windows (holds `session.json` and `accounts/`).
    pub dir: PathBuf,
    /// Logged-in account, when `session.json` names one.
    pub uin: Option<String>,
    pub name: Option<String>,
}

/// Where desktop Linux mounts other partitions (udisks, manual mounts).
pub fn mount_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(user) = std::env::var("USER") {
        roots.push(PathBuf::from("/media").join(&user));
        roots.push(PathBuf::from("/run/media").join(&user));
    }
    roots.push(PathBuf::from("/media"));
    roots.push(PathBuf::from("/mnt"));
    roots
}

fn read_login(session_json: &Path) -> (Option<String>, Option<String>) {
    let Ok(text) = std::fs::read_to_string(session_json) else {
        return (None, None);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (None, None);
    };
    let login = v.get("login");
    let get = |k: &str| {
        login
            .and_then(|l| l.get(k))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    (get("uin"), get("display_name"))
}

/// Find Zalolite installs under `<root>/<mount>/Users/<user>/AppData/Local/Programs/Zalolite`.
pub fn find_windows_installs(roots: &[PathBuf]) -> Vec<WindowsInstall> {
    let mut out: Vec<WindowsInstall> = Vec::new();
    let list = |p: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
            .unwrap_or_default()
    };
    for root in roots {
        // `root` itself may be a Windows drive (`/mnt` mounted directly) or hold mounts.
        let mut drives = vec![root.clone()];
        drives.extend(list(root));
        for drive in drives {
            for user in list(&drive.join("Users")) {
                let dir = user.join("AppData/Local/Programs/Zalolite");
                if dir.join("ctdozlite.exe").is_file() || dir.join("session.json").is_file() {
                    if out.iter().any(|w| w.dir == dir) {
                        continue;
                    }
                    let (uin, name) = read_login(&dir.join("session.json"));
                    out.push(WindowsInstall { dir, uin, name });
                }
            }
        }
    }
    out
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Write next to the target, then rename, so a half-written session never loads.
    let tmp = to.with_extension("zl-tmp");
    std::fs::copy(from, &tmp).with_context(|| format!("không chép được {}", from.display()))?;
    std::fs::rename(&tmp, to)?;
    Ok(())
}

/// Copy the login of `src` (a Zalolite data folder) into `dst`.
///
/// Always copies `session.json`, the account snapshot and its phone-sync keys. Chat cache
/// (`<uin>_history.db`, `<uin>_threads.json`) is copied only when `dst` has none, so an
/// existing history is never overwritten. The previous `session.json` is kept as
/// `session.json.bak`. Returns the account uin.
pub fn copy_login(src: &Path, dst: &Path) -> Result<String> {
    let (uin, _) = read_login(&src.join("session.json"));
    let Some(uin) = uin.filter(|u| crate::account_manager::is_safe_uin(u)) else {
        bail!("Zalolite bên kia chưa đăng nhập");
    };
    let dst_session = dst.join("session.json");
    if dst_session.is_file() {
        let _ = std::fs::copy(&dst_session, dst.join("session.json.bak"));
    }
    copy_file(&src.join("session.json"), &dst_session)?;
    let acc_src = src.join("accounts");
    let acc_dst = dst.join("accounts");
    let snap = format!("{uin}.json");
    if acc_src.join(&snap).is_file() {
        copy_file(&acc_src.join(&snap), &acc_dst.join(&snap))?;
    }
    for key in ["sync_identity.json", "sync_rsa_identity.json"] {
        let f = acc_src.join(&uin).join(key);
        if f.is_file() {
            copy_file(&f, &acc_dst.join(&uin).join(key))?;
        }
    }
    for cache in [format!("{uin}_history.db"), format!("{uin}_threads.json")] {
        if acc_src.join(&cache).is_file() && !acc_dst.join(&cache).exists() {
            copy_file(&acc_src.join(&cache), &acc_dst.join(&cache))?;
        }
    }
    Ok(uin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn finds_install_and_copies_login_both_ways() {
        let tmp = std::env::temp_dir().join(format!("zl_winshare_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let win = tmp.join("media/minto/OS/Users/quang/AppData/Local/Programs/Zalolite");
        let session = r#"{"login":{"uin":"123456","display_name":"Minto"}}"#;
        write(&win.join("session.json"), session);
        write(&win.join("accounts/123456.json"), session);
        write(&win.join("accounts/123456/sync_identity.json"), "{}");
        write(&win.join("accounts/123456_history.db"), "win-db");

        let found = find_windows_installs(&[tmp.join("media/minto")]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].uin.as_deref(), Some("123456"));
        assert_eq!(found[0].name.as_deref(), Some("Minto"));

        let linux = tmp.join("linux");
        write(&linux.join("accounts/123456_history.db"), "linux-db");
        write(&linux.join("session.json"), r#"{"login":{"uin":"999"}}"#);
        assert_eq!(copy_login(&win, &linux).unwrap(), "123456");
        assert_eq!(std::fs::read_to_string(linux.join("session.json")).unwrap(), session);
        assert!(linux.join("session.json.bak").is_file());
        assert!(linux.join("accounts/123456/sync_identity.json").is_file());
        // Existing history is kept.
        assert_eq!(std::fs::read_to_string(linux.join("accounts/123456_history.db")).unwrap(), "linux-db");

        assert!(copy_login(&tmp.join("nothing"), &linux).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
