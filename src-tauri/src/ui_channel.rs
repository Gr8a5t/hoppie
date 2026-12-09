use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    path::PathBuf,
    sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};

use crate::{
    bubble_move::BubbleMode,
    events::{BubbleState, receive_bubble_mode, receive_bubble_state},
    platform::{self, RuntimeSocket},
};

pub(crate) const STATE_CHANNEL_ENV: &str = "HOPPIE_UI_STATE_CHANNEL";
const MAX_STATE_LINE: usize = 256;
const DEMO_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UiMessage {
    State(BubbleState),
    Mode(BubbleMode),
}

impl UiMessage {
    fn send(self, mut stream: impl Write, request_id: &str) -> io::Result<()> {
        let (field, value) = match self {
            Self::State(state) => ("state", state.name()),
            Self::Mode(mode) => ("mode", mode.name()),
        };
        writeln!(stream, r#"{{"{field}":"{value}"}}"#)?;
        match self {
            Self::State(_) => tracing::info!(%request_id, state = value, "UI state sent"),
            Self::Mode(_) => tracing::info!(%request_id, mode = value, "UI mode sent"),
        }
        Ok(())
    }
}

enum ChannelCommand {
    Update(UiMessage, String),
    Stop,
}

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

    pub(crate) fn serve(
        &self,
        request_id: &str,
        initial_mode: BubbleMode,
        voice_state: Option<BubbleState>,
    ) -> io::Result<StateChannel> {
        let socket = RuntimeSocket::bind_ui(self.path.clone())?;
        let listener = socket.listener()?;
        let (commands, incoming) = mpsc::channel();
        let demo = self.demo && voice_state.is_none();
        let worker_request = request_id.to_owned();
        thread::Builder::new()
            .name("ui-state-send".into())
            .spawn(move || {
                let request_id = worker_request;
                let result: io::Result<()> = (|| {
                    let (mut stream, _) = listener.accept()?;
                    let (mut state, mut state_request) =
                        (voice_state.unwrap_or_default(), request_id.clone());
                    let (mut mode, mut mode_request) = (initial_mode, request_id.clone());
                    loop {
                        match incoming.try_recv() {
                            Ok(ChannelCommand::Update(UiMessage::State(value), request)) => {
                                (state, state_request) = (value, request);
                            }
                            Ok(ChannelCommand::Update(UiMessage::Mode(value), request)) => {
                                (mode, mode_request) = (value, request);
                            }
                            Ok(ChannelCommand::Stop) | Err(TryRecvError::Disconnected) => {
                                return Ok(());
                            }
                            Err(TryRecvError::Empty) => break,
                        }
                    }
                    stream.set_write_timeout(Some(Duration::from_millis(250)))?;
                    UiMessage::State(state).send(&mut stream, &state_request)?;
                    UiMessage::Mode(mode).send(&mut stream, &mode_request)?;
                    let mut next_demo = Instant::now() + DEMO_INTERVAL;
                    loop {
                        let command = if demo {
                            incoming
                                .recv_timeout(next_demo.saturating_duration_since(Instant::now()))
                        } else {
                            incoming.recv().map_err(|_| RecvTimeoutError::Disconnected)
                        };
                        match command {
                            Ok(ChannelCommand::Update(message, request)) => {
                                message.send(&mut stream, &request)?
                            }
                            Err(RecvTimeoutError::Timeout) => {
                                state = state.next();
                                UiMessage::State(state).send(&mut stream, &request_id)?;
                                next_demo = Instant::now() + DEMO_INTERVAL;
                            }
                            Ok(ChannelCommand::Stop) | Err(RecvTimeoutError::Disconnected) => {
                                return Ok(());
                            }
                        }
                    }
                })();
                if let Err(error) = result {
                    tracing::warn!(%request_id, %error, "Could not serve UI states");
                }
            })?;
        tracing::info!(%request_id, path = %socket.path().display(), demo, "UI state socket ready");
        Ok(StateChannel { socket, commands })
    }
}

pub(crate) struct StateChannel {
    socket: RuntimeSocket,
    commands: Sender<ChannelCommand>,
}

impl StateChannel {
    pub(crate) fn send_mode(&self, mode: BubbleMode, request_id: &str) -> io::Result<()> {
        self.send(UiMessage::Mode(mode), request_id)
    }

    pub(crate) fn send_state(&self, state: BubbleState, request_id: &str) -> io::Result<()> {
        self.send(UiMessage::State(state), request_id)
    }

    pub(crate) fn close_stream(&self) {
        // Keep the address reachable so a child still starting can connect and get EOF.
        let _ = self.commands.send(ChannelCommand::Stop);
    }

    fn send(&self, message: UiMessage, request_id: &str) -> io::Result<()> {
        self.commands
            .send(ChannelCommand::Update(message, request_id.to_owned()))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "UI state sender has stopped"))
    }
}

impl Drop for StateChannel {
    fn drop(&mut self) {
        if self.commands.send(ChannelCommand::Stop).is_ok() {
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
            Self::Speaking | Self::Error => Self::Idle,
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
                match read_message(&mut reader, &mut line) {
                    Ok(Some(Ok(UiMessage::State(state)))) => receive_bubble_state(&window, state),
                    Ok(Some(Ok(UiMessage::Mode(mode)))) => receive_bubble_mode(&window, mode, &request_id),
                    Ok(Some(Err(InvalidFrame::TooLong))) => {
                        tracing::warn!(%request_id, "Ignored UI message longer than 256 bytes");
                    }
                    Ok(Some(Err(InvalidFrame::Invalid))) => {
                        tracing::warn!(%request_id, "Ignored invalid UI message or unknown state or mode");
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(%request_id, %error, "Could not read UI states");
                        break;
                    }
                }
            }
            tracing::info!(%request_id, "UI state socket closed");
            if let Err(error) = window.close() {
                tracing::warn!(%request_id, %error, "Could not close bubble after socket disconnect");
                window.app_handle().exit(0);
            }
        })?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum InvalidFrame {
    TooLong,
    Invalid,
}

fn read_message(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> io::Result<Option<Result<UiMessage, InvalidFrame>>> {
    line.clear();
    let read = (&mut *reader)
        .take((MAX_STATE_LINE + 1) as u64)
        .read_until(b'\n', line)?;
    if read == 0 {
        return Ok(None);
    }
    let frame = if let Some(payload) = line.strip_suffix(b"\n") {
        parse_message(payload).ok_or(InvalidFrame::Invalid)
    } else if read > MAX_STATE_LINE {
        reader.skip_until(b'\n')?;
        Err(InvalidFrame::TooLong)
    } else {
        Err(InvalidFrame::Invalid)
    };
    Ok(Some(frame))
}

fn parse_message(payload: &[u8]) -> Option<UiMessage> {
    fn trim_json_space(value: &str) -> &str {
        value.trim_matches([' ', '\t', '\r', '\n'])
    }

    let object = trim_json_space(str::from_utf8(payload).ok()?);
    let (field, value) = object
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split_once(':')?;
    match (trim_json_space(field), trim_json_space(value)) {
        ("\"state\"", "\"idle\"") => Some(UiMessage::State(BubbleState::Idle)),
        ("\"state\"", "\"listening\"") => Some(UiMessage::State(BubbleState::Listening)),
        ("\"state\"", "\"thinking\"") => Some(UiMessage::State(BubbleState::Thinking)),
        ("\"state\"", "\"speaking\"") => Some(UiMessage::State(BubbleState::Speaking)),
        ("\"state\"", "\"error\"") => Some(UiMessage::State(BubbleState::Error)),
        ("\"mode\"", "\"move\"") => Some(UiMessage::Mode(BubbleMode::Move)),
        ("\"mode\"", "\"normal\"") => Some(UiMessage::Mode(BubbleMode::Normal)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::{fs::DirBuilderExt, net::UnixStream},
    };

    #[test]
    fn accepts_only_known_states_and_modes_in_single_field_frames() {
        use BubbleState::*;
        for state in [Idle, Listening, Thinking, Speaking, Error] {
            let frame = format!(" {{ \"state\" : \"{}\" }}\r", state.name());
            assert_eq!(
                parse_message(frame.as_bytes()),
                Some(UiMessage::State(state))
            );
        }
        for mode in [BubbleMode::Move, BubbleMode::Normal] {
            let frame = format!(" {{ \"mode\" : \"{}\" }}\r", mode.name());
            assert_eq!(parse_message(frame.as_bytes()), Some(UiMessage::Mode(mode)));
        }
        for frame in [
            br#"{"state":"unknown"}"#.as_slice(),
            br#"{"state":"idle","extra":true}"#,
            br#"{"state":"idle" "#,
            br#"{"state":23}"#,
            br#"{"mode":"reset"}"#,
            br#"{"mode":"move","mode":"normal"}"#,
            br#"{"mode":"move","state":"idle"}"#,
            br#"{"mode":{"move":null}}"#,
            br#"{"command":"summon"}"#,
            b"\xff",
        ] {
            assert_eq!(parse_message(frame), None);
        }
    }

    #[test]
    fn bounds_lines_and_recovers_after_a_rejection() {
        let mut input = br#"{"state":"idle"}"#.to_vec();
        input.resize(MAX_STATE_LINE, b' ');
        input.push(b'\n');
        input.extend([b'x'; MAX_STATE_LINE * 4]);
        input.extend(b"\n{\"mode\":\"move\"}\n{\"state\":\"speaking\"}\n{\"state\":\"thinking\"}");
        let mut input = BufReader::new(input.as_slice());
        let mut line = Vec::with_capacity(MAX_STATE_LINE + 1);
        for expected in [
            Some(Ok(UiMessage::State(BubbleState::Idle))),
            Some(Err(InvalidFrame::TooLong)),
            Some(Ok(UiMessage::Mode(BubbleMode::Move))),
            Some(Ok(UiMessage::State(BubbleState::Speaking))),
            Some(Err(InvalidFrame::Invalid)),
            None,
        ] {
            assert_eq!(read_message(&mut input, &mut line).unwrap(), expected);
            assert!(line.len() <= MAX_STATE_LINE + 1);
        }
    }

    #[test]
    fn a_close_queued_before_connection_still_delivers_eof() {
        let request_id = crate::logging::new_request_id();
        let runtime = env::temp_dir().join(format!("hoppie-ui-test-{request_id}"));
        fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let source = StateSource {
            path: runtime.join("hoppie/ui.sock"),
            demo: false,
        };
        let channel = source
            .serve(
                &request_id,
                BubbleMode::Normal,
                Some(BubbleState::Listening),
            )
            .unwrap();
        channel.close_stream();

        let mut stream = UnixStream::connect(&source.path).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        drop(channel);
        assert!(!source.path.exists());
        fs::remove_dir_all(runtime).unwrap();
    }
}
