use std::{
    io::{self, PipeReader, PipeWriter, Read, Write},
    os::fd::AsRawFd,
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::{
    audio::{
        capture::AudioChild,
        wav::{AudioFormat, PcmAudio, SampleFormat},
    },
    config::groq_tts::{PLAYER_LATENCY_MS, PLAYER_STALL_TIMEOUT},
};

use super::microphone::{POLLIN, POLLOUT, PollFd, poll_fds, spawn_audio_child};

pub(crate) struct PlayerCommand {
    pub name: &'static str,
    pub command: Command,
    pub streaming_marker: Option<&'static [u8]>,
}

pub(crate) fn player_commands(format: AudioFormat) -> Vec<PlayerCommand> {
    let (pipewire, pulse, alsa) = match format.samples {
        SampleFormat::U8 => ("u8", "u8", "U8"),
        SampleFormat::S16Le => ("s16", "s16le", "S16_LE"),
        SampleFormat::S24Le => ("s24", "s24le", "S24_3LE"),
        SampleFormat::S32Le => ("s32", "s32le", "S32_LE"),
        SampleFormat::F32Le => ("f32", "float32le", "FLOAT_LE"),
    };
    let rate = format.rate.to_string();
    let channels = format.channels.to_string();
    let rate_option = format!("--rate={rate}");
    let channels_option = format!("--channels={channels}");
    let mut pw = Command::new("pw-play");
    pw.args([
        "--verbose",
        "--raw",
        &rate_option,
        &channels_option,
        &format!("--format={pipewire}"),
        &format!("--latency={PLAYER_LATENCY_MS}ms"),
        "-",
    ]);
    let mut pa = Command::new("paplay");
    pa.args([
        "--raw",
        &rate_option,
        &channels_option,
        &format!("--format={pulse}"),
        &format!("--latency-msec={PLAYER_LATENCY_MS}"),
    ]);
    let mut alsa_player = Command::new("aplay");
    alsa_player.args([
        "-q",
        "-t",
        "raw",
        "-f",
        alsa,
        "-c",
        &channels,
        "-r",
        &rate,
        &format!("--buffer-time={}", PLAYER_LATENCY_MS * 1_000),
        "--start-delay=1",
    ]);

    vec![
        PlayerCommand {
            name: "pw-play",
            command: pw,
            streaming_marker: Some(b" -> streaming"),
        },
        PlayerCommand {
            name: "paplay",
            command: pa,
            streaming_marker: None,
        },
        PlayerCommand {
            name: "aplay",
            command: alsa_player,
            streaming_marker: None,
        },
    ]
}

pub(crate) enum PlaybackEvent {
    Started {
        player: &'static str,
        pid: u32,
        at: Instant,
        format: AudioFormat,
    },
    Written,
    Finished(io::Result<()>),
}

enum Input {
    Audio(PcmAudio),
    Drain,
}

pub(crate) struct Playback {
    input: Option<Sender<Input>>,
    stop: Option<PipeWriter>,
    worker: Option<JoinHandle<()>>,
}

impl Playback {
    pub(crate) fn start(
        commands: Vec<PlayerCommand>,
        notify: impl Fn(PlaybackEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let (input, incoming) = mpsc::channel();
        let (cancelled, stop) = io::pipe()?;
        let worker = thread::Builder::new()
            .name("tts-playback".into())
            .spawn(move || {
                let result = render(commands, incoming, &cancelled, &notify);
                notify(PlaybackEvent::Finished(result));
            })?;
        Ok(Self {
            input: Some(input),
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    pub(crate) fn write(&self, audio: PcmAudio) -> io::Result<()> {
        self.send(Input::Audio(audio))
    }

    pub(crate) fn drain(&self) -> io::Result<()> {
        self.send(Input::Drain)
    }

    fn send(&self, input: Input) -> io::Result<()> {
        self.input
            .as_ref()
            .unwrap()
            .send(input)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        drop(self.stop.take());
        drop(self.input.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn render(
    commands: Vec<PlayerCommand>,
    incoming: Receiver<Input>,
    stop: &PipeReader,
    notify: &impl Fn(PlaybackEvent),
) -> io::Result<()> {
    let mut commands = commands.into_iter();
    let mut player = None;
    let mut last = None;
    while let Ok(input) = incoming.recv() {
        check_stop(stop)?;
        match input {
            Input::Audio(audio) => {
                play_chunk(&mut player, &mut commands, stop, &audio, notify)?;
                last = Some(audio);
                notify(PlaybackEvent::Written);
            }
            Input::Drain => {
                let Some(last) = last else { return Ok(()) };
                loop {
                    let deadline = Instant::now()
                        + last.format.duration(last.pcm.len())
                        + PLAYER_STALL_TIMEOUT;
                    if player.as_mut().unwrap().finish(stop, deadline).is_ok() {
                        return Ok(());
                    }
                    check_stop(stop)?;
                    player = None;
                    play_chunk(&mut player, &mut commands, stop, &last, notify)?;
                }
            }
        }
    }
    Err(io::ErrorKind::Interrupted.into())
}

fn play_chunk(
    player: &mut Option<ActivePlayer>,
    commands: &mut impl Iterator<Item = PlayerCommand>,
    stop: &PipeReader,
    audio: &PcmAudio,
    notify: &impl Fn(PlaybackEvent),
) -> io::Result<()> {
    loop {
        check_stop(stop)?;
        if player.is_none() {
            let command = commands.next().ok_or(io::ErrorKind::NotFound)?;
            match ActivePlayer::start(command) {
                Ok(active) => *player = Some(active),
                Err(_) => continue,
            }
        }
        if player.as_mut().unwrap().write(stop, audio, notify).is_ok() {
            return Ok(());
        }
        // Drop and reap the failed player before letting another backend take over.
        *player = None;
    }
}

struct ActivePlayer {
    name: &'static str,
    child: AudioChild,
    input: Option<ChildStdin>,
    messages: Option<PipeReader>,
    marker: Option<&'static [u8]>,
    pending: Vec<u8>,
    started: bool,
}

impl ActivePlayer {
    fn start(spec: PlayerCommand) -> io::Result<Self> {
        let PlayerCommand {
            name,
            mut command,
            streaming_marker,
        } = spec;
        command.stdin(Stdio::piped());
        let messages = if streaming_marker.is_some() {
            let (reader, writer) = io::pipe()?;
            command.stdout(writer.try_clone()?).stderr(writer);
            Some(reader)
        } else {
            command.stdout(Stdio::null()).stderr(Stdio::null());
            None
        };
        let mut child = AudioChild(spawn_audio_child(&mut command)?);
        let input = child
            .0
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing player stdin"))?;
        Ok(Self {
            name,
            child,
            input: Some(input),
            messages,
            marker: streaming_marker,
            pending: Vec::new(),
            started: false,
        })
    }

    fn write(
        &mut self,
        stop: &PipeReader,
        audio: &PcmAudio,
        notify: &impl Fn(PlaybackEvent),
    ) -> io::Result<()> {
        if self.child.0.try_wait()?.is_some() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let mut remaining = audio.pcm.as_slice();
        let mut deadline = Instant::now() + PLAYER_STALL_TIMEOUT;
        while !remaining.is_empty() || !self.started {
            if self.wait_io(stop, !remaining.is_empty(), deadline)? {
                // Linux guarantees POLLOUT can accept PIPE_BUF bytes for a single writer.
                let piece = &remaining[..remaining.len().min(4096)];
                let written = self.input.as_mut().unwrap().write(piece)?;
                if written == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                remaining = &remaining[written..];
                deadline = Instant::now() + PLAYER_STALL_TIMEOUT;
            }
            if !self.started && self.marker.is_none() && remaining.len() < audio.pcm.len() {
                if self.child.0.try_wait()?.is_some() {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                self.started = true;
                notify(PlaybackEvent::Started {
                    player: self.name,
                    pid: self.child.0.id(),
                    at: Instant::now(),
                    format: audio.format,
                });
            }
            if self.messages.is_none() && self.marker.is_some() {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
        Ok(())
    }

    fn finish(&mut self, stop: &PipeReader, deadline: Instant) -> io::Result<()> {
        // Only an exit after we close stdin is a normal drain.
        if self.child.0.try_wait()?.is_some() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        drop(self.input.take());
        loop {
            check_stop(stop)?;
            if let Some(status) = self.child.0.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(io::Error::other("player failed to drain"))
                };
            }
            self.wait_io(
                stop,
                false,
                deadline.min(Instant::now() + Duration::from_millis(20)),
            )?;
        }
    }

    fn wait_io(&mut self, stop: &PipeReader, writing: bool, deadline: Instant) -> io::Result<bool> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let input_fd = self.input.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        let messages_fd = self.messages.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        let mut poll = [
            fd(stop.as_raw_fd(), POLLIN),
            fd(if writing { input_fd } else { -1 }, POLLOUT),
            fd(messages_fd, POLLIN),
        ];
        poll_fds(
            &mut poll,
            remaining.as_millis().clamp(1, i32::MAX as u128) as i32,
        )?;
        if poll[0].revents != 0 {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if poll[2].revents != 0 {
            self.read_messages()?;
        }
        Ok(poll[1].revents != 0)
    }

    fn read_messages(&mut self) -> io::Result<()> {
        let mut buffer = [0; 1024];
        let count = self.messages.as_mut().unwrap().read(&mut buffer)?;
        if count == 0 {
            self.messages = None;
        } else if let Some(marker) = self.marker {
            self.pending.extend_from_slice(&buffer[..count]);
            if self
                .pending
                .windows(marker.len())
                .any(|text| text == marker)
            {
                self.marker = None;
                self.pending.clear();
            } else if self.pending.len() >= marker.len() {
                let retain = self.pending.len() - marker.len() + 1;
                self.pending.drain(..retain);
            }
        }
        Ok(())
    }
}

fn check_stop(stop: &PipeReader) -> io::Result<()> {
    let mut status = [fd(stop.as_raw_fd(), POLLIN)];
    poll_fds(&mut status, 0)?;
    if status[0].revents != 0 {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(())
}

fn fd(fd: i32, events: i16) -> PollFd {
    PollFd {
        fd,
        events,
        revents: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn early_player_exit_falls_back_and_drop_reaps_the_active_player() {
        let (send, events) = mpsc::channel();
        let mut sink = Command::new("/bin/sh");
        sink.args(["-c", "printf 'streaming\\n'; exec sleep 30"]);
        let playback = Playback::start(
            vec![
                PlayerCommand {
                    name: "exits",
                    command: Command::new("/bin/false"),
                    streaming_marker: Some(b"streaming"),
                },
                PlayerCommand {
                    name: "fallback",
                    command: sink,
                    streaming_marker: Some(b"streaming"),
                },
            ],
            move |event| {
                let _ = send.send(event);
            },
        )
        .unwrap();
        playback
            .write(PcmAudio {
                format: AudioFormat {
                    rate: 24_000,
                    channels: 1,
                    samples: SampleFormat::S16Le,
                },
                pcm: vec![0; 32_000],
            })
            .unwrap();
        let PlaybackEvent::Started { player, pid, .. } =
            events.recv_timeout(Duration::from_secs(3)).unwrap()
        else {
            panic!("fallback did not start")
        };
        assert_eq!(player, "fallback");
        drop(playback);
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }
}
