use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

use reqwest::Url;

use crate::{
    audio::wav,
    config::groq_tts::{MODEL, VOICE},
    voice::Failure,
};

use super::{GroqTts, TtsProvider};

pub(crate) fn listener(timeout: Duration) -> (TcpListener, GroqTts) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let endpoint = Url::parse(&format!(
        "http://{}/v1/audio/speech",
        listener.local_addr().unwrap()
    ))
    .unwrap();
    let provider = GroqTts::mock(endpoint, timeout).for_turn().unwrap();
    (listener, provider)
}

pub(crate) fn request(listener: &TcpListener) -> (TcpStream, serde_json::Value) {
    let (mut socket, _) = listener.accept().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut reader = BufReader::new(&mut socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim_end(), "POST /v1/audio/speech HTTP/1.1");
    let mut length = None;
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.trim_end().split_once(':').unwrap();
        if key.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; length.unwrap()];
    reader.read_exact(&mut body).unwrap();
    (socket, serde_json::from_slice(&body).unwrap())
}

pub(crate) fn respond(mut socket: TcpStream, status: &str, body: &[u8]) {
    write!(
        socket,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    socket.write_all(body).unwrap();
}

pub(crate) fn assert_disconnected(mut socket: TcpStream) {
    match socket.read(&mut [0; 1]) {
        Ok(0) => (),
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => (),
        _ => panic!("synthesis request should disconnect"),
    }
}

#[test]
fn synthesizes_wav_with_the_configured_voice() {
    let (listener, provider) = listener(Duration::from_secs(3));
    let server = thread::spawn(move || {
        let (socket, body) = request(&listener);
        assert_eq!(
            body,
            serde_json::json!({"model": MODEL, "voice": VOICE, "input": "A test reply.", "response_format": "wav"})
        );
        respond(socket, "200 OK", &wav::encode_pcm(&[0x42, 0x09]).unwrap());
    });
    let result = tauri::async_runtime::block_on(provider.synthesize("A test reply.")).unwrap();
    assert_eq!(result.audio.pcm, [0x42, 0x09]);
    assert_eq!(result.audio.format.rate, 16_000);
    assert_eq!(result.wav_bytes, 46);
    server.join().unwrap();
}

fn status_case(status: &'static str, body: &'static [u8], failure: Failure) {
    let (listener, provider) = listener(Duration::from_secs(3));
    let server = thread::spawn(move || respond(request(&listener).0, status, body));
    let error = tauri::async_runtime::block_on(provider.synthesize("Test."))
        .err()
        .unwrap();
    assert_eq!(error.category, failure);
    assert_eq!(error.http_status, Some(status[..3].parse().unwrap()));
    server.join().unwrap();
}

#[test]
fn maps_429_to_rate_limit() {
    status_case("429 Too Many Requests", b"", Failure::RateLimited);
}

#[test]
fn maps_401_to_key_rejected() {
    status_case("401 Unauthorized", b"", Failure::KeyRejected);
}

#[test]
fn maps_the_provider_terms_error() {
    status_case(
        "403 Forbidden",
        br#"{"error":{"code":"model_terms_required"}}"#,
        Failure::TtsTermsNotAccepted,
    );
}

#[test]
fn caps_the_request_when_the_wav_download_stalls() {
    let (listener, provider) = listener(Duration::from_millis(450));
    let server = thread::spawn(move || {
        let (mut socket, _) = request(&listener);
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 80\r\n\r\nRIFF")
            .unwrap();
        assert_disconnected(socket);
    });
    let result = tauri::async_runtime::block_on(provider.synthesize("Test."));
    let error = result.err().unwrap();
    assert_eq!(error.category, Failure::NetworkOrTimeout);
    assert_eq!(error.http_status, Some(200));
    server.join().unwrap();
}
