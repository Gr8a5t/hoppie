#[cfg(target_os = "linux")]
mod linux;
#[cfg(all(debug_assertions, target_os = "linux"))]
pub(crate) use linux::display_transcript;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use linux::spawn_recorder;
#[cfg(target_os = "linux")]
pub(crate) use linux::{
    ControlSocket, RuntimeSocket, connect_ui_socket, lock_daemon, open_recorder,
    send_control_command, ui_socket_path,
};

use std::{env, io, path::PathBuf, process::Command};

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
