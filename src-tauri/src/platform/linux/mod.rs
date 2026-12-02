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

fn control_socket_path() -> io::Result<PathBuf> {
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
    Ok(runtime.join("hoppie/ctl.sock"))
}

pub(crate) fn send_control_command(command: &[u8]) -> io::Result<()> {
    let path = control_socket_path()?;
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
    path: PathBuf,
    listener: UnixListener,
    _lock: File,
}

impl ControlSocket {
    pub(crate) fn bind() -> io::Result<Self> {
        let path = control_socket_path()?;
        let directory = path.parent().expect("control socket has a directory");
        let runtime = directory
            .parent()
            .expect("control socket has a runtime directory");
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
                "Hoppie control socket needs a real directory owned by the runtime directory owner",
            ));
        }
        fs::set_permissions(directory, Permissions::from_mode(0o700))?;

        let lock = lock_file(&directory.join("ctl.lock"))?;
        remove_stale_socket(&path)?;
        let listener = UnixListener::bind(&path)?;
        let socket = Self {
            path,
            listener,
            _lock: lock,
        };
        fs::set_permissions(socket.path(), Permissions::from_mode(0o600))?;
        Ok(socket)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn listener(&self) -> io::Result<UnixListener> {
        self.listener.try_clone()
    }
}

impl Drop for ControlSocket {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "Could not remove Hoppie control socket");
        }
    }
}

fn remove_stale_socket(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.file_type().is_socket() => match UnixStream::connect(path) {
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "Hoppie control socket already has a listener",
            )),
        },
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "A path other than a socket occupies the Hoppie control socket location",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
