# TTS playback

`HOPPIE_REAL_TTS=1` enables Groq Orpheus `canopylabs/orpheus-v1-english` with the `hannah` voice. The daemon uses the existing Groq key and HTTP client configuration with HTTPS, redirects disabled, a five-second connect timeout, and a 15-second deadline per WAV request. It maintains one client for the reply and reuses connections within that reply.

The sentence splitter consumes visible LLM deltas as they arrive. It strips Markdown, code spans and blocks, URLs, and emoji. It releases a completed sentence immediately and can start a long first sentence at a word or comma boundary once 60 characters are ready. Each chunk has at most 200 Unicode characters. Longer sentences split at commas, then spaces, then a character boundary for an oversized word. The reply has a 600-character speech cap, recorded as metadata when reached.

At most two chunks are in flight or waiting to be handed to the player. Completed chunks are fed to the player in sentence order through one stdin stream for the whole reply. Overlapping synthesis with playback avoids inserting a pause between ready chunks. If the next request outlasts the available audio, playback can underrun. A rate limit, terms rejection, or other synthesis failure cancels outstanding work and stops the player. A player that exits early is reaped before the next backend starts, and the current chunk can be replayed on the fallback.

The WAV header supplies the sample rate, channel count, and PCM format. A player uses that format for the whole reply. Audio stays in memory. Capture is finished and the recorder is reaped before speaking begins. The PipeWire path marks `speaking` after the player reports `streaming` and receives PCM. EOF lets the player drain before `idle`. Summon, Esc, UI exit, and Quit close the cancellation pipe and reap the player. The player inherits the recorder’s Linux parent-death signal.

## Verified player

On this laptop, PipeWire reported `streaming` and `stream drained`, then exited with code 0 after playing 19,200 generated PCM bytes in 465 ms. The verified format was 24 kHz, mono, signed 16-bit PCM. The daemon takes these values from the Groq WAV header.

```sh
pw-play --verbose --raw --rate=24000 --channels=1 --format=s16 --latency=50ms -
```

The fallback order is `pw-play`, `paplay`, then `aplay`. The PulseAudio equivalent uses `--raw --rate=24000 --channels=1 --format=s16le --latency-msec=50`. ALSA uses `-q -t raw -f S16_LE -c 1 -r 24000 --buffer-time=50000 --start-delay=1`. Fallback start times are estimates based on the first PCM write.

## Verification

The local suite passed 75 tests. The separate PipeWire test ran five loopback replies with two generated 24 kHz WAV chunks each. Time from the start of local synthesis to PipeWire streaming was **99, 44, 45, 44, and 44 ms**. This timing excludes microphone capture, transcription, the LLM, and cloud synthesis. The mock tests also check chunk ordering, playback drain, cancellation during playback, HTTP 401 and 429, unaccepted terms, and a stalled download.

The first two release trials on GNOME Wayland with XWayland used fake STT and LLM to isolate Orpheus with the microphone closed. The owner confirmed acceptance of the Orpheus terms in the Groq console.

| Trial | First chunk | Startup PSS / RSS | PSS / RSS after close | Threads before / after |
| --- | --- | ---: | ---: | ---: |
| 1 | `TtsUnavailable` at 1,445 ms | 37.92 / 59.88 MB | 41.99 / 66.88 MB | 12 / 18 |
| 2 | `NetworkOrTimeout` at 5,001 ms, no HTTP response | 38.22 / 60.08 MB | 41.44 / 66.16 MB | 12 / 18 |

Both displayed `error` for 2,000 ms, then the UI exited with code 0. `pgrep -a -x 'pw-play|paplay|aplay'` returned no matches after closing. The measured release idle PSS exceeded the 37.79 MB target, including after closing.

The follow-up connectivity check verified TLS to `api.groq.com` in 565 ms. Groq returned the expected HTTP 401 to an unauthenticated models request in 819 ms. The current Groq documentation lists Orpheus, `hannah`, and WAV. Hoppie's request uses the same `Accept: audio/wav` header as Groq's SDK. [Speech endpoint](https://console.groq.com/docs/text-to-speech) · [Groq Python SDK](https://github.com/groq/groq-python/blob/main/src/groq/resources/audio/speech.py)

The owner confirmed hearing the canned reply from the release build. For requests `bb3d6a32` and `bb3d6a33`, Groq supplied three chunks and `pw-play` drained them as 24 kHz mono signed 16-bit PCM. Time from entering `thinking` to first audio was **3,647 ms** and **3,636 ms**. In the first run, chunks 1 through 3 took 2,096 ms, 1,456 ms, and 893 ms to synthesize. The bubble returned to `idle` after playback and closed three seconds later in both runs.

The owner accepted these results to close 2.5. The full microphone-to-speaker turn and Esc and summon cancellation during live playback remain unverified.

## Check Groq speech on its own

Quit any running Hoppie daemon, then start the release binary from the repository root with the existing `GROQ_API_KEY` in `.env`. Use **Show Hoppie** once to send a canned reply to Groq while keeping the microphone closed.

```sh
env -u HOPPIE_REAL_MIC -u HOPPIE_GROQ_STT -u HOPPIE_REAL_LLM \
  -u HOPPIE_DEMO_STATES HOPPIE_FAKE_VOICE=1 HOPPIE_REAL_TTS=1 \
  ./src-tauri/target/release/hoppie
```

`TTS chunk synthesized` followed by `TTS player streaming` confirms that Groq returned usable audio and the player started. On failure, `TTS chunk failed` records the HTTP status and the byte count, when available. A missing status means the request stopped before any HTTP response. HTTP 200 with a byte count followed by `TtsUnavailable` points to WAV decoding.

## Development launch

```sh
HOPPIE_FAKE_VOICE=1 HOPPIE_REAL_MIC=1 HOPPIE_GROQ_STT=1 \
HOPPIE_REAL_LLM=1 HOPPIE_REAL_TTS=1 npm run tauri dev
```
