use std::{env, fs, io};

use reqwest::{
    Client, Error,
    header::{AUTHORIZATION, HeaderValue},
    multipart::{Form, Part},
    redirect::Policy,
};
use serde::Deserialize;

use crate::{
    audio::wav,
    config::groq_stt::{API_KEY_ENV, CONNECT_TIMEOUT, ENDPOINT, MODEL, REQUEST_TIMEOUT},
    voice::CancelToken,
};

use super::{SttError, SttFailure, SttProvider};

const RESPONSE_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroqSetupError {
    MicrophoneRequired,
    MissingKey,
    InvalidKey,
    EnvFileUnreadable,
}

pub(crate) struct GroqStt {
    authorization: HeaderValue,
}

impl GroqStt {
    pub(crate) fn from_environment() -> Result<Self, GroqSetupError> {
        let authorization = match env::var(API_KEY_ENV) {
            Ok(key) => bearer_header(&key),
            Err(env::VarError::NotUnicode(_)) => Err(GroqSetupError::InvalidKey),
            Err(env::VarError::NotPresent) => {
                let cwd = env::current_dir().map_err(|_| GroqSetupError::EnvFileUnreadable)?;
                // Tauri dev launches the daemon from src-tauri.
                let project = if cwd.ends_with("src-tauri") {
                    cwd.parent().unwrap_or(&cwd)
                } else {
                    &cwd
                };
                let contents = fs::read_to_string(project.join(".env")).map_err(|error| {
                    if error.kind() == io::ErrorKind::NotFound {
                        GroqSetupError::MissingKey
                    } else {
                        GroqSetupError::EnvFileUnreadable
                    }
                })?;
                bearer_header(dotenv_key(&contents)?)
            }
        }?;
        Ok(Self { authorization })
    }
}

fn dotenv_key(contents: &str) -> Result<&str, GroqSetupError> {
    for line in contents.lines() {
        let line = line.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != API_KEY_ENV {
            continue;
        }
        let value = value.trim_start();
        if let Some(quote @ ('\'' | '"')) = value.chars().next() {
            let (key, rest) = value[1..]
                .split_once(quote)
                .ok_or(GroqSetupError::InvalidKey)?;
            let rest = rest.trim_start();
            if !rest.is_empty() && !rest.starts_with('#') {
                return Err(GroqSetupError::InvalidKey);
            }
            return Ok(key);
        }
        return Ok(value.split('#').next().unwrap_or_default().trim_end());
    }
    Err(GroqSetupError::MissingKey)
}

fn bearer_header(key: &str) -> Result<HeaderValue, GroqSetupError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(GroqSetupError::MissingKey);
    }
    if !key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-._~+/=".contains(&byte))
    {
        return Err(GroqSetupError::InvalidKey);
    }
    let mut header =
        HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| GroqSetupError::InvalidKey)?;
    header.set_sensitive(true);
    Ok(header)
}

impl SttProvider for GroqStt {
    fn transcribe(&self, pcm: Vec<u8>, cancel: &CancelToken) -> Result<String, SttError> {
        if pcm.is_empty() {
            return Err(SttError::Failed(SttFailure::NoAudio));
        }
        let wav = wav::encode_pcm(&pcm).ok_or(SttError::Failed(SttFailure::InvalidAudio))?;
        drop(pcm);
        let authorization = self.authorization.clone();

        cancel.wait_for_transcript(async move {
            let client = client_builder()
                .https_only(true)
                .build()
                .map_err(|_| SttFailure::ClientSetup)?;
            request_transcript(&client, ENDPOINT, authorization, wav).await
        })
    }
}

fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
}

async fn request_transcript(
    client: &Client,
    endpoint: &str,
    authorization: HeaderValue,
    wav: Vec<u8>,
) -> Result<String, SttFailure> {
    let file = Part::bytes(wav)
        .file_name("speech.wav")
        .mime_str("audio/wav")
        .map_err(|_| SttFailure::ClientSetup)?;
    let form = Form::new()
        .text("model", MODEL)
        .text("response_format", "json")
        .part("file", file);
    let mut response = client
        .post(endpoint)
        .header(AUTHORIZATION, authorization)
        .multipart(form)
        .send()
        .await
        .map_err(transport_failure)?;
    if !response.status().is_success() {
        return Err(SttFailure::HttpStatus(response.status().as_u16()));
    }

    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_failure)? {
        if chunk.len() > RESPONSE_LIMIT - body.len() {
            return Err(SttFailure::InvalidResponse);
        }
        body.extend_from_slice(&chunk);
    }
    response_text(&body)
}

fn transport_failure(error: Error) -> SttFailure {
    if error.is_timeout() {
        SttFailure::Timeout
    } else {
        SttFailure::Transport
    }
}

fn response_text(bytes: &[u8]) -> Result<String, SttFailure> {
    #[derive(Deserialize)]
    struct Transcription {
        text: String,
    }

    let result: Transcription =
        serde_json::from_slice(bytes).map_err(|_| SttFailure::InvalidResponse)?;
    if result.text.trim().is_empty() {
        return Err(SttFailure::EmptyTranscript);
    }
    Ok(result.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_groq_key_from_a_dotenv_entry() {
        let key =
            dotenv_key("# comment\nOTHER=ignored\nexport GROQ_API_KEY = 'test_key' # comment\n")
                .unwrap();
        let header = bearer_header(key).unwrap();
        assert_eq!(header, "Bearer test_key");
        assert!(header.is_sensitive());
    }

    #[test]
    fn rejects_missing_or_invalid_credentials() {
        assert_eq!(
            dotenv_key("# GROQ_API_KEY=unused"),
            Err(GroqSetupError::MissingKey)
        );
        assert_eq!(
            dotenv_key("GROQ_API_KEY='unclosed"),
            Err(GroqSetupError::InvalidKey)
        );
        assert_eq!(bearer_header(""), Err(GroqSetupError::MissingKey));
        assert_eq!(
            bearer_header("test\r\nX-Injected: true"),
            Err(GroqSetupError::InvalidKey)
        );
    }

    #[test]
    fn accepts_only_a_nonempty_transcript() {
        assert_eq!(
            response_text(br#"{"text":"A test sentence."}"#).unwrap(),
            "A test sentence."
        );
        assert_eq!(
            response_text(br#"{"text":" "}"#),
            Err(SttFailure::EmptyTranscript)
        );
        assert_eq!(
            response_text(br#"{"error":{"message":"private"}}"#),
            Err(SttFailure::InvalidResponse)
        );
    }
}
