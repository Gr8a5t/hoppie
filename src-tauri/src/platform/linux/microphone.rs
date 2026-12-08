use std::{
    ffi::{c_int, c_ulong},
    io,
    os::unix::process::{CommandExt, parent_id},
    process::{self, Child, Command, Stdio},
};

use crate::config::{
    groq_stt::API_KEY_ENV,
    microphone::{FRAME_MS, SAMPLE_RATE},
};

const PR_SET_PDEATHSIG: c_int = 1;
const SIGKILL: c_ulong = 9;

unsafe extern "C" {
    fn prctl(option: c_int, ...) -> c_int;
}

pub(crate) fn open_recorder() -> io::Result<(&'static str, Child)> {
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

    for (name, args) in candidates {
        match spawn_recorder(Command::new(name).args(args)) {
            Ok(child) => return Ok((name, child)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("could not launch {name}: {error}"),
                ));
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "install parec, pw-record, or arecord to record audio",
    ))
}

pub(crate) fn spawn_recorder(command: &mut Command) -> io::Result<Child> {
    let daemon = process::id();
    command
        .env_remove(API_KEY_ENV)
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
