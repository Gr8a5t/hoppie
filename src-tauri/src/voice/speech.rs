use std::{
    collections::{BTreeMap, VecDeque},
    sync::mpsc::Sender,
    time::Instant,
};

use tauri::async_runtime::{self, JoinHandle};

use crate::{
    audio::wav::{AudioFormat, PcmAudio},
    config::groq_tts::{MAX_IN_FLIGHT, REPLY_CHARS, VOICE},
    platform::{self, Playback, PlaybackEvent, PlayerCommand},
    providers::tts::{GroqTts, Synthesis, SynthesisError, TtsProvider},
};

use super::{CancelToken, Event, Failure, Signal, sentences::Sentences};

pub(super) enum Update {
    Text(String),
    Reply(Result<String, Event>),
    Chunk {
        index: usize,
        elapsed_ms: u128,
        result: Result<Synthesis, SynthesisError>,
    },
    Playback(PlaybackEvent),
}

#[cfg(test)]
mod tests {
    use std::{process::Command, sync::mpsc, thread, time::Duration};

    use crate::{
        audio::wav,
        providers::tts::tests::{assert_disconnected, listener, request, respond},
    };

    use super::*;

    #[test]
    fn plays_two_prefetched_chunks_in_order_and_drains_one_player() {
        let (listener, provider) = listener(Duration::from_secs(4));
        let server = thread::spawn(move || {
            // Wait for both requests before responding, and complete the second chunk first.
            let mut requests = [request(&listener), request(&listener)];
            requests.sort_by_key(|(_, body)| body["input"].as_str() == Some("First sentence."));
            let [(second, second_body), (first, first_body)] = requests;
            assert_eq!(first_body["input"], "First sentence.");
            assert_eq!(second_body["input"], "Second sentence.");
            respond(second, "200 OK", &wav::encode_pcm(b"bb").unwrap());
            respond(first, "200 OK", &wav::encode_pcm(b"aa").unwrap());
        });
        let (events, cancel) = CancelToken::channel();
        let (playback_started, playing) = mpsc::channel();
        let worker = thread::spawn(move || {
            Speech::new(&provider, "test", Instant::now(), None)
                .unwrap()
                .run_with_player(
                    &cancel,
                    || {
                        playback_started.send(()).unwrap();
                        Ok(())
                    },
                    |_| {
                        let mut command = Command::new("/bin/sh");
                        command.args(["-c", "printf 'streaming\\n'; test \"$(cat)\" = aabb"]);
                        vec![PlayerCommand {
                            name: "test-player",
                            command,
                            streaming_marker: Some(b"streaming"),
                        }]
                    },
                )
        });
        events
            .send(Signal::Speech(Update::Text(
                "First sentence. Second sentence.".into(),
            )))
            .unwrap();
        playing.recv_timeout(Duration::from_secs(3)).unwrap();
        let reply = "First sentence. Second sentence.";
        events
            .send(Signal::Speech(Update::Reply(Ok(reply.into()))))
            .unwrap();
        assert_eq!(worker.join().unwrap(), Ok(reply.into()));
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires a local PipeWire session and pw-play"]
    fn measures_five_loopback_turns_to_pipewire() {
        let mut first_audio_ms = Vec::new();
        for _ in 0..5 {
            let (listener, provider) = listener(Duration::from_secs(4));
            let server = thread::spawn(move || {
                let mut wav = wav::encode_pcm(&vec![0; 19_200]).unwrap();
                wav[24..28].copy_from_slice(&24_000_u32.to_le_bytes());
                wav[28..32].copy_from_slice(&48_000_u32.to_le_bytes());
                for _ in 0..2 {
                    respond(request(&listener).0, "200 OK", &wav);
                }
            });
            let (events, cancel) = CancelToken::channel();
            let reply = "First sentence. Second sentence.";
            events
                .send(Signal::Speech(Update::Text(reply.into())))
                .unwrap();
            events
                .send(Signal::Speech(Update::Reply(Ok(reply.into()))))
                .unwrap();
            let started = Instant::now();
            let answer = Speech::new(&provider, "loopback", started, None)
                .unwrap()
                .run_with_player(
                    &cancel,
                    || {
                        first_audio_ms.push(started.elapsed().as_millis());
                        Ok(())
                    },
                    |format| {
                        platform::player_commands(format)
                            .into_iter()
                            .filter(|candidate| candidate.name == "pw-play")
                            .collect()
                    },
                );
            assert_eq!(answer, Ok(reply.into()));
            server.join().unwrap();
        }
        assert_eq!(first_audio_ms.len(), 5);
        println!("loopback first audio (ms): {first_audio_ms:?}");
    }

    #[test]
    fn summon_during_playback_aborts_prefetched_synthesis() {
        let (listener, provider) = listener(Duration::from_secs(4));
        let (request_started, pending) = mpsc::channel();
        let server = thread::spawn(move || {
            respond(
                request(&listener).0,
                "200 OK",
                &wav::encode_pcm(&vec![0; 32_000]).unwrap(),
            );
            let (socket, _) = request(&listener);
            request_started.send(()).unwrap();
            assert_disconnected(socket);
        });
        let (events, cancel) = CancelToken::channel();
        let (playback_started, playing) = mpsc::channel();
        let worker = thread::spawn(move || {
            Speech::new(&provider, "test", Instant::now(), None)
                .unwrap()
                .run_with_player(
                    &cancel,
                    || {
                        playback_started.send(()).unwrap();
                        Ok(())
                    },
                    |_| {
                        vec![PlayerCommand {
                            name: "test-player",
                            command: {
                                let mut command = Command::new("/bin/sh");
                                command.args(["-c", "printf 'streaming\\n'; exec sleep 30"]);
                                command
                            },
                            streaming_marker: Some(b"streaming"),
                        }]
                    },
                )
        });
        events
            .send(Signal::Speech(Update::Text("First sentence.".into())))
            .unwrap();
        playing.recv_timeout(Duration::from_secs(3)).unwrap();
        events
            .send(Signal::Speech(Update::Text(" Second sentence.".into())))
            .unwrap();
        pending.recv_timeout(Duration::from_secs(3)).unwrap();
        events.send(Signal::Input(Event::Summon)).unwrap();
        assert_eq!(worker.join().unwrap(), Err(Event::Summon));
        server.join().unwrap();
    }
}

pub(super) struct RequestTask(pub(super) JoinHandle<()>);

impl Drop for RequestTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct Speech {
    provider: GroqTts,
    request_id: String,
    started: Instant,
    source: Option<RequestTask>,
    sentences: Sentences,
    queued: VecDeque<(usize, String)>,
    requests: BTreeMap<usize, RequestTask>,
    ready: BTreeMap<usize, PcmAudio>,
    chunk_count: usize,
    next_audio: usize,
    reply: Option<String>,
    playback: Option<Playback>,
    format: Option<AudioFormat>,
    writing: bool,
    draining: bool,
    first_audio_ms: Option<u128>,
    player: Option<&'static str>,
}

impl Speech {
    pub(super) fn new(
        provider: &GroqTts,
        request_id: &str,
        started: Instant,
        source: Option<RequestTask>,
    ) -> Result<Self, Event> {
        Ok(Self {
            provider: provider.for_turn().map_err(Event::Failed)?,
            request_id: request_id.into(),
            started,
            source,
            sentences: Sentences::default(),
            queued: VecDeque::new(),
            requests: BTreeMap::new(),
            ready: BTreeMap::new(),
            chunk_count: 0,
            next_audio: 0,
            reply: None,
            playback: None,
            format: None,
            writing: false,
            draining: false,
            first_audio_ms: None,
            player: None,
        })
    }

    pub(super) fn run(
        self,
        cancel: &CancelToken,
        on_start: impl FnMut() -> Result<(), Event>,
    ) -> Result<String, Event> {
        self.run_with_player(cancel, on_start, platform::player_commands)
    }

    fn run_with_player(
        mut self,
        cancel: &CancelToken,
        mut on_start: impl FnMut() -> Result<(), Event>,
        player_commands: impl Fn(AudioFormat) -> Vec<PlayerCommand>,
    ) -> Result<String, Event> {
        let result = self.drive(cancel, &mut on_start, &player_commands);
        // Abort requests and join the playback worker before leaving speaking.
        drop(self.source.take());
        self.requests.clear();
        drop(self.playback.take());
        let playback_result = match &result {
            Ok(_) if self.first_audio_ms.is_some() => "drained",
            Ok(_) => "empty",
            Err(Event::Failed(_)) => "failed",
            Err(_) => "cancelled",
        };
        tracing::info!(request_id = %self.request_id, provider = "groq", voice = VOICE,
            chunk_count = self.chunk_count, chunks_submitted = self.next_audio,
            first_audio_ms = ?self.first_audio_ms, total_ms = self.started.elapsed().as_millis(),
            player = ?self.player, playback_result, "TTS turn finished");
        result
    }

    fn drive(
        &mut self,
        cancel: &CancelToken,
        on_start: &mut impl FnMut() -> Result<(), Event>,
        player_commands: &impl Fn(AudioFormat) -> Vec<PlayerCommand>,
    ) -> Result<String, Event> {
        loop {
            match cancel.incoming.recv().map_err(|_| Event::UiClosed)? {
                Signal::Input(event) => return Err(event),
                Signal::UiReady => cancel.ui_ready.set(true),
                Signal::Mic(_) | Signal::HttpReady => (),
                Signal::Speech(Update::Text(text)) => self.add_text(&text, false),
                Signal::Speech(Update::Reply(reply)) => {
                    self.reply = Some(reply?);
                    drop(self.source.take());
                    self.add_text("", true);
                }
                Signal::Speech(Update::Chunk {
                    index,
                    elapsed_ms,
                    result,
                }) => {
                    self.requests.remove(&index);
                    self.chunk_ready(index, elapsed_ms, result)?;
                }
                Signal::Speech(Update::Playback(PlaybackEvent::Started {
                    player,
                    pid,
                    at,
                    format,
                })) => {
                    self.player = Some(player);
                    tracing::info!(request_id = %self.request_id, provider = "groq", voice = VOICE, player, pid,
                        sample_rate = format.rate, channels = format.channels, sample_format = ?format.samples,
                        "TTS player streaming");
                    if self.first_audio_ms.is_none() {
                        self.first_audio_ms =
                            Some(at.saturating_duration_since(self.started).as_millis());
                        on_start()?;
                    }
                }
                Signal::Speech(Update::Playback(PlaybackEvent::Written)) => self.writing = false,
                Signal::Speech(Update::Playback(PlaybackEvent::Finished(result))) => {
                    result.map_err(|_| Event::Failed(Failure::TtsUnavailable))?;
                    return self
                        .reply
                        .take()
                        .ok_or(Event::Failed(Failure::TtsUnavailable));
                }
            }

            self.submit_audio(&cancel.signals, player_commands)?;
            self.prefetch(&cancel.signals);
            if self.reply.is_some()
                && self.next_audio == self.chunk_count
                && !self.writing
                && !self.draining
            {
                if let Some(playback) = &self.playback {
                    self.draining = true;
                    playback
                        .drain()
                        .map_err(|_| Event::Failed(Failure::TtsUnavailable))?;
                } else {
                    return Ok(self.reply.take().unwrap());
                }
            }
        }
    }

    fn add_text(&mut self, delta: &str, finished: bool) {
        let was_capped = self.sentences.capped;
        for text in self.sentences.push(delta, finished) {
            self.queued.push_back((self.chunk_count, text));
            self.chunk_count += 1;
        }
        if self.sentences.capped && !was_capped {
            tracing::info!(request_id = %self.request_id, provider = "groq", voice = VOICE,
                limit_chars = REPLY_CHARS, spoken_chars = self.sentences.spoken_chars(), "TTS reply capped");
        }
    }

    fn prefetch(&mut self, signals: &Sender<Signal>) {
        while self.requests.len() + self.ready.len() < MAX_IN_FLIGHT {
            let Some((index, text)) = self.queued.pop_front() else {
                break;
            };
            let provider = self.provider.clone();
            let signals = signals.clone();
            let task = async_runtime::spawn(async move {
                let started = Instant::now();
                let result = provider.synthesize(&text).await;
                let elapsed_ms = started.elapsed().as_millis();
                let _ = signals.send(Signal::Speech(Update::Chunk {
                    index,
                    elapsed_ms,
                    result,
                }));
            });
            self.requests.insert(index, RequestTask(task));
        }
    }

    fn chunk_ready(
        &mut self,
        index: usize,
        elapsed_ms: u128,
        result: Result<Synthesis, SynthesisError>,
    ) -> Result<(), Event> {
        let request_id = &self.request_id;
        let chunk = index + 1;
        match result {
            Ok(Synthesis { audio, wav_bytes }) => {
                tracing::info!(%request_id, provider = "groq", voice = VOICE, chunk, elapsed_ms,
                    audio_bytes = wav_bytes, pcm_bytes = audio.pcm.len(), "TTS chunk synthesized");
                self.ready.insert(index, audio);
                Ok(())
            }
            Err(SynthesisError {
                category,
                http_status,
                response_bytes,
            }) => {
                tracing::warn!(%request_id, provider = "groq", voice = VOICE, chunk, elapsed_ms,
                    ?http_status, ?response_bytes, ?category, "TTS chunk failed");
                Err(Event::Failed(category))
            }
        }
    }

    fn submit_audio(
        &mut self,
        signals: &Sender<Signal>,
        player_commands: &impl Fn(AudioFormat) -> Vec<PlayerCommand>,
    ) -> Result<(), Event> {
        if self.writing {
            return Ok(());
        }
        let Some(audio) = self.ready.remove(&self.next_audio) else {
            return Ok(());
        };
        let format = audio.format;
        if self.format.is_some_and(|previous| previous != format) {
            return Err(Event::Failed(Failure::TtsUnavailable));
        }
        if self.playback.is_none() {
            self.format = Some(format);
            let signals = signals.clone();
            self.playback = Some(
                Playback::start(player_commands(format), move |event| {
                    let _ = signals.send(Signal::Speech(Update::Playback(event)));
                })
                .map_err(|_| Event::Failed(Failure::TtsUnavailable))?,
            );
        }
        self.playback
            .as_ref()
            .unwrap()
            .write(audio)
            .map_err(|_| Event::Failed(Failure::TtsUnavailable))?;
        self.writing = true;
        self.next_audio += 1;
        Ok(())
    }
}
