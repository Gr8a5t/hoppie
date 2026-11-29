use std::{
    error::Error,
    fs,
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use tracing_appender::{
    non_blocking::{NonBlockingBuilder, WorkerGuard},
    rolling::{RollingFileAppender, Rotation},
};
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

use crate::{config::FeatureFlags, platform};

pub(crate) struct LogWorker(Mutex<Option<WorkerGuard>>);

impl LogWorker {
    pub(crate) fn shutdown(&self) {
        let guard = self.0.lock().unwrap().take();
        drop(guard);
    }
}

pub(crate) fn init(prefix: &'static str) -> Result<Arc<LogWorker>, Box<dyn Error>> {
    let directory = platform::state_home()?.join("hoppie/logs");
    fs::create_dir_all(&directory)?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(prefix)
        .filename_suffix("log")
        .build(&directory)?;
    let logs = DailyLogs {
        appender,
        prefix,
        directory: directory.clone(),
        retention_day: None,
    };
    let (writer, guard) = NonBlockingBuilder::default()
        .buffered_lines_limit(256)
        .finish(logs);
    let level = if FeatureFlags::default().debug_logging {
        "debug"
    } else {
        "info"
    };
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new(format!(
            "{}={level}",
            env!("CARGO_CRATE_NAME")
        )))
        .with(fmt::layer().with_ansi(false).with_writer(writer));
    #[cfg(debug_assertions)]
    let subscriber = subscriber.with(fmt::layer().with_writer(io::stderr));
    tracing::subscriber::set_global_default(subscriber)?;

    let worker = Arc::new(LogWorker(Mutex::new(Some(guard))));
    #[cfg(panic = "abort")]
    let panic_worker = Arc::clone(&worker);
    panic::set_hook(Box::new(move |info| {
        // Panic payloads can contain user input. Record only the source location.
        tracing::error!(location = %info.location().map(ToString::to_string).unwrap_or_default(), "Rust panic");
        #[cfg(panic = "abort")]
        panic_worker.shutdown();
    }));
    tracing::info!(
        app = env!("CARGO_PKG_NAME"),
        version = env!("CARGO_PKG_VERSION"),
        log_directory = %directory.display(),
        "Application starting"
    );
    Ok(worker)
}

// The appender's built-in retention prunes before opening today's file, even
// when reopening it. Prune after writing so same-day restarts keep seven files.
struct DailyLogs {
    appender: RollingFileAppender,
    prefix: &'static str,
    directory: PathBuf,
    retention_day: Option<u64>,
}

impl Write for DailyLogs {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let day = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 86_400;
        let written = self.appender.write(buf)?;
        if self.retention_day != Some(day) {
            self.retention_day = Some(day);
            if let Err(error) = prune_old_logs(&self.directory, self.prefix) {
                eprintln!("Could not prune Hoppie logs: {error}");
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.appender.flush()
    }
}

fn prune_old_logs(directory: &Path, prefix: &str) -> io::Result<()> {
    let mut files = Vec::new();
    let pattern = format!("{prefix}.0000-00-00.log");
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.len() == pattern.len()
            && bytes.iter().zip(pattern.bytes()).all(|(&ch, p)| {
                if p == b'0' {
                    ch.is_ascii_digit()
                } else {
                    ch == p
                }
            })
            && entry.file_type()?.is_file()
        {
            files.push(entry.path());
        }
    }
    files.sort_unstable();
    let excess = files.len().saturating_sub(7);
    for path in files.into_iter().take(excess) {
        match fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        }
    }
    Ok(())
}

pub fn new_request_id() -> String {
    static NEXT: LazyLock<AtomicU32> = LazyLock::new(|| {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        AtomicU32::new(seed as u32)
    });
    format!("{:08x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::new_request_id;

    #[test]
    fn request_ids_are_eight_hex_digits_and_differ() {
        let first = new_request_id();
        let second = new_request_id();
        for id in [&first, &second] {
            assert_eq!(id.len(), 8);
            assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }
        assert_ne!(first, second);
    }
}
