mod microphone;
mod playback;

pub(crate) use microphone::{RecorderOutput, recorder_commands, spawn_recorder};
pub(crate) use playback::{Playback, PlaybackEvent, PlayerCommand, player_commands};

use std::{
    env,
    fs::{self, DirBuilder, File, Permissions, TryLockError},
    io::{self, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
};

#[cfg(debug_assertions)]
pub(crate) fn display_transcript(transcript: &str) -> io::Result<()> {
    // Write to the controlling terminal. Debug formatting escapes terminal controls.
    let mut terminal = File::options().write(true).open("/dev/tty")?;
    writeln!(terminal, "\nGroq heard {transcript:?}\n")
}

pub(crate) fn lock_daemon() -> io::Result<File> {
    let directory = super::state_home()?.join("hoppie");
    fs::create_dir_all(&directory)?;
    lock_file(&directory.join("daemon.lock"))
}

fn lock_file(path: &Path) -> io::Result<File> {
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "Hoppie daemon lock is held",
        )),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn runtime_socket_path(filename: &str) -> io::Result<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is unset"))?;
    if !runtime.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "XDG_RUNTIME_DIR must be an absolute path",
        ));
    }
    Ok(runtime.join("hoppie").join(filename))
}

pub(crate) fn send_control_command(command: &[u8]) -> io::Result<()> {
    let path = runtime_socket_path("ctl.sock")?;
    UnixStream::connect(&path)
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "Cannot connect to the Hoppie daemon at {}. Start hoppie and try again ({error}).",
                    path.display()
                ),
            )
        })?
        .write_all(command)
}

pub(crate) struct ControlSocket {
    socket: RuntimeSocket,
    _lock: File,
}

impl ControlSocket {
    pub(crate) fn bind() -> io::Result<Self> {
        let path = runtime_socket_path("ctl.sock")?;
        let directory = prepare_socket_directory(&path)?;
        let lock = lock_file(&directory.join("ctl.lock"))?;
        let socket = RuntimeSocket::bind(path)?;
        Ok(Self {
            socket,
            _lock: lock,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.socket.path()
    }

    pub(crate) fn listener(&self) -> io::Result<UnixListener> {
        self.socket.listener()
    }
}

pub(crate) fn ui_socket_path() -> io::Result<PathBuf> {
    runtime_socket_path("ui.sock")
}

pub(crate) fn connect_ui_socket() -> io::Result<UnixStream> {
    UnixStream::connect(ui_socket_path()?)
}

pub(crate) struct RuntimeSocket {
    path: PathBuf,
    listener: UnixListener,
}

impl RuntimeSocket {
    fn bind(path: PathBuf) -> io::Result<Self> {
        remove_stale_socket(&path)?;
        let listener = UnixListener::bind(&path)?;
        let socket = Self { path, listener };
        fs::set_permissions(socket.path(), Permissions::from_mode(0o600))?;
        Ok(socket)
    }

    pub(crate) fn bind_ui(path: PathBuf) -> io::Result<Self> {
        prepare_socket_directory(&path)?;
        Self::bind(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn listener(&self) -> io::Result<UnixListener> {
        self.listener.try_clone()
    }

    pub(crate) fn wake_accept(&self) {
        let _ = UnixStream::connect(&self.path);
    }
}

impl Drop for RuntimeSocket {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.path.display(), %error, "Could not remove Hoppie socket");
        }
    }
}

fn prepare_socket_directory(path: &Path) -> io::Result<&Path> {
    let directory = path.parent().expect("runtime socket has a directory");
    let runtime = directory
        .parent()
        .expect("runtime socket has a runtime directory");
    let runtime = fs::metadata(runtime)?;
    if runtime.mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "XDG_RUNTIME_DIR is writable by other users",
        ));
    }
    match DirBuilder::new().mode(0o700).create(directory) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = fs::symlink_metadata(directory)?;
    if !metadata.is_dir() || metadata.uid() != runtime.uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Hoppie sockets need a real directory owned by the runtime directory owner",
        ));
    }
    fs::set_permissions(directory, Permissions::from_mode(0o700))?;
    Ok(directory)
}

fn remove_stale_socket(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.file_type().is_socket() => match UnixStream::connect(path) {
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "Hoppie socket already has a listener",
            )),
        },
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "A path other than a socket occupies the Hoppie socket location",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
