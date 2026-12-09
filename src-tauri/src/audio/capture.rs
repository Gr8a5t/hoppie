use std::{
    io::{self, PipeWriter, Read},
    process::{Child, Command, ExitStatus},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::{
    config::microphone::{RECORDER_FALLBACK_WINDOW, RECORDER_STOP_TIMEOUT},
    platform::{self, RecorderOutput},
};

pub(crate) use super::detector::End;
use super::detector::{Detector, FRAME_BYTES, MAX_BYTES};

#[derive(Clone, Copy)]
pub(crate) enum Notice {
    Speech,
    Finished { empty_failure_at: Option<Instant> },
}

pub(crate) struct Reading {
    pub pcm: Vec<u8>,
    pub last_speech: Option<Instant>,
    pub voiced_frames: usize,
    pub end: io::Result<End>,
    received_bytes: bool,
}

pub(crate) enum Capture {
    Finished(Reading),
    TryNext,
}

pub(crate) struct AudioChild(pub(crate) Child);

impl AudioChild {
    fn wait_until(&mut self, deadline: Instant) -> io::Result<Option<ExitStatus>> {
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(Some(status));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            thread::sleep(remaining.min(Duration::from_millis(5)));
        }
    }

    fn stop(&mut self, kill: impl FnOnce(&mut Child) -> io::Result<()>) -> io::Result<ExitStatus> {
        // Wait even if the signal failed. The child may already be exiting.
        let _ = kill(&mut self.0);
        self.wait_until(Instant::now() + RECORDER_STOP_TIMEOUT)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "audio child did not exit"))
    }
}

impl Drop for AudioChild {
    fn drop(&mut self) {
        let _ = self.stop(Child::kill);
    }
}

pub(crate) struct Recorder {
    child: AudioChild,
    reader: JoinHandle<Reading>,
    stop_reader: PipeWriter,
    pub started: Instant,
}

impl Recorder {
    pub(crate) fn start(
        command: &mut Command,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> io::Result<Self> {
        let started = Instant::now();
        let mut child = AudioChild(platform::spawn_recorder(command)?);
        let stdout = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("recorder stdout is not piped"))?;
        let (stop, stop_reader) = io::pipe()?;
        let reader = thread::Builder::new()
            .name("mic-reader".into())
            .spawn(move || {
                let reading = read_pcm(RecorderOutput::new(stdout, stop), &notify);
                let empty_failure_at =
                    (!reading.received_bytes && reading.end.is_err()).then(Instant::now);
                notify(Notice::Finished { empty_failure_at });
                reading
            })?;
        Ok(Self {
            child,
            reader,
            stop_reader,
            started,
        })
    }

    pub(crate) fn finish(self, empty_failure_at: Option<Instant>) -> io::Result<Capture> {
        self.finish_with(empty_failure_at, Child::kill)
    }

    fn finish_with(
        mut self,
        empty_failure_at: Option<Instant>,
        kill: impl FnOnce(&mut Child) -> io::Result<()>,
    ) -> io::Result<Capture> {
        let deadline = self.started + RECORDER_FALLBACK_WINDOW;
        let early_exit = match empty_failure_at {
            Some(failed_at) if failed_at <= deadline => self.child.wait_until(deadline),
            _ => Ok(None),
        };
        let try_next = match early_exit {
            Ok(Some(status)) => Ok(!status.success()),
            Ok(None) => self.child.stop(kill).map(|_| false),
            Err(error) => Err(error),
        };

        // Wake the reader even if the recorder still holds stdout open.
        drop(self.stop_reader);
        let reading = self
            .reader
            .join()
            .map_err(|_| io::Error::other("microphone reader stopped unexpectedly"))?;
        if try_next? {
            Ok(Capture::TryNext)
        } else {
            Ok(Capture::Finished(reading))
        }
    }
}

fn read_pcm(mut stdout: impl Read, notify: impl Fn(Notice)) -> Reading {
    let mut pcm = Vec::with_capacity(MAX_BYTES);
    let mut detector = Detector::default();
    let mut last_speech = None;
    let mut frame = [0; FRAME_BYTES];
    let mut filled = 0;

    let end = loop {
        match stdout.read(&mut frame[filled..]) {
            Ok(0) => break Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => break Err(error),
        }
        if filled < FRAME_BYTES {
            continue;
        }
        filled = 0;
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
        received_bytes: !pcm.is_empty() || filled != 0,
        pcm,
        last_speech,
        voiced_frames: detector.voiced_frames(),
        end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, sync::mpsc};

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn stops_and_reaps_an_injected_recorder_with_a_blocked_reader() {
        let recorder = Recorder::start(&mut shell("exec sleep 30"), |_| {}).unwrap();
        let pid = recorder.child.0.id();
        let started = Instant::now();
        let Capture::Finished(reading) = recorder.finish(None).unwrap() else {
            panic!("cancellation must not retry the recorder");
        };
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(reading.pcm.is_empty());
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn dropping_the_guard_reaps_an_injected_child() {
        let child = platform::spawn_recorder(&mut shell("exec sleep 30")).unwrap();
        let pid = child.id();
        drop(AudioChild(child));
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn a_failed_kill_still_reaps_a_child_that_exits() {
        let recorder = Recorder::start(&mut shell("exec sleep 0.04"), |_| {}).unwrap();
        let pid = recorder.child.0.id();
        let result = recorder.finish_with(None, |_| Err(io::ErrorKind::PermissionDenied.into()));
        assert!(matches!(result, Ok(Capture::Finished(_))));
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn a_failed_kill_times_out_and_joins_the_reader_with_an_open_pipe() {
        let (notices, received) = mpsc::channel();
        let recorder =
            Recorder::start(&mut shell("printf '\\000'; exec sleep 30"), move |notice| {
                notices.send(notice).unwrap();
            })
            .unwrap();
        let started = Instant::now();
        let error = recorder
            .finish_with(None, |_| Err(io::ErrorKind::PermissionDenied.into()))
            .err()
            .expect("a still-running child must time out");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() >= RECORDER_STOP_TIMEOUT);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(matches!(received.try_recv(), Ok(Notice::Finished { .. })));
    }
}
