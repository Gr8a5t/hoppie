use std::{
    io::{self, BufRead, BufReader, Read},
    thread,
    time::Duration,
};
use tauri::AppHandle;

use crate::{
    events::{move_bubble, summon},
    logging::new_request_id,
    platform::{self, ControlSocket},
};

const SUMMON_COMMAND: &[u8] = b"summon\n";
const MOVE_COMMAND: &[u8] = b"move\n";
const MAX_COMMAND_BYTES: usize = 64;

pub(crate) fn send_summon() -> io::Result<()> {
    platform::send_control_command(SUMMON_COMMAND)
}

pub(crate) fn send_move() -> io::Result<()> {
    platform::send_control_command(MOVE_COMMAND)
}

pub(crate) fn listen(app: &AppHandle, socket: &ControlSocket) -> io::Result<()> {
    let listener = socket.listener()?;
    let app = app.clone();
    thread::Builder::new()
        .name("cli-trigger".into())
        .spawn(move || {
            for connection in listener.incoming() {
                let stream = match connection {
                    Ok(stream) => stream,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        tracing::error!(%error, "CLI listener stopped");
                        break;
                    }
                };
                match stream
                    .set_read_timeout(Some(Duration::from_millis(250)))
                    .and_then(|()| read_command(stream))
                {
                    Ok(ParsedCommand::Summon) => {
                        let request_id = new_request_id();
                        tracing::info!(%request_id, "CLI summon received");
                        summon(&app, &request_id);
                    }
                    Ok(ParsedCommand::Move) => {
                        let request_id = new_request_id();
                        tracing::info!(%request_id, "CLI move received");
                        move_bubble(&app, &request_id);
                    }
                    Ok(ParsedCommand::Unknown) => tracing::warn!("Ignored unknown CLI command"),
                    Ok(ParsedCommand::TooLong) => {
                        tracing::warn!("Ignored CLI command longer than 64 bytes")
                    }
                    Err(error) => tracing::warn!(%error, "Could not read CLI command"),
                }
            }
        })?;
    tracing::info!(path = %socket.path().display(), "CLI listener ready");
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum ParsedCommand {
    Summon,
    Move,
    Unknown,
    TooLong,
}

fn read_command(input: impl Read) -> io::Result<ParsedCommand> {
    let mut line = Vec::with_capacity(MAX_COMMAND_BYTES + 1);
    let mut reader = BufReader::new(input.take((MAX_COMMAND_BYTES + 1) as u64));
    reader.read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    Ok(match line.as_slice() {
        b"summon" => ParsedCommand::Summon,
        b"move" => ParsedCommand::Move,
        bytes if bytes.len() > MAX_COMMAND_BYTES => ParsedCommand::TooLong,
        _ => ParsedCommand::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::{ParsedCommand, read_command};

    #[test]
    fn accepts_only_whitelisted_commands() {
        for (line, expected) in [
            (b"summon\n".as_slice(), ParsedCommand::Summon),
            (b"summon".as_slice(), ParsedCommand::Summon),
            (b"move\n".as_slice(), ParsedCommand::Move),
            (b"move".as_slice(), ParsedCommand::Move),
            (b"summon extra\n".as_slice(), ParsedCommand::Unknown),
            (b"move extra\n".as_slice(), ParsedCommand::Unknown),
            (b"reset-position\n".as_slice(), ParsedCommand::Unknown),
            (b"\xff\n".as_slice(), ParsedCommand::Unknown),
        ] {
            assert_eq!(read_command(line).unwrap(), expected);
        }
    }

    #[test]
    fn reads_only_the_bounded_first_line() {
        let mut at_limit = [b'x'; 65];
        at_limit[64] = b'\n';
        assert_eq!(
            read_command(at_limit.as_slice()).unwrap(),
            ParsedCommand::Unknown
        );

        let over_limit = [b'x'; 100];
        let mut input = over_limit.as_slice();
        assert_eq!(read_command(&mut input).unwrap(), ParsedCommand::TooLong);
        assert_eq!(input.len(), over_limit.len() - 65);
    }
}
