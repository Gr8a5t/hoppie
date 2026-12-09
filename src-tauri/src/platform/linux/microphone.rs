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
    let daemon = process::id();
    child_environment(command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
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
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

const POLLIN: c_short = 0x0001;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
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
        // SAFETY: The array is writable and both owned file descriptors stay open during poll.
        if unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, -1) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if fds[0].revents != 0 {
            return Ok(0);
        }
        self.stdout.read(buffer)
    }
}
