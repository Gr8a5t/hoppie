# HOPPIE.md — Master Context

> Read this file fully before every task. If a task conflicts with this file, stop and ask.

## 1. Vision

Hoppie is a proactive, voice-first desktop AI companion that understands a user's digital environment, remembers context, and executes tasks across applications through natural conversation.

**Niche:** university students. Hoppie is the agent that runs the *logistics* of student life (deadlines, files, reminders, admin chores) so students can focus on learning.

**Positioning:** study tools like NotebookLM help you understand material. Hoppie handles everything around it. It is not a chat window. It is closer to Siri/Alexa, but it can see, remember, and act.

**Differentiators:** persistent memory, screen awareness, actions across apps, proactive nudges.

## 2. Platform

- **Linux first.** Ubuntu 26+ on Wayland is the primary Linux target. X11 is secondary. Windows later.
- The bubble uses XWayland when available on a Wayland desktop. Global hotkeys, overlays, and screen capture need Wayland-specific handling and fallbacks (CLI trigger, XDG portals).
- Minimum supported: Ubuntu 22.04+.

### Wayland trigger

GNOME fires the shortcut on key press only. In v1, press once to start recording and press again to stop early. Recording stops automatically after about 1 second of silence and has a 30-second cap. Hold-to-talk waits for the XDG GlobalShortcuts portal.

## 3. Stack

| Layer | Choice |
|---|---|
| Desktop shell | Tauri v2 (Rust core) |
| UI | React + TypeScript (thin: bubble + settings only) |
| Voice trigger | Press-to-start GNOME shortcut on Wayland |
| Speech-to-text | Groq cloud `whisper-large-v3-turbo` via `SttProvider` |
| Text-to-speech | Groq cloud Orpheus `canopylabs/orpheus-v1-english` via `TtsProvider` (**provisional**) |
| Brain | Cloud LLM with tool calling (plain function calling for v1) |
| Local data | SQLite (+ sqlite-vec later) |
| Logging | Rust `tracing` + `tracing-appender` |
| Backend | Laravel (later phase): auth, billing, LLM proxy that hides API keys |

## 4. Hard Rules

1. **Low compute.** The release daemon has an idle target of **37.79 MB PSS** and stays near 0% CPU with the bubble hidden. While the bubble is open, both Hoppie processes and the WebKit helpers together have a transient ceiling of **240 MB PSS**. The earlier 156–161 MB PSS samples were taken soon after opening. The matched run at about 55 seconds measured about 213–217 MB PSS. The summon target is **700 ms**, measured by the ready log’s `elapsed_ms`. The UI and `WebKitWebProcess` together have a ceiling of **3% in `idle`** and **10% in each of `listening`, `thinking`, and `speaking`**, as a percentage of one logical CPU averaged over ten seconds per state. Any continuous animation costs about 15% CPU in this window regardless of the CSS property, so motion must be short bursts. Voice-reactive effects must be stepped at 12 fps or less and measured. Measure release RAM at the end of every phase and fix budget overages before adding features. [Release baseline](docs/decisions/ram-baseline.md)
2. **Be idle by default.** No always-on mic. No polling loops. Use events (inotify, timers on slow intervals). The window stays hidden when not in use.
3. **No API keys in the app.** Dev keys live in a local `.env` that is gitignored. Production calls go through the Laravel proxy.
4. **Local data is SQLite only.** No other databases.
5. **Cloud does the heavy lifting.** Do not run LLMs or heavy models locally.
6. **Student data stays local where possible.** Cloud calls send the minimum needed.
7. **One milestone at a time.** Never build ahead of the current brief.
8. **No extra dependencies** without a short note in `docs/decisions/` explaining why.

## 5. Safety Rules

Every tool declares a **risk level**:

| Level | Examples | Behavior |
|---|---|---|
| `read` | search files, list deadlines, open a file | Runs automatically |
| `write` | create or move files, edit calendar | Asks the user to confirm |
| `destructive` | delete, send email, overwrite | Always asks, and is logged with undo info where possible |

- All tool calls pass through the `safety/` layer. **No tool may bypass it.**
- The LLM is never trusted to police itself. Our code sits between "model asked" and "it happened."
- Every executed tool call is written to the **action log** (SQLite) with: tool, timestamp, summary, whether the user confirmed.
- Academic integrity: Hoppie organizes, reminds, and teaches. It never writes a student's assignments.

## 6. Architecture Rules

1. **Triggers are plugs.** Hotkey, tray, CLI flag, and a future wake word all emit one `summon` event. They call `showBubble()` / `hideBubble()` and nothing else.
2. **Providers sit behind interfaces.** STT, LLM, and TTS each get a trait. Swapping vendors is a config change.
3. **Tools are self-contained modules.** Each tool defines: name, description, input schema, risk level, handler. A registry loads them. Adding a feature means adding one file.
4. **The agent is the loop; the LLM is the brain.** `providers/llm/` only talks to the model API. `agent/` runs the loop: send request and tools to the LLM, run the requested tool, feed the result back, repeat until done. Keep v1 of `agent/` tiny (about 100 lines).
5. **Safety is a gate, not a habit.** See section 5.
6. **The Rust core owns the pipeline. The UI is a thin view.** The bubble displays state (idle, listening, thinking, speaking, error) received as events.
7. **OS-specific code lives behind `platform/`.** Linux now, Windows later. Nothing outside `platform/` should know which OS it is on.
8. **Feature flags in `config.rs`.** Unfinished features (wake word, vision, MCP) stay switched off.
9. Never create a webview in the daemon process. The UI runs in a separate short-lived process that exits when dismissed.

## 7. Folder Structure

```
hoppie/
├── HOPPIE.md              ← this file
├── ROADMAP.md             ← milestones + status
├── docs/decisions/        ← one short note per big decision
├── src/                   ← React/TS UI (thin)
│   ├── windows/bubble/    ← bot icon + states
│   ├── windows/settings/
│   └── ipc/               ← typed calls/events to Rust
└── src-tauri/src/         ← Rust core
    ├── triggers/          ← hotkey.rs, tray.rs, cli.rs (later: wakeword.rs)
    ├── audio/             ← capture, playback
    │   ├── capture.rs     ← recorder guard and blocking PCM reader
    │   ├── detector.rs    ← frame energy and listening deadlines
    │   └── wav.rs         ← in-memory WAV encoding for STT
    ├── voice/             ← turn state machine, orchestration and fakes
    │   └── microphone.rs  ← real listening stage and cancellation
    ├── providers/
    │   ├── stt/           ← trait and Groq implementation
    │   ├── llm/
    │   └── tts/
    ├── agent/             ← the loop: think → tool → result → repeat
    ├── tools/             ← one file per tool + registry.rs
    ├── safety/            ← risk levels, confirmations, action log
    ├── memory/            ← SQLite, migrations, queries
    ├── logging/           ← tracing setup, rotation, redaction
    ├── proactive/         ← scheduler, nudge rules (later)
    ├── platform/          ← linux/ now, windows/ later
    │   └── linux/microphone.rs ← recorder commands and parent-death signaling
    ├── events.rs          ← internal event bus
    ├── ui_process.rs      ← bubble child launcher and supervisor
    ├── ui_channel.rs      ← state and mode messages over ui.sock
    ├── bubble_move.rs     ← move mode and position save timer
    ├── bubble_position.rs ← saved position storage and validation
    └── config.rs          ← hotkey, provider choice, feature flags
```

## 8. Logging Rules

Two separate logs:

1. **System/error log** (for debugging)
   - Plain rotating files in `~/.local/state/hoppie/logs/`. Rotate daily, keep about 7 days.
   - Levels: `error`, `warn`, `info`, `debug` (debug is off by default, toggle in settings).
   - Log at boundaries: trigger fired, STT start/end, LLM call start/end, tool run, errors.
   - Every voice command gets a short **request ID** so it can be traced through the whole pipeline.
2. **Action log** (for user trust): lives in SQLite under `safety/`. See section 5.

**Never log:** API keys or tokens, raw audio, screen contents or screenshots, full transcripts, file contents. Log metadata only (for example "STT took 420 ms").

Logging must stay off the hot path so idle RAM and CPU stay near zero.

### Voice and audio privacy

Keep audio in memory only. Never write audio to disk or log it. When Groq STT is enabled, the daemon sends the recording to Groq for transcription. Voice logs contain metadata such as durations, byte counts, request IDs, and failure categories. The bubble shows `listening` whenever the microphone is open. Only the daemon reads API keys. UI and recorder processes start with allowlisted environments. Vite uses a dedicated empty environment directory. [Groq STT](docs/decisions/groq-stt.md)

Debug builds can show the Groq transcript directly on the launching terminal (`/dev/tty`) when `HOPPIE_SHOW_TRANSCRIPT=1`. The preview and its flag are compiled out of release builds. Hoppie logs voice failures by category and shows a static error ring for two seconds.

## 9. Pipeline

```
Trigger → Capture → STT → Context build → LLM + Tools (agent loop) → Safety gate → Action → TTS → Speaker
                                ↑                      ↓
                        Screen context (later)    SQLite memory
```

- Local: trigger, mic capture, context build, tools, safety, memory.
- The LLM runs in the cloud. Groq provides cloud STT and is the provisional cloud TTS choice. [Voice provider decisions](docs/decisions/voice-providers.md)
- Stream every stage. Target first spoken word in under 1.5 seconds.
- Proactive pipeline (later) is separate and light: scheduler or inotify event → check SQLite → decide if worth interrupting → notification or short voice nudge.

## 10. Out of Scope (for now)

Wake word, vision/screenshots, AT-SPI screen reading, MCP, Windows support, Wayland polish, local STT and LLM, payments, multi-device sync. Do not build these until the roadmap reaches them.

## 11. How to Work (rules for the coding agent)

- Read this file before every task.
- Do not run `git commit`.
- Each brief has: **Do**, **Don't**, **Done when**, **Report back**. Follow it exactly.
- Do only what the brief says. Do not add features, libraries, or refactors on your own.
- Done means tested. Run it and report real results, not guesses.
- Limit each milestone to two live tests. Use unit tests for edge cases, report measured numbers, and keep progress updates and reports short.
- If you pick a library or change approach, add a short note in `docs/decisions/`.
- Never hardcode secrets. Never skip the safety gate. Never log private data.
- Security-sensitive code (key storage, file actions, safety gate) will be reviewed by the planner before the next milestone starts.
- If something in the brief is unclear or conflicts with this file, ask instead of guessing.



## 12. Current Status

Phase 2, Voice loop, is in progress. [Milestone status](ROADMAP.md)
