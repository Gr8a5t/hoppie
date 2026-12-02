use std::{
    fs::{self, DirBuilder, File, Permissions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{LogicalPosition, LogicalSize, PhysicalRect};

use crate::platform;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Coordinates {
    x: f64,
    y: f64,
}

pub(crate) fn fits_work_area(
    position: LogicalPosition<f64>,
    window: LogicalSize<f64>,
    work_area: &PhysicalRect<i32, u32>,
    scale_factor: f64,
) -> bool {
    let origin = work_area.position.to_logical::<f64>(scale_factor);
    let area = work_area.size.to_logical::<f64>(scale_factor);
    position.x >= origin.x
        && position.y >= origin.y
        && position.x + window.width <= origin.x + area.width
        && position.y + window.height <= origin.y + area.height
}

pub(crate) struct PositionStore(PathBuf);

impl PositionStore {
    pub(crate) fn from_environment() -> io::Result<Self> {
        Ok(Self(platform::config_home()?.join("hoppie/bubble.json")))
    }

    pub(crate) fn read(&self) -> io::Result<Option<LogicalPosition<f64>>> {
        const MAX_BYTES: u64 = 1024;
        if !self.has_directory()? {
            return Ok(None);
        }
        match fs::symlink_metadata(&self.0) {
            Ok(info) if info.is_file() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "position is not a regular file",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let mut bytes = Vec::new();
        File::open(&self.0)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid bubble position JSON");
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        let Coordinates { x, y } = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if !x.is_finite() || !y.is_finite() {
            return Err(invalid());
        }
        Ok(Some(LogicalPosition::new(x, y)))
    }

    pub(crate) fn write(&self, position: LogicalPosition<f64>) -> io::Result<()> {
        let directory = self.0.parent().expect("position file has a directory");
        fs::create_dir_all(directory.parent().expect("configuration home"))?;
        match DirBuilder::new().mode(0o700).create(directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        self.has_directory()?;
        fs::set_permissions(directory, Permissions::from_mode(0o700))?;

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temporary = directory.join(format!(".bubble-{}-{timestamp}.tmp", std::process::id()));
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        let result = (|| {
            file.set_permissions(Permissions::from_mode(0o600))?;
            serde_json::to_writer(
                &mut file,
                &Coordinates {
                    x: position.x,
                    y: position.y,
                },
            )?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&temporary, &self.0)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub(crate) fn clear(&self) -> io::Result<()> {
        if !self.has_directory()? {
            return Ok(());
        }
        match fs::remove_file(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    fn has_directory(&self) -> io::Result<bool> {
        match fs::symlink_metadata(self.0.parent().expect("position file has a directory")) {
            Ok(info) if info.is_dir() => Ok(true),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "bubble position needs a real configuration directory",
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use tauri::{PhysicalPosition, PhysicalSize};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "hoppie-position-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn store(&self) -> PositionStore {
            PositionStore(self.0.join("hoppie/bubble.json"))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fits(position: LogicalPosition<f64>, scale: i32) -> bool {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-400 * scale, 24 * scale),
            size: PhysicalSize::new(800 * scale as u32, 600 * scale as u32),
        };
        fits_work_area(
            position,
            LogicalSize::new(160.0, 160.0),
            &area,
            f64::from(scale),
        )
    }

    #[test]
    fn missing_position_returns_none() {
        assert_eq!(Fixture::new().store().read().unwrap(), None);
    }

    #[test]
    fn valid_position_fits_at_1x_and_2x() {
        let fixture = Fixture::new();
        let store = fixture.store();
        // The entire window fits exactly at the bottom and right edges.
        let position = LogicalPosition::new(240.0, 464.0);
        store.write(position).unwrap();
        let saved = store.read().unwrap().unwrap();
        assert_eq!(saved, position);
        for scale in [1, 2] {
            assert!(fits(saved, scale));
            assert!(fits(LogicalPosition::new(-400.0, 24.0), scale));
        }
    }

    #[test]
    fn partly_off_screen_positions_are_rejected_at_1x_and_2x() {
        for scale in [1, 2] {
            for (x, y) in [(-401.0, 24.0), (240.0, 465.0), (241.0, 464.0), (0.0, 23.0)] {
                assert!(!fits(LogicalPosition::new(x, y), scale));
            }
        }
    }

    #[test]
    fn corrupt_position_returns_invalid_data() {
        let fixture = Fixture::new();
        let store = fixture.store();
        store.write(LogicalPosition::new(0.0, 24.0)).unwrap();
        for input in [r#"{"x":1}"#, r#"{"x":3,"y":"bad"}"#, "{"] {
            fs::write(&store.0, input).unwrap();
            assert_eq!(store.read().unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn saves_privately_and_reset_removes_the_file() {
        let fixture = Fixture::new();
        let store = fixture.store();
        store.write(LogicalPosition::new(10.0, 24.0)).unwrap();
        let directory = store.0.parent().unwrap();
        assert_eq!(
            fs::metadata(directory).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&store.0).unwrap().permissions().mode() & 0o777,
            0o600
        );
        store.write(LogicalPosition::new(30.0, 70.0)).unwrap();
        assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
        store.clear().unwrap();
        store.clear().unwrap();
        assert_eq!(store.read().unwrap(), None);
    }
}
