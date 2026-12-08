use std::{
    io::{self, Read},
    process::{Child, ExitStatus},
    thread::{self, JoinHandle},
    time::Instant,
};

use crate::platform;

pub(crate) use super::detector::End;
use super::detector::{Detector, FRAME_BYTES, MAX_BYTES};

#[derive(Clone, Copy)]
pub(crate) enum Notice {
    Speech,
    Finished,
}

pub(crate) struct Reading {
    pub pcm: Vec<u8>,
    pub last_speech: Option<Instant>,
    pub end: io::Result<End>,
}

struct RecorderChild(Child);

impl RecorderChild {
    fn stop(&mut self) -> io::Result<ExitStatus> {
        self.0.kill()?;
        self.0.wait()
    }
}

impl Drop for RecorderChild {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub(crate) struct Recorder {
    child: RecorderChild,
    reader: JoinHandle<Reading>,
    pub name: &'static str,
    pub started: Instant,
}

impl Recorder {
    pub(crate) fn open(notify: impl Fn(Notice) + Send + 'static) -> io::Result<Self> {
        let started = Instant::now();
        let (name, child) = platform::open_recorder()?;
        Self::start(name, child, started, notify)
    }

    fn start(
        name: &'static str,
        child: Child,
        started: Instant,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = RecorderChild(child);
        let stdout = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("recorder stdout is not piped"))?;
        let reader = thread::Builder::new()
            .name("mic-reader".into())
            .spawn(move || {
                let reading = read_pcm(stdout, &notify);
                notify(Notice::Finished);
                reading
            })?;
        Ok(Self {
            child,
            reader,
            name,
            started,
        })
    }

    pub(crate) fn finish(mut self) -> io::Result<(ExitStatus, Reading)> {
        // Killing the child closes the pipe and releases a blocked read before join.
        let status = self.child.stop()?;
        let reading = self
            .reader
            .join()
            .map_err(|_| io::Error::other("microphone reader stopped unexpectedly"))?;
        Ok((status, reading))
    }
}

fn read_pcm(mut stdout: impl Read, notify: impl Fn(Notice)) -> Reading {
    let mut pcm = Vec::with_capacity(MAX_BYTES);
    let mut detector = Detector::default();
    let mut last_speech = None;
    let mut frame = [0; FRAME_BYTES];

    let end = loop {
        if let Err(error) = stdout.read_exact(&mut frame) {
            break Err(error);
        }
        pcm.extend_from_slice(&frame);
        let outcome = detector.push(&frame);
        if detector.last_frame_voiced() && last_speech.replace(Instant::now()).is_none() {
            notify(Notice::Speech);
        }
        if let Some(end) = outcome {
            break Ok(end);
        }
    };
    Reading {
        pcm,
        last_speech,
        end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, path::Path, process::Command, time::Duration};

    #[test]
    fn stops_and_reaps_an_injected_recorder_with_a_blocked_reader() {
        let child =
            platform::spawn_recorder(Command::new("sh").args(["-c", "exec sleep 30"])).unwrap();
        let pid = child.id();
        let started = Instant::now();
        let recorder = Recorder::start("injected", child, started, |_| {}).unwrap();
        let (status, reading) = recorder.finish().unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(status.signal(), Some(9));
        assert!(reading.pcm.is_empty());
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn dropping_the_guard_reaps_an_injected_child() {
        let child =
            platform::spawn_recorder(Command::new("sh").args(["-c", "exec sleep 30"])).unwrap();
        let pid = child.id();
        drop(RecorderChild(child));
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }
}
