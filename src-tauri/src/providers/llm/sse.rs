use std::{borrow::Cow, time::Instant};

use serde::Deserialize;

use crate::voice::Failure;

const EVENT_LIMIT: usize = 64 * 1024;
const CONTENT_LIMIT: usize = 16 * 1024;

#[derive(Clone, Copy, Default, Deserialize)]
pub(super) struct Usage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct ChatChunk {
    #[serde(default)]
    choices: Vec<Choice>,
    usage: Option<Usage>,
    error: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    index: u32,
    delta: Option<Delta>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Delta {
    content: Option<String>,
}

#[derive(Default)]
pub(super) struct ReplyStream {
    line: Vec<u8>,
    event_data: Vec<u8>,
    content: String,
    skip_lf: bool,
    finished_choice: bool,
    pub done: bool,
    pub usage: Option<Usage>,
    pub first_token_ms: Option<u128>,
}

impl ReplyStream {
    pub(super) fn answer(&self) -> Cow<'_, str> {
        answer_text(&self.content)
    }

    pub(super) fn push(&mut self, bytes: &[u8], started: Instant) -> Result<(), Failure> {
        for &byte in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            if matches!(byte, b'\r' | b'\n') {
                self.skip_lf = byte == b'\r';
                self.end_line(started)?;
                self.line.clear();
                if self.done {
                    break;
                }
            } else {
                if self.line.len() == EVENT_LIMIT {
                    return Err(Failure::LlmFailed);
                }
                self.line.push(byte);
            }
        }
        Ok(())
    }

    fn end_line(&mut self, started: Instant) -> Result<(), Failure> {
        if self.line.is_empty() {
            if !self.event_data.is_empty() {
                self.consume_event(started)?;
                self.event_data.clear();
            }
        } else if let Some(value) = self.line.strip_prefix(b"data:") {
            let value = value.strip_prefix(b" ").unwrap_or(value);
            if self.event_data.len() + value.len() + 1 > EVENT_LIMIT {
                return Err(Failure::LlmFailed);
            }
            self.event_data.extend_from_slice(value);
            self.event_data.push(b'\n');
        }
        Ok(())
    }

    fn consume_event(&mut self, started: Instant) -> Result<(), Failure> {
        let data = self.event_data.trim_ascii();
        if data.is_empty() {
            return Ok(());
        }
        if data == b"[DONE]" {
            self.done = true;
            return Ok(());
        }
        let chunk: ChatChunk = serde_json::from_slice(data).map_err(|_| Failure::LlmFailed)?;
        if chunk.error.is_some() {
            return Err(Failure::LlmFailed);
        }
        if chunk.usage.is_some() {
            self.usage = chunk.usage;
        }
        if let Some(choice) = chunk.choices.into_iter().find(|choice| choice.index == 0) {
            if let Some(content) = choice.delta.and_then(|delta| delta.content) {
                if self.content.len() + content.len() > CONTENT_LIMIT {
                    return Err(Failure::LlmFailed);
                }
                self.content.push_str(&content);
                if self.first_token_ms.is_none() && !answer_text(&self.content).trim().is_empty() {
                    self.first_token_ms = Some(started.elapsed().as_millis());
                }
            }
            self.finished_choice |= choice.finish_reason.is_some();
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<String, Failure> {
        let answer = answer_text(&self.content);
        if !(self.done || self.finished_choice) || answer.trim().is_empty() {
            return Err(Failure::LlmFailed);
        }
        Ok(answer.trim().to_owned())
    }
}

fn answer_text(text: &str) -> Cow<'_, str> {
    const TAGS: [(&str, &str); 3] = [
        ("<think>", "</think>"),
        ("<analysis>", "</analysis>"),
        ("<reasoning>", "</reasoning>"),
    ];
    if !text.contains('<') {
        return Cow::Borrowed(text);
    }

    let mut answer = String::new();
    let mut rest = text;
    while let Some(index) = rest.find('<') {
        answer.push_str(&rest[..index]);
        rest = &rest[index..];
        if let Some((open, close)) = TAGS.iter().find(|(open, _)| starts_with_tag(rest, open)) {
            let hidden = &rest[open.len()..];
            let Some((end, _)) = hidden
                .match_indices('<')
                .find(|(offset, _)| starts_with_tag(&hidden[*offset..], close))
            else {
                return Cow::Owned(answer);
            };
            rest = &hidden[end + close.len()..];
        } else if TAGS.iter().any(|(open, _)| starts_with_tag(open, rest)) {
            // A reasoning tag can span more than one content delta.
            return Cow::Owned(answer);
        } else {
            answer.push('<');
            rest = &rest[1..];
        }
    }
    answer.push_str(rest);
    Cow::Owned(answer)
}

fn starts_with_tag(text: &str, tag: &str) -> bool {
    text.as_bytes()
        .get(..tag.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(tag.as_bytes()))
}
