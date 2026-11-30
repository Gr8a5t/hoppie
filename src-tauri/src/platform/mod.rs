#[cfg(target_os = "linux")]
mod linux;

use std::{env, io, path::PathBuf};

pub(crate) fn session_type() -> String {
    env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into())
}

pub(crate) fn is_wayland_session(session: &str) -> bool {
    session.eq_ignore_ascii_case("wayland")
        || (session == "unknown" && env::var_os("WAYLAND_DISPLAY").is_some())
}

pub(crate) fn watch_ui_parent(expected: Option<u32>, on_orphan: impl FnOnce() + Send + 'static) {
    #[cfg(unix)]
    {
        use std::{os::unix::process::parent_id, thread, time::Duration};
        let parent = expected.unwrap_or_else(parent_id);
        thread::spawn(move || {
            while parent_id() == parent {
                thread::sleep(Duration::from_secs(2));
            }
            on_orphan();
        });
    }
}

pub(crate) fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

pub(crate) fn state_home() -> io::Result<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/state")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no user state directory"))
}
