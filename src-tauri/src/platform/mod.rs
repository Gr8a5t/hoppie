#[cfg(target_os = "linux")]
mod linux;
#[cfg(all(debug_assertions, target_os = "linux"))]
pub(crate) use linux::display_transcript;
#[cfg(target_os = "linux")]
pub(crate) use linux::{
    ControlSocket, Playback, PlaybackEvent, PlayerCommand, RecorderOutput, RuntimeSocket,
    connect_ui_socket, lock_daemon, player_commands, recorder_commands, send_control_command,
    spawn_recorder, ui_socket_path,
};

use std::{env, io, path::PathBuf, process::Command};

#[cfg(target_os = "linux")]
pub(crate) fn release_unused_heap() {
    #[cfg(target_env = "gnu")]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: glibc's thread-safe allocator releases only free pages.
        unsafe { malloc_trim(0) };
    }
}

pub(crate) fn child_environment(command: &mut Command) {
    const ALLOWED: &[&str] = &[
        "PATH",
        "HOME",
        "LANG",
        "LANGUAGE",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "DBUS_SESSION_BUS_ADDRESS",
        "GDK_BACKEND",
        "PIPEWIRE_RUNTIME_DIR",
        "PIPEWIRE_REMOTE",
        "PULSE_SERVER",
        #[cfg(windows)]
        "SystemRoot",
        #[cfg(windows)]
        "USERPROFILE",
        #[cfg(windows)]
        "APPDATA",
        #[cfg(windows)]
        "LOCALAPPDATA",
        #[cfg(windows)]
        "TEMP",
    ];

    command.env_clear();
    for &name in ALLOWED {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UiBackend {
    Inherited,
    XWayland,
    Wayland,
}

impl UiBackend {
    pub(crate) fn configure(self, command: &mut Command) {
        match self {
            Self::Inherited => {}
            Self::XWayland => {
                command.env("GDK_BACKEND", "x11");
            }
            Self::Wayland => {
                command.env_remove("GDK_BACKEND");
            }
        }
    }
}

pub(crate) struct DesktopSession {
    pub(crate) name: String,
    pub(crate) ui_backend: UiBackend,
}

impl DesktopSession {
    fn from_environment(name: String, has_x11_display: bool, has_wayland_display: bool) -> Self {
        let wayland =
            name.eq_ignore_ascii_case("wayland") || (name == "unknown" && has_wayland_display);
        let ui_backend = match (wayland, has_x11_display) {
            (true, true) => UiBackend::XWayland,
            (true, false) => UiBackend::Wayland,
            (false, _) => UiBackend::Inherited,
        };
        Self { name, ui_backend }
    }

    pub(crate) fn is_wayland(&self) -> bool {
        self.ui_backend != UiBackend::Inherited
    }
}

pub(crate) fn desktop_session() -> DesktopSession {
    DesktopSession::from_environment(
        env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into()),
        env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()),
        env::var_os("WAYLAND_DISPLAY").is_some(),
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn uses_native_wayland() -> bool {
    match env::var_os("GDK_BACKEND")
        .as_deref()
        .and_then(|value| value.to_str())
    {
        Some("x11") => false,
        Some("wayland") => true,
        _ => desktop_session().is_wayland(),
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn config_home() -> io::Result<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".config")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no user configuration directory"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn child_environment_keeps_parent_secrets_out() {
        const SENTINEL: &str = "HOPPIE_TEST_SENTINEL_SECRET";
        const VALUE: &str = "test-only-value";
        if env::var_os(SENTINEL).as_deref() == Some(VALUE.as_ref()) {
            let mut child = Command::new("/bin/sh");
            child_environment(&mut child);
            child.args(["-c", "test -z \"${HOPPIE_TEST_SENTINEL_SECRET+x}\""]);
            assert!(child.status().unwrap().success());
        } else {
            // Set the sentinel in a subprocess so the parallel test harness's env stays intact.
            let case = concat!(
                module_path!(),
                "::child_environment_keeps_parent_secrets_out"
            );
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", case.split_once("::").unwrap().1])
                .env(SENTINEL, VALUE)
                .output()
                .unwrap();
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }
    }

    #[test]
    fn chooses_ui_backend_for_the_desktop_session() {
        for (name, has_display, wayland, backend, gdk_backend) in [
            (
                "wayland",
                true,
                true,
                UiBackend::XWayland,
                Some(Some("x11")),
            ),
            ("wayland", false, true, UiBackend::Wayland, Some(None)),
            ("x11", true, false, UiBackend::Inherited, None),
        ] {
            let session = DesktopSession::from_environment(name.into(), has_display, true);
            assert_eq!(session.is_wayland(), wayland);
            assert_eq!(session.ui_backend, backend);

            let mut command = Command::new("hoppie");
            session.ui_backend.configure(&mut command);
            let configured = command
                .get_envs()
                .find(|(key, _)| *key == "GDK_BACKEND")
                .map(|(_, value)| value.and_then(|value| value.to_str()));
            assert_eq!(configured, gdk_backend);
        }
    }
}
