# Groq speech-to-text

Milestone 2.3 sends a recording to Groq's `whisper-large-v3-turbo` model at `https://api.groq.com/openai/v1/audio/transcriptions`. The daemon wraps the existing 16 kHz mono PCM in an in-memory WAV and uploads it as a multipart `file` field. It asks for a JSON response and passes the `text` field to the fake LLM. The fake TTS stage simulates the reply duration. [Provider choice](voice-providers.md#speech-to-text)

Use `reqwest` on Linux for multipart uploads and TLS with the system trust store. The voice worker blocks on its existing turn channel while Tauri's Tokio runtime performs the HTTP request. Esc, summon, move, or Quit abort the request task. A connection timeout of five seconds and a total request timeout of fifteen seconds bound the wait. Each turn owns its client and the upload buffer.

## Development launch

Set `GROQ_API_KEY` in the ignored project `.env` and run from the project root.

```sh
HOPPIE_FAKE_VOICE=1 HOPPIE_REAL_MIC=1 HOPPIE_GROQ_STT=1 npm run tauri dev
```

Summon Hoppie, wait for the listening ring, speak, and pause. The `STT completed` log line includes `provider="groq"`, the input and transcript byte counts, and the elapsed time.

To check the words Groq heard, run the development command from a terminal with `HOPPIE_SHOW_TRANSCRIPT=1` alongside the other flags. The debug daemon displays the transcript directly in that terminal. Hoppie's logs contain request metadata.

## Privacy and failure handling

Only the daemon loads `GROQ_API_KEY`, from its environment or the ignored project `.env`. It removes the key from the UI and recorder environments. HTTPS requests go to the fixed Groq endpoint with redirects disabled. The daemon closes the turn before opening the mic if credentials are missing or invalid. A turn that times out during listening with no speech closes before upload. Audio and transcript buffers stay in memory on the laptop. Logs carry request IDs, byte counts, elapsed times, and failure categories or HTTP status codes. Missing speech, cancellation, and failed requests close the bubble through the existing state machine.

## Verification

On GNOME Wayland with the XWayland bubble, a debug run piped a generated English sentence through the recorder. Groq returned a 44-byte transcript in 3,737 ms from 116,480 PCM bytes. The bubble went through `listening`, `thinking`, `speaking`, and `idle`, then exited with code 0. The daemon removed `ui.sock`. After the bubble closed, `scripts/measure-ram.sh` showed only the debug daemon at 82.99 MB RSS and 50.90 MB PSS.

With the Groq flag disabled, the fake STT provider completed a turn. With an empty key, the bubble closed before recording. All 41 Rust tests passed with `cargo test --offline --locked --manifest-path src-tauri/Cargo.toml --lib`, including a test that cancels a pending transcription task.
