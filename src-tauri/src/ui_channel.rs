use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    path::PathBuf,
    sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError},
    thread,
    time::Duration,
};
use tauri::{Manager, WebviewWindow};

use crate::{
    events::{BubbleState, receive_bubble_state},
    platform::{self, RuntimeSocket},
};

pub(crate) const STATE_CHANNEL_ENV: &str = "HOPPIE_UI_STATE_CHANNEL";
const MAX_STATE_LINE: usize = 256;
const DEMO_INTERVAL: Duration = Duration::from_secs(2);

pub(crate) struct StateSource {
    path: PathBuf,
    demo: bool,
}

impl StateSource {
    pub(crate) fn from_environment() -> io::Result<Self> {
        Ok(Self {
            path: platform::ui_socket_path()?,
            demo: env::var_os("HOPPIE_DEMO_STATES").is_some_and(|value| value == "1"),
        })
    }

    pub(crate) fn serve(&self, request_id: &str) -> io::Result<StateChannel> {
        let socket = RuntimeSocket::bind_ui(self.path.clone())?;
        let listener = socket.listener()?;
        let (stop, stopping) = mpsc::channel();
        let demo = self.demo;
        let worker_request = request_id.to_owned();
        thread::Builder::new()
            .name("ui-state-send".into())
            .spawn(move || {
                let request_id = worker_request;
                let result: io::Result<()> = (|| {
                    let (mut stream, _) = listener.accept()?;
                    if stopping.try_recv() != Err(TryRecvError::Empty) {
                        return Ok(());
                    }
                    stream.set_write_timeout(Some(Duration::from_millis(250)))?;
                    let mut state = BubbleState::Idle;
                    loop {
                        writeln!(stream, r#"{{"state":"{}"}}"#, state.name())?;
                        tracing::info!(%request_id, state = state.name(), "UI state sent");
                        if !demo {
                            let _ = stopping.recv();
                            return Ok(());
                        }
                        match stopping.recv_timeout(DEMO_INTERVAL) {
                            Err(RecvTimeoutError::Timeout) => state = state.next(),
                            _ => return Ok(()),
                        }
                    }
                })();
                if let Err(error) = result {
                    tracing::warn!(%request_id, %error, "Could not serve UI states");
                }
            })?;
        tracing::info!(%request_id, path = %socket.path().display(), demo, "UI state socket ready");
        Ok(StateChannel { socket, stop })
    }
}

pub(crate) struct StateChannel {
    socket: RuntimeSocket,
    stop: Sender<()>,
}

impl Drop for StateChannel {
    fn drop(&mut self) {
        if self.stop.send(()).is_ok() {
            // A child can exit before it connects. Wake a pending accept in that case.
            self.socket.wake_accept();
        }
    }
}

impl BubbleState {
    fn next(self) -> Self {
        match self {
            Self::Idle => Self::Listening,
            Self::Listening => Self::Thinking,
            Self::Thinking => Self::Speaking,
            Self::Speaking => Self::Idle,
        }
    }
}

pub(crate) fn read_states(window: WebviewWindow, request_id: &str) -> io::Result<()> {
    let stream = platform::connect_ui_socket()?;
    let request_id = request_id.to_owned();
    thread::Builder::new()
        .name("ui-state-read".into())
        .spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = Vec::with_capacity(MAX_STATE_LINE + 1);
            loop {
                match read_state_line(&mut reader, &mut line) {
                    Ok(Some(Ok(state))) => receive_bubble_state(&window, state),
                    Ok(Some(Err(InvalidFrame::TooLong))) => {
                        tracing::warn!(%request_id, "Ignored UI state line longer than 256 bytes");
                    }
                    Ok(Some(Err(InvalidFrame::Invalid))) => {
                        tracing::warn!(%request_id, "Ignored invalid UI state JSON or unknown state");
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(%request_id, %error, "Could not read UI states");
                        break;
                    }
                }
            }
            tracing::info!(%request_id, "UI state socket closed");
            window.app_handle().exit(0);
        })?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum InvalidFrame {
    TooLong,
    Invalid,
}

fn read_state_line(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> io::Result<Option<Result<BubbleState, InvalidFrame>>> {
    line.clear();
    let read = (&mut *reader)
        .take((MAX_STATE_LINE + 1) as u64)
        .read_until(b'\n', line)?;
    if read == 0 {
        return Ok(None);
    }
    let frame = if let Some(payload) = line.strip_suffix(b"\n") {
        parse_state(payload).ok_or(InvalidFrame::Invalid)
    } else if read > MAX_STATE_LINE {
        reader.skip_until(b'\n')?;
        Err(InvalidFrame::TooLong)
    } else {
        Err(InvalidFrame::Invalid)
    };
    Ok(Some(frame))
}

fn parse_state(payload: &[u8]) -> Option<BubbleState> {
    fn trim_json_space(value: &str) -> &str {
        value.trim_matches([' ', '\t', '\r', '\n'])
    }

    let object = trim_json_space(str::from_utf8(payload).ok()?);
    let field = trim_json_space(object.strip_prefix('{')?.strip_suffix('}')?);
    let value = trim_json_space(field.strip_prefix("\"state\"")?).strip_prefix(':')?;
    match trim_json_space(value) {
        "\"idle\"" => Some(BubbleState::Idle),
        "\"listening\"" => Some(BubbleState::Listening),
        "\"thinking\"" => Some(BubbleState::Thinking),
        "\"speaking\"" => Some(BubbleState::Speaking),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_four_state_frames() {
        use BubbleState::*;
        for state in [Idle, Listening, Thinking, Speaking] {
            let frame = format!(" {{ \"state\" : \"{}\" }}\r", state.name());
            assert_eq!(parse_state(frame.as_bytes()), Some(state));
        }
        for frame in [
            br#"{"state":"unknown"}"#.as_slice(),
            br#"{"state":"idle","extra":true}"#,
            br#"{"state":"idle" "#,
            br#"{"state":23}"#,
            b"\xff",
        ] {
            assert_eq!(parse_state(frame), None);
        }
    }

    #[test]
    fn bounds_lines_and_recovers_after_a_rejection() {
        let mut input = br#"{"state":"idle"}"#.to_vec();
        input.resize(MAX_STATE_LINE, b' ');
        input.push(b'\n');
        input.extend([b'x'; MAX_STATE_LINE * 4]);
        input.extend(b"\n{\"state\":\"speaking\"}\n{\"state\":\"thinking\"}");
        let mut input = BufReader::new(input.as_slice());
        let mut line = Vec::with_capacity(MAX_STATE_LINE + 1);
        for expected in [
            Some(Ok(BubbleState::Idle)),
            Some(Err(InvalidFrame::TooLong)),
            Some(Ok(BubbleState::Speaking)),
            Some(Err(InvalidFrame::Invalid)),
            None,
        ] {
            assert_eq!(read_state_line(&mut input, &mut line).unwrap(), expected);
            assert!(line.len() <= MAX_STATE_LINE + 1);
        }
    }
}
