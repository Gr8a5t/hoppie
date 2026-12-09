use std::{
    ffi::{c_int, c_short, c_ulong},
    io::{self, PipeReader, Read},
    os::{
        fd::AsRawFd,
        unix::process::{CommandExt, parent_id},
    },
    process::{self, Child, ChildStdout, Command, Stdio},
};

use crate::{
    config::microphone::{FRAME_MS, SAMPLE_RATE},
    platform::child_environment,
};

const PR_SET_PDEATHSIG: c_int = 1;
const SIGKILL: c_ulong = 9;

unsafe extern "C" {
    fn prctl(option: c_int, ...) -> c_int;
}

pub(crate) fn recorder_commands() -> [(&'static str, Command); 3] {
    let rate = SAMPLE_RATE.to_string();
    let rate_option = format!("--rate={rate}");
    let pulse_latency = format!("--latency-msec={FRAME_MS}");
    let pipewire_latency = format!("--latency={FRAME_MS}ms");
    let candidates: [(&str, &[&str]); 3] = [
        (
            "parec",
            &[
                "--raw",
                "--format=s16le",
                &rate_option,
                "--channels=1",
                &pulse_latency,
                "--client-name=Hoppie",
            ],
        ),
        (
            "pw-record",
            &[
                "--raw",
                &rate_option,
                "--channels=1",
                "--format=s16",
                &pipewire_latency,
                "--properties={application.name=Hoppie media.name=Hoppie}",
                "-",
            ],
        ),
        (
            "arecord",
            &[
                "-q", "-t", "raw", "-f", "S16_LE", "-r", &rate, "-c", "1", "-",
            ],
        ),
    ];

    candidates.map(|(name, args)| {
        let mut command = Command::new(name);
        command.args(args);
        (name, command)
    })
}

pub(crate) fn spawn_recorder(command: &mut Command) -> io::Result<Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    spawn_audio_child(command)
}

pub(super) fn spawn_audio_child(command: &mut Command) -> io::Result<Child> {
    let daemon = process::id();
    child_environment(command);
    // SAFETY: The child hook only invokes system calls and constructs OS errors.
    // Checking the parent after arming the signal covers death between fork and prctl.
    unsafe {
        command.pre_exec(move || {
            if prctl(
                PR_SET_PDEATHSIG,
                SIGKILL,
                0 as c_ulong,
                0 as c_ulong,
                0 as c_ulong,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            if parent_id() != daemon {
                return Err(io::ErrorKind::Interrupted.into());
            }
            Ok(())
        });
    }
    command.spawn()
}

pub(crate) struct RecorderOutput {
    stdout: ChildStdout,
    stop: PipeReader,
}

impl RecorderOutput {
    pub(crate) fn new(stdout: ChildStdout, stop: PipeReader) -> Self {
        Self { stdout, stop }
    }
}

#[repr(C)]
pub(super) struct PollFd {
    pub(super) fd: c_int,
    pub(super) events: c_short,
    pub(super) revents: c_short,
}

pub(super) const POLLIN: c_short = 0x0001;
pub(super) const POLLOUT: c_short = 0x0004;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
}

pub(super) fn poll_fds(fds: &mut [PollFd], timeout_ms: c_int) -> io::Result<()> {
    // SAFETY: The array is writable and poll only inspects the supplied descriptors.
    if unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, timeout_ms) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Read for RecorderOutput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut fds = [
            PollFd {
                fd: self.stop.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: self.stdout.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            },
        ];
        poll_fds(&mut fds, -1)?;
        if fds[0].revents != 0 {
            return Ok(0);
        }
        self.stdout.read(buffer)
    }
}
