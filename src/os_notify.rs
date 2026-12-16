//! Fire-and-forget OS desktop banners + notification sound for chat events.
//!
//! The updater previously owned the only OS-notify path
//! (`updater::notify_os_new_update`: `osascript` / `notify-send` / PowerShell
//! `NotifyIcon`). Chat notifications reuse that exact delivery here so there is
//! a single banner backend. The `DailyNotifier` helper is intentionally NOT
//! used: its payload is a hardcoded generic string and cannot carry chat text.

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::path::Path;

/// Collapse whitespace/newlines and truncate to `max_chars` characters
/// (char boundary safe). Appends "…" when truncated.
pub(crate) fn compact_text(raw: &str, max_chars: usize) -> String {
    let collapsed = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string();
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut out: String = collapsed.chars().take(max_chars).collect();
    out.push('…');
    out
}

/// Escape for embedding inside a double-quoted AppleScript string literal.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn escape_osascript(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Legacy single-quote escaper, kept for unit-test compatibility.
/// The Windows notifier no longer interpolates text into PowerShell code
/// (see `dispatch`); it passes title/body via environment variables instead.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn escape_powershell_single(s: &str) -> String {
    s.replace('\'', "''")
}

#[allow(unused_variables)]
fn dispatch(title: &str, body: &str, linux_icon: &str, mac_sound: Option<&str>) {
    let title = compact_text(title, 80);
    let body = compact_text(body, 240);
    if title.is_empty() && body.is_empty() {
        return;
    }

    #[cfg(target_os = "macos")]
    {
        let script = match mac_sound {
            Some(sound) => format!(
                "display notification \"{}\" with title \"{}\" sound name \"{sound}\"",
                escape_osascript(&body),
                escape_osascript(&title),
            ),
            None => format!(
                "display notification \"{}\" with title \"{}\"",
                escape_osascript(&body),
                escape_osascript(&title),
            ),
        };
        let _ = std::process::Command::new("osascript")
            .args(["-e", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("notify-send")
            .args(["-a", "Zalolite", "-i", linux_icon, "--", &title, &body])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Pass notification text as data (environment), never as PowerShell code:
        // even doubled `''` escaping is fragile against smart-quote/encoding
        // edge cases (`’; Start-Process calc; ’x`). The script below contains
        // no interpolated text; it reads the literal values from the environment.
        let ps_script =
            "Add-Type -AssemblyName System.Windows.Forms; \
             $n = New-Object System.Windows.Forms.NotifyIcon; \
             $n.Icon = [System.Drawing.SystemIcons]::Information; \
             $n.BalloonTipTitle = $env:CTDOZLITE_NOTIFY_TITLE; \
             $n.BalloonTipText = $env:CTDOZLITE_NOTIFY_BODY; \
             $n.Visible = $true; \
             $n.ShowBalloonTip(6000); \
             Start-Sleep -Seconds 6; \
             $n.Dispose();";
        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                ps_script,
            ])
            .env("CTDOZLITE_NOTIFY_TITLE", &title)
            .env("CTDOZLITE_NOTIFY_BODY", &body)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (title, body, linux_icon, mac_sound);
    }
}

/// Post a generic chat OS banner (no bundled sound; sound goes through
/// [`play_notification_sound`] so the settings toggle stays authoritative).
/// "Không làm phiền khi toàn màn hình" (on by default): skip banners and popups while
/// another app is full screen (slideshow, video, game).
pub static MUTE_WHEN_FULLSCREEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

static FULLSCREEN_CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);

/// True when notifications should stay quiet because something runs full screen.
pub fn quiet_for_fullscreen() -> bool {
    MUTE_WHEN_FULLSCREEN.load(std::sync::atomic::Ordering::Relaxed) && fullscreen_app_active()
}

/// Whether the foreground app is full screen. Cached for 2 s (Linux asks `xprop`).
pub fn fullscreen_app_active() -> bool {
    if let Ok(c) = FULLSCREEN_CACHE.lock() {
        if let Some((t, v)) = *c {
            if t.elapsed() < std::time::Duration::from_secs(2) {
                return v;
            }
        }
    }
    let v = detect_fullscreen();
    if let Ok(mut c) = FULLSCREEN_CACHE.lock() {
        *c = Some((std::time::Instant::now(), v));
    }
    v
}

#[cfg(target_os = "windows")]
fn detect_fullscreen() -> bool {
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    let mut state = 0;
    // SAFETY: plain out-parameter call.
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr >= 0 && (state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
}

#[cfg(target_os = "linux")]
fn detect_fullscreen() -> bool {
    // EWMH: the active window's _NET_WM_STATE lists _NET_WM_STATE_FULLSCREEN (X11/XWayland).
    let run = |args: &[&str]| {
        std::process::Command::new("xprop")
            .args(args)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let Some(active) = run(&["-root", "_NET_ACTIVE_WINDOW"]) else {
        return false;
    };
    let Some(id) = active.split_whitespace().last().filter(|id| id.starts_with("0x") && *id != "0x0") else {
        return false;
    };
    run(&["-id", id, "_NET_WM_STATE"]).is_some_and(|s| s.contains("_NET_WM_STATE_FULLSCREEN"))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn detect_fullscreen() -> bool {
    false
}

pub fn notify(title: &str, body: &str) {
    if quiet_for_fullscreen() {
        return;
    }
    if let Some(extra) = rate_limit_take() {
        if extra > 0 {
            let body = format!("{body}\n(+{extra} thông báo khác)");
            dispatch(title, &body, "dialog-information", None);
        } else {
            dispatch(title, body, "dialog-information", None);
        }
    }
}

/// Banner budget: at most `BURST` banners per `WINDOW_SECS`, none in the first seconds
/// after launch (catch-up). Dropped banners are counted and mentioned on the next one
/// shown, so a reconnect or app start can never paint the screen with dozens of popups.
const BURST: u32 = 4;
const WINDOW_SECS: u64 = 20;
const STARTUP_QUIET_SECS: u64 = 15;

struct Budget {
    started: std::time::Instant,
    window_start: Option<std::time::Instant>,
    used: u32,
    dropped: u32,
}

static BUDGET: std::sync::Mutex<Option<Budget>> = std::sync::Mutex::new(None);

fn new_budget(now: std::time::Instant) -> Budget {
    Budget { started: now, window_start: None, used: 0, dropped: 0 }
}

/// Call once at app start so the quiet period counts from launch.
pub fn start_quiet_period() {
    if let Ok(mut b) = BUDGET.lock() {
        if b.is_none() {
            *b = Some(new_budget(std::time::Instant::now()));
        }
    }
}

/// `Some(dropped_before)` when a banner may be shown now; `None` when it is dropped.
fn rate_limit_take() -> Option<u32> {
    let Ok(mut guard) = BUDGET.lock() else {
        return Some(0);
    };
    let now = std::time::Instant::now();
    let b = guard.get_or_insert_with(|| new_budget(now));
    if now.duration_since(b.started).as_secs() < STARTUP_QUIET_SECS {
        b.dropped += 1;
        return None;
    }
    let fresh_window = b
        .window_start
        .is_none_or(|w| now.duration_since(w).as_secs() >= WINDOW_SECS);
    if fresh_window {
        b.window_start = Some(now);
        b.used = 0;
    }
    if b.used >= BURST {
        b.dropped += 1;
        return None;
    }
    b.used += 1;
    Some(std::mem::take(&mut b.dropped))
}

/// Post the updater banner, preserving its historical `Glass` sound on macOS.
pub fn notify_update(title: &str, body: &str) {
    dispatch(title, body, "software-update-available", Some("Glass"));
}

/// Post one banner per new-message thread (at most 3), plus a summary banner
/// when more threads have unread mail. No-op on an empty slice.
pub fn notify_chat_batch(banners: &[(String, String)]) {
    if banners.is_empty() {
        return;
    }
    for (title, body) in banners.iter().take(3) {
        notify(title, body);
    }
    if banners.len() > 3 {
        notify(
            "Zalolite",
            &format!("… và {} hội thoại khác có tin nhắn mới", banners.len() - 3),
        );
    }
}

/// Banner body for a reaction on one of my own messages.
/// `reactor` is the display name (or uid fallback), `emoji` the reaction glyph
/// (empty for legacy payloads → generic "cảm xúc"), `snippet` the reacted-to
/// message text (may be empty).
pub(crate) fn reaction_banner_body(reactor: &str, emoji: &str, snippet: &str) -> String {
    let reactor = reactor.trim();
    let what = {
        let e = emoji.trim();
        if e.is_empty() {
            "cảm xúc".to_string()
        } else {
            e.to_string()
        }
    };
    let mut body = format!("{reactor} đã thả {what} vào tin nhắn của bạn");
    let snippet = compact_text(snippet, 120);
    if !snippet.is_empty() {
        body.push_str(&format!(": {snippet}"));
    }
    body
}

/// Play the notification sound once, fire-and-forget. Only call when both
/// `enable_notifications` and `play_notification_sound` are on.
pub fn play_notification_sound() {
    #[cfg(target_os = "macos")]
    {
        for candidate in [
            "/System/Library/Sounds/Glass.aiff",
            "/System/Library/Sounds/Ping.aiff",
        ] {
            if Path::new(candidate).exists() {
                let _ = std::process::Command::new("afplay")
                    .arg(candidate)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                break;
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let mut played = false;
        let ogg = "/usr/share/sounds/freedesktop/stereo/message.oga";
        if Path::new(ogg).exists() {
            played = std::process::Command::new("paplay")
                .arg(ogg)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
        }
        if !played {
            let _ = std::process::Command::new("canberra-gtk-play")
                .args(["-i", "message"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "[System.Media.SystemSounds]::Asterisk.Play();",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}
