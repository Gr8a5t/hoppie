use std::time::Duration;

use reqwest::{
    Client, Response, Url,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use serde::{Deserialize, Serialize};

use crate::{
    audio::wav::decode_pcm,
    config::{
        groq_stt::API_KEY_ENV,
        groq_tts::{CHUNK_CHARS, CONNECT_TIMEOUT, ENDPOINT, MODEL, REQUEST_TIMEOUT, VOICE},
    },
    providers::http,
    voice::Failure,
};

use super::{Synthesis, SynthesisError, TtsProvider};

const WAV_LIMIT: usize = 2 * 1024 * 1024;
const ERROR_LIMIT: usize = 8192;

#[derive(Clone)]
pub(crate) struct GroqTts {
    authorization: HeaderValue,
    endpoint: Url,
    timeout: Duration,
    client: Option<Client>,
}

impl GroqTts {
    pub(crate) fn from_environment() -> Result<Self, Failure> {
        Ok(Self {
            authorization: http::authorization(API_KEY_ENV)?,
            endpoint: Url::parse(ENDPOINT).map_err(|_| Failure::TtsUnavailable)?,
            timeout: REQUEST_TIMEOUT,
            client: None,
        })
    }

    pub(crate) fn for_turn(&self) -> Result<Self, Failure> {
        // Keep connections available for this reply. The idle daemon holds only the key and URL.
        let client = http::client_builder(CONNECT_TIMEOUT, self.timeout)
            .https_only(self.endpoint.scheme() == "https")
            .build()
            .map_err(|_| Failure::TtsUnavailable)?;
        Ok(Self {
            client: Some(client),
            ..self.clone()
        })
    }

    #[cfg(test)]
    pub(crate) fn mock(endpoint: Url, timeout: Duration) -> Self {
        Self {
            authorization: HeaderValue::from_static("Bearer mock-token"),
            endpoint,
            timeout,
            client: None,
        }
    }
}

impl TtsProvider for GroqTts {
    async fn synthesize(&self, text: &str) -> Result<Synthesis, SynthesisError> {
        #[derive(Serialize)]
        struct Request<'a> {
            model: &'static str,
            voice: &'static str,
            input: &'a str,
            response_format: &'static str,
        }

        if text.trim().is_empty() || text.chars().count() > CHUNK_CHARS {
            return Err(Failure::TtsUnavailable.into());
        }
        let body = serde_json::to_vec(&Request {
            model: MODEL,
            voice: VOICE,
            input: text,
            response_format: "wav",
        })
        .map_err(|_| Failure::TtsUnavailable)?;
        let client = self.client.as_ref().ok_or(Failure::TtsUnavailable)?;
        let response = client
            .post(self.endpoint.clone())
            .header(AUTHORIZATION, self.authorization.clone())
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "audio/wav")
            .body(body)
            .send()
            .await
            .map_err(|_| Failure::NetworkOrTimeout)?;
        let status = response.status();
        if !status.is_success() {
            return Err(SynthesisError {
                category: response_failure(response).await,
                http_status: Some(status.as_u16()),
                response_bytes: None,
            });
        }
        let wav = read_body(response, WAV_LIMIT)
            .await
            .map_err(|category| SynthesisError {
                category,
                http_status: Some(status.as_u16()),
                response_bytes: None,
            })?;
        let wav_bytes = wav.len();
        let audio = decode_pcm(wav).ok_or(SynthesisError {
            category: Failure::TtsUnavailable,
            http_status: Some(status.as_u16()),
            response_bytes: Some(wav_bytes),
        })?;
        Ok(Synthesis { audio, wav_bytes })
    }
}

async fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, Failure> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(Failure::TtsUnavailable);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| Failure::NetworkOrTimeout)?
    {
        if chunk.len() > limit - body.len() {
            return Err(Failure::TtsUnavailable);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn response_failure(response: Response) -> Failure {
    let status = response.status().as_u16();
    if matches!(status, 400 | 403 | 412)
        && let Ok(body) = read_body(response, ERROR_LIMIT).await
        && requires_terms(&body)
    {
        return Failure::TtsTermsNotAccepted;
    }
    match status {
        401 | 403 => Failure::KeyRejected,
        408 | 504 => Failure::NetworkOrTimeout,
        429 => Failure::RateLimited,
        _ => Failure::TtsUnavailable,
    }
}

fn requires_terms(body: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Envelope {
        error: ServiceError,
    }
    #[derive(Deserialize)]
    struct ServiceError {
        code: Option<String>,
        message: Option<String>,
    }

    let Ok(Envelope { error }) = serde_json::from_slice(body) else {
        return false;
    };
    if error.code.is_some_and(|code| {
        matches!(
            code.as_str(),
            "model_terms_required"
                | "terms_not_accepted"
                | "model_terms_not_accepted"
                | "terms_required"
        )
    }) {
        return true;
    }
    error.message.is_some_and(|message| {
        let message = message.to_ascii_lowercase();
        message.contains("terms") && message.contains("accept")
    })
}
