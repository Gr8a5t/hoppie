use crate::config::groq_tts::{CHUNK_CHARS, FIRST_CHUNK_MIN_CHARS, REPLY_CHARS};

#[derive(Default)]
pub(super) struct Sentences {
    source: String,
    consumed: usize,
    spoken_chars: usize,
    pub capped: bool,
}

impl Sentences {
    pub(super) fn push(&mut self, delta: &str, finished: bool) -> Vec<String> {
        if self.capped {
            return Vec::new();
        }
        self.source.push_str(delta);
        let text = plain_text(&self.source, finished);
        let mut chunks = Vec::new();
        while let Some(pending) = text.get(self.consumed..) {
            let pending = pending.trim_start();
            if pending.is_empty() {
                break;
            }
            let remaining = REPLY_CHARS - self.spoken_chars;
            if remaining == 0 {
                self.capped = true;
                break;
            }
            let limit = remaining.min(CHUNK_CHARS);
            let before = text.len() - pending.len();
            let Some(end) = next_chunk(pending, limit, self.spoken_chars == 0, finished) else {
                break;
            };
            let chunk = pending[..end].trim_end();
            self.spoken_chars += chunk.chars().count();
            self.consumed = before + end;
            chunks.push(chunk.to_owned());
        }
        chunks
    }

    pub(super) fn spoken_chars(&self) -> usize {
        self.spoken_chars
    }
}

fn byte_limit(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(index, _)| index)
}

fn next_chunk(text: &str, limit: usize, first: bool, finished: bool) -> Option<usize> {
    let bound = byte_limit(text, limit);
    let prefix = &text[..bound];
    for (position, ch) in prefix.char_indices() {
        if !matches!(ch, '.' | '!' | '?' | '。' | '！' | '？') {
            continue;
        }
        let end = position + ch.len_utf8();
        let after = &text[end..];
        let rest = after.trim_start_matches(['"', '\'', '”', '’', ')', ']', '.', '!', '?']);
        if (!rest.is_empty() && !rest.starts_with(char::is_whitespace))
            || ch == '.' && is_abbreviation(&text[..position])
            || ch == '.'
                && after.is_empty()
                && !finished
                && text[..position].ends_with(|ch: char| ch.is_ascii_digit())
        {
            continue;
        }
        return Some((text.len() - rest.len()).min(bound));
    }

    if bound < text.len() {
        return cut_at_pause(prefix, 0).or(Some(bound));
    }
    if finished {
        return Some(bound);
    }
    if first && prefix.chars().count() >= FIRST_CHUNK_MIN_CHARS {
        return cut_at_pause(prefix, FIRST_CHUNK_MIN_CHARS);
    }
    None
}

fn cut_at_pause(prefix: &str, minimum: usize) -> Option<usize> {
    let earliest = byte_limit(prefix, minimum);
    prefix
        .rfind(',')
        .map(|index| index + 1)
        .filter(|end| *end >= earliest)
        .or_else(|| prefix.rfind(' ').filter(|end| *end > 0 && *end >= earliest))
}

fn is_abbreviation(prefix: &str) -> bool {
    let word = prefix
        .rsplit_once(char::is_whitespace)
        .map_or(prefix, |(_, last)| last);
    matches!(
        word.trim_start_matches(['(', '"'])
            .to_ascii_lowercase()
            .as_str(),
        "mr" | "mrs" | "ms" | "dr" | "prof" | "st" | "vs" | "e.g" | "i.e" | "a.m" | "p.m"
    )
}

fn plain_text(mut source: &str, finished: bool) -> String {
    let mut spoken = String::with_capacity(source.len());
    let mut line_start = true;
    while let Some(ch) = source.chars().next() {
        if line_start && (source.starts_with("    ") || source.starts_with('\t')) {
            source = source.split_once('\n').map_or("", |(_, tail)| tail);
            spoken.push(' ');
            continue;
        }
        if line_start && ch.is_ascii_digit() {
            let digits = source.bytes().take_while(u8::is_ascii_digit).count();
            if let Some(tail) = source[digits..]
                .strip_prefix(". ")
                .or_else(|| source[digits..].strip_prefix(") "))
            {
                source = tail;
                continue;
            }
        }
        if ch == '`' || source.starts_with("~~~") {
            let length = source.bytes().take_while(|byte| *byte == ch as u8).count();
            let delimiter = &source[..length];
            source = source[length..]
                .split_once(delimiter)
                .map_or("", |(_, tail)| tail);
            spoken.push(' ');
            line_start = false;
            continue;
        }
        if ch == '<'
            && source[1..]
                .chars()
                .next()
                .is_none_or(|next| next.is_ascii_alphabetic() || next == '/')
        {
            let Some((tag, tail)) = source[1..].split_once('>') else {
                break;
            };
            source = tail;
            if let Some(name) = tag.split_whitespace().next() {
                let name = name.to_ascii_lowercase();
                if matches!(name.as_str(), "code" | "pre") {
                    let end = format!("</{name}>");
                    source = tail
                        .to_ascii_lowercase()
                        .find(&end)
                        .map_or("", |index| &tail[index + end.len()..]);
                }
            }
            spoken.push(' ');
            continue;
        }
        let link = source
            .strip_prefix("![")
            .or_else(|| source.strip_prefix('['));
        if let Some(link) = link {
            let Some((label, tail)) = link.split_once(']') else {
                if !finished {
                    break;
                }
                source = link;
                continue;
            };
            if tail.is_empty() && !finished {
                break;
            }
            let mut remainder = tail;
            if let Some(open) = tail.chars().next().filter(|ch| matches!(ch, '(' | '[')) {
                let close = if open == '(' { ')' } else { ']' };
                let Some(end) = closing_delimiter(tail, open, close) else {
                    break;
                };
                remainder = &tail[end..];
            }
            spoken.push_str(&plain_text(label, true));
            source = remainder;
            line_start = false;
            continue;
        }
        if starts_url(source) {
            let stop =
                source.find(|c: char| c.is_whitespace() || matches!(c, '>' | '<' | ']' | ')'));
            if stop.is_none() && !finished {
                break;
            }
            let stop = stop.unwrap_or(source.len());
            let address = &source[..stop];
            let core = address.trim_end_matches(['.', '!', '?', ',', ';', ':']);
            spoken.push_str(&address[core.len()..]);
            source = &source[stop..];
            continue;
        }

        let tail = &source[ch.len_utf8()..];
        if (ch.is_ascii_digit() || matches!(ch, '#' | '*'))
            && let Some(rest) = tail
                .strip_prefix("\u{fe0f}\u{20e3}")
                .or_else(|| tail.strip_prefix('\u{20e3}'))
        {
            source = rest;
            continue;
        }
        let bullet = line_start && matches!(ch, '>' | '-' | '+') && tail.starts_with(' ');
        if !matches!(ch, '*' | '_' | '~' | '#' | '[' | ']') && !is_emoji(ch) && !bullet {
            spoken.push(ch);
        }
        line_start = ch == '\n';
        source = tail;
    }
    spoken.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn starts_url(text: &str) -> bool {
    ["https://", "http://", "www.", "ftp://", "mailto:"]
        .iter()
        .any(|prefix| {
            text.as_bytes()
                .get(..prefix.len())
                .is_some_and(|bytes| bytes.eq_ignore_ascii_case(prefix.as_bytes()))
        })
}

fn closing_delimiter(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (index, ch) in text.char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(index + ch.len_utf8());
            }
        }
    }
    None
}

fn is_emoji(ch: char) -> bool {
    matches!(ch as u32, 0x1f000..=0x1faff | 0x2600..=0x27bf | 0x2194..=0x2199
        | 0x2300..=0x23ff | 0x200d | 0x20e3 | 0xfe0e | 0xfe0f | 0xe0020..=0xe007f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_a_finished_sentence_before_the_rest_arrives() {
        let mut sentences = Sentences::default();
        assert!(sentences.push("Dr. Jones said", false).is_empty());
        assert_eq!(
            sentences.push(" hello. And", false),
            ["Dr. Jones said hello."]
        );
        assert_eq!(sentences.push(" goodbye!", true), ["And goodbye!"]);
    }

    #[test]
    fn starts_a_long_first_sentence_at_a_word_boundary() {
        let mut sentences = Sentences::default();
        let start = "word ".repeat(14);
        let first = sentences.push(&start, false);
        assert_eq!(first.len(), 1);
        assert!(first[0].chars().count() >= FIRST_CHUNK_MIN_CHARS);
        assert!(first[0].ends_with("word"));
    }

    #[test]
    fn splits_long_sentences_at_commas_then_words_and_bounds_unicode() {
        let first = format!("{}, {}", "a".repeat(110), "bonjour ".repeat(25));
        let output = Sentences::default().push(&first, true);
        assert_eq!(output[0], format!("{},", "a".repeat(110)));
        assert!(
            output
                .iter()
                .all(|part| part.chars().count() <= CHUNK_CHARS)
        );
        let output = Sentences::default().push(&"é".repeat(220), true);
        assert_eq!(
            output.iter().map(|p| p.chars().count()).collect::<Vec<_>>(),
            [200, 20]
        );
    }

    #[test]
    fn waits_for_streamed_markup_and_removes_non_speech() {
        let mut sentences = Sentences::default();
        assert!(
            sentences
                .push("### **See** [the guide](ht", false)
                .is_empty()
        );
        assert_eq!(
            sentences.push("tps://example.org). ✅ `alert(1)`", false),
            ["See the guide."]
        );
        assert_eq!(
            sentences.push(
                "\n```js\nsecret();\n```\nVisit https://example.org/a. Thanks 🌤️!",
                true
            ),
            ["Visit .", "Thanks !"]
        );
    }

    #[test]
    fn skips_code_inside_html_tags_across_deltas() {
        let mut sentences = Sentences::default();
        assert!(
            sentences
                .push("Avoid <CODE class=\"example\">secret().", false)
                .is_empty()
        );
        assert_eq!(sentences.push("</CODE> for now.", true), ["Avoid for now."]);
    }

    #[test]
    fn caps_speech_and_leaves_already_emitted_text_consumed() {
        let mut sentences = Sentences::default();
        let mut result = sentences.push("Ready. ", false);
        result.extend(sentences.push(&"x".repeat(700), true));
        assert_eq!(result[0], "Ready.");
        assert!(sentences.capped);
        assert!(
            result
                .iter()
                .all(|part| part.chars().count() <= CHUNK_CHARS)
        );
        assert!(
            result
                .iter()
                .map(|part| part.chars().count())
                .sum::<usize>()
                <= REPLY_CHARS
        );
        assert!(sentences.push(" More.", true).is_empty());
    }
}
