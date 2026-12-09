use reqwest::{
    Client, Error,
    header::{AUTHORIZATION, HeaderValue},
    multipart::{Form, Part},
};
use serde::Deserialize;

use crate::{
    audio::wav,
    config::groq_stt::{API_KEY_ENV, CONNECT_TIMEOUT, ENDPOINT, MODEL, REQUEST_TIMEOUT},
    providers::http::{self, KeyError},
    voice::{CancelToken, HttpWaitError},
};

use super::{SttError, SttFailure, SttProvider};

const RESPONSE_LIMIT: usize = 64 * 1024;

pub(crate) struct GroqStt {
    authorization: HeaderValue,
}

impl GroqStt {
    pub(crate) fn from_environment() -> Result<Self, KeyError> {
        Ok(Self {
            authorization: http::authorization(API_KEY_ENV)?,
        })
    }
}

impl SttProvider for GroqStt {
    fn transcribe(&self, pcm: Vec<u8>, cancel: &CancelToken) -> Result<String, SttError> {
        if pcm.is_empty() {
            return Err(SttError::Failed(SttFailure::NoAudio));
        }
        let wav = wav::encode_pcm(&pcm).ok_or(SttError::Failed(SttFailure::InvalidAudio))?;
        drop(pcm);
        let authorization = self.authorization.clone();

        let response = cancel
            .wait_for_http(REQUEST_TIMEOUT, async move {
                let client = http::client_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT)
                    .https_only(true)
                    .build()
                    .map_err(|_| SttFailure::ClientSetup)?;
                request_transcript(&client, ENDPOINT, authorization, wav).await
            })
            .map_err(|error| match error {
                HttpWaitError::Interrupted(event) => SttError::Interrupted(event),
                HttpWaitError::Timeout => SttError::Failed(SttFailure::Timeout),
            })?;
        response.map_err(SttError::Failed)
    }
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
