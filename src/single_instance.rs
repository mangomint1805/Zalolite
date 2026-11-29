//! One GUI process per data folder.
//!
//! The first GUI takes an exclusive `flock` on `ctdozlite.lock` and listens on the Unix socket
//! `ctdozlite.sock`, both in the data folder. A second launch finds the lock held, asks the
//! running GUI to show its window through the socket, and exits. The TUI and headless modes
//! take no lock: they are run on purpose from a terminal, so a running GUI must not stop them.
//! On Windows a named mutex plays the lock's role and a named auto-reset event carries the
//! "show your window" request; both names are derived from the data folder path.

use std::path::Path;

/// File whose `flock` marks the running GUI. The kernel drops the lock when the holder exits
/// or crashes, so a file left behind never blocks the next launch.
pub const LOCK_FILE: &str = "ctdozlite.lock";
/// Unix socket the running GUI listens on for "show your window" requests.
pub const SOCKET_FILE: &str = "ctdozlite.sock";
/// Request a second launch sends to the running GUI.
const SHOW_REQUEST: &[u8] = b"show\n";

/// Result of [`acquire`].
pub enum Acquired {
    /// This process is the only GUI for the folder; keep the guard alive until exit.
    Primary(InstanceGuard),
    /// Another process holds the lock.
    AlreadyRunning,
}

/// Holds the instance lock (and, on Unix, the bound show-request socket).
pub struct InstanceGuard {
    #[cfg(unix)]
    _lock: std::fs::File,
    #[cfg(unix)]
    listener: Option<std::os::unix::net::UnixListener>,
    /// Named mutex marking the running GUI; Windows releases it when the process exits.
    #[cfg(windows)]
    _mutex: win::Handle,
    /// Named event a second launch signals to ask for the window.
    #[cfg(windows)]
    show_event: Option<win::Handle>,
}

/// Set when a second launch asked for the window; the GUI also restores it from the tray.
pub static SHOW_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
mod win {
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
        INFINITE,
    };

    /// Owned Win32 handle, closed on drop.
    pub struct Handle(pub HANDLE);
    // SAFETY: Kernel object handles may be used and closed from any thread.
    unsafe impl Send for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a handle this process opened and has not closed.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Session-local object name unique to the data folder.
    fn object_name(dir: &Path, kind: &str) -> Vec<u16> {
        let full = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let key = full.to_string_lossy().to_lowercase();
        // FNV-1a keeps the name short and free of path separators.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in key.bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("Local\\Zalolite-{kind}-{hash:016x}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    /// `Ok(None)` when another process already owns the mutex.
    pub fn create_mutex(dir: &Path) -> std::io::Result<Option<Handle>> {
        let name = object_name(dir, "lock");
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: Reads this thread's last error, set by `CreateMutexW` above.
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let handle = Handle(handle);
        Ok(if existed { None } else { Some(handle) })
    }

    pub fn create_show_event(dir: &Path) -> Option<Handle> {
        let name = object_name(dir, "show");
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
        (!handle.is_null()).then(|| Handle(handle))
    }

    pub fn signal_show_event(dir: &Path) -> std::io::Result<()> {
        let name = object_name(dir, "show");
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let handle = Handle(handle);
        // SAFETY: `handle` is an open event handle with EVENT_MODIFY_STATE access.
        if unsafe { SetEvent(handle.0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Block until the show event is signalled; false when the wait fails.
    pub fn wait(handle: &Handle) -> bool {
        // SAFETY: `handle` is an open event handle owned by the caller.
        unsafe { WaitForSingleObject(handle.0, INFINITE) == 0 }
    }
}

/// Try to become the only GUI process for `dir`. Never blocks.
///
/// # Errors
/// Returns an error when the lock file cannot be opened or `flock` fails for a reason other
/// than another holder. Callers should fail open and start anyway.
#[cfg(unix)]
pub fn acquire(dir: &Path) -> std::io::Result<Acquired> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(LOCK_FILE))?;
    // SAFETY: `lock` owns a valid open descriptor for the duration of the call.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let err = std::io::Error::last_os_error();
        return if err.kind() == std::io::ErrorKind::WouldBlock {
            Ok(Acquired::AlreadyRunning)
        } else {
            Err(err)
        };
    }
    // We hold the lock, so any socket file is left over from a dead instance.
    let socket = dir.join(SOCKET_FILE);
    let _ = std::fs::remove_file(&socket);
    // Fail open: without the socket a second launch cannot raise this window, but it is still
    // refused by the lock above.
    let listener = match std::os::unix::net::UnixListener::bind(&socket) {
        Ok(listener) => Some(listener),
        Err(err) => {
            crate::logger::log_error("single_instance::acquire", &err.to_string());
            None
        }
    };
    Ok(Acquired::Primary(InstanceGuard {
        _lock: lock,
        listener,
    }))
}

/// Try to become the only GUI process for `dir` through a named mutex. Never blocks.
///
/// # Errors
/// Returns an error when the mutex cannot be created. Callers should fail open.
#[cfg(windows)]
pub fn acquire(dir: &Path) -> std::io::Result<Acquired> {
    let Some(mutex) = win::create_mutex(dir)? else {
        return Ok(Acquired::AlreadyRunning);
    };
    Ok(Acquired::Primary(InstanceGuard {
        _mutex: mutex,
        show_event: win::create_show_event(dir),
    }))
}

/// No-op on other targets: every launch is primary.
///
/// # Errors
/// Never fails.
#[cfg(not(any(unix, windows)))]
pub fn acquire(_dir: &Path) -> std::io::Result<Acquired> {
    Ok(Acquired::Primary(InstanceGuard {}))
}

/// Ask the GUI that holds the lock for `dir` to show its window.
///
/// # Errors
/// Returns an error when the running GUI is not listening (older build, or its socket failed).
#[cfg(unix)]
pub fn notify_running(dir: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let mut stream = std::os::unix::net::UnixStream::connect(dir.join(SOCKET_FILE))?;
    stream.write_all(SHOW_REQUEST)
}

/// Ask the GUI that owns the mutex for `dir` to show its window.
///
/// # Errors
/// Returns an error when the running GUI has no show event (older build).
#[cfg(windows)]
pub fn notify_running(dir: &Path) -> std::io::Result<()> {
    win::signal_show_event(dir)
}

/// No-op on other targets.
///
/// # Errors
/// Never fails.
#[cfg(not(any(unix, windows)))]
pub fn notify_running(_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

impl InstanceGuard {
    /// Serve show requests on a dedicated thread, calling `on_show` for each one. The thread
    /// blocks on `accept`, never on the UI thread (INV-3), and lives until the process exits.
    /// Requests sent before this call wait in the socket backlog.
    pub fn spawn_show_listener(&mut self, on_show: impl Fn() + Send + 'static) {
        #[cfg(unix)]
        if let Some(listener) = self.listener.take() {
            let spawned = std::thread::Builder::new()
                .name("ctdozlite-instance".into())
                .spawn(move || serve(listener, on_show));
            if let Err(err) = spawned {
                crate::logger::log_error("single_instance::spawn_show_listener", &err.to_string());
            }
        }
        #[cfg(windows)]
        if let Some(event) = self.show_event.take() {
            let spawned = std::thread::Builder::new()
                .name("ctdozlite-instance".into())
                .spawn(move || {
                    while win::wait(&event) {
                        on_show();
                    }
                });
            if let Err(err) = spawned {
                crate::logger::log_error("single_instance::spawn_show_listener", &err.to_string());
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = on_show;
    }
}

#[cfg(unix)]
fn serve(listener: std::os::unix::net::UnixListener, on_show: impl Fn()) {
    use std::io::Read;
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        // A client that connects and never writes must not stall the loop.
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(1)));
        let mut buf = [0u8; 16];
        let mut len = 0;
        while len < buf.len() {
            match stream.read(&mut buf[len..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => len += n,
            }
            if buf[..len].ends_with(b"\n") {
                break;
            }
        }
        if &buf[..len] == SHOW_REQUEST {
            on_show();
        }
    }
}

/// Bring the GUI window back from the tray, a minimized state, or behind other windows.
pub fn show_window(ctx: &eframe::egui::Context) {
    use eframe::egui::ViewportCommand;
    SHOW_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    ctx.request_repaint();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    /// Fresh empty folder under the system temp dir; short enough for a Unix socket path.
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ctdz-si-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn second_acquire_is_refused_when_first_is_held() {
        let dir = temp_dir("held");
        let first = acquire(&dir).unwrap();
        assert!(matches!(first, Acquired::Primary(_)));
        // flock is per open file description, so a second open in this process conflicts
        // exactly like another process would.
        assert!(matches!(acquire(&dir).unwrap(), Acquired::AlreadyRunning));
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn acquire_succeeds_when_lock_and_socket_files_are_stale() {
        let dir = temp_dir("stale");
        // Leftovers of a crashed instance: the files exist, but nobody holds the lock.
        std::fs::write(dir.join(LOCK_FILE), b"").unwrap();
        std::fs::write(dir.join(SOCKET_FILE), b"").unwrap();
        let guard = acquire(&dir).unwrap();
        let Acquired::Primary(guard) = guard else {
            panic!("stale files must not block a new instance");
        };
        assert!(
            guard.listener.is_some(),
            "stale socket file must be replaced"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn acquire_succeeds_when_previous_holder_released() {
        let dir = temp_dir("released");
        let first = acquire(&dir).unwrap();
        drop(first); // Closing the descriptor is what the kernel does when the holder dies.
        assert!(matches!(acquire(&dir).unwrap(), Acquired::Primary(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notify_running_triggers_show_when_primary_listens() {
        let dir = temp_dir("notify");
        let Acquired::Primary(mut guard) = acquire(&dir).unwrap() else {
            panic!("first acquire must be primary");
        };
        let (tx, rx) = mpsc::channel();
        guard.spawn_show_listener(move || {
            let _ = tx.send(());
        });
        assert!(matches!(acquire(&dir).unwrap(), Acquired::AlreadyRunning));
        notify_running(&dir).unwrap();
        rx.recv_timeout(Duration::from_secs(5))
            .expect("running instance must receive the show request");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notify_running_fails_when_nobody_listens() {
        let dir = temp_dir("silent");
        assert!(notify_running(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
