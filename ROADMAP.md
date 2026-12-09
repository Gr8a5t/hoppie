# ROADMAP.md — Hoppie

> Read `HOPPIE.md` first. This file tracks milestones and status.
> Rule: finish and test each milestone before starting the next. Order matters: voice before tools, tools before memory, memory before proactive.

**Status key:** `[ ]` not started · `[~]` in progress · `[x]` done and tested

**Phase 2 is in progress.**

---

## Phase 0: Foundation 🏗️
Goal: repo is ready for the coding agent.

- [ ] **0.1 Scaffold.** Tauri v2 + React + TypeScript via `create-tauri-app` (project name `hoppie`). Add a `README.md` with Ubuntu setup steps.
  - Done when: `npm run tauri dev` opens a window, and `npm run tauri build` succeeds.
- [x] **0.2 Folder skeleton.** Create the folder structure from `HOPPIE.md` section 7, with empty module stubs and `docs/decisions/`.
  - Done when: the app still builds, and every folder in the structure exists.
- [x] **0.3 Config.** Add `config.rs` with the hotkey constant and feature flags (wake word, vision, MCP all `false`).
  - Done when: hotkey can be changed in one place.
- [x] **0.4 Logging.** Set up `tracing` + `tracing-appender` writing to `~/.local/state/hoppie/logs/`, daily rotation, keep 7 days, debug off by default. Add request IDs.
  - Done when: starting the app writes a log line to the file, and no secrets or private data appear in it.
- [x] **0.5 Baseline RAM.** Measure idle RAM of the starter app and record it in `docs/decisions/ram-baseline.md`.

## Phase 1: Summon 🎹
Goal: Hoppie appears on demand, over any app.

- [x] **1.1 Tray icon.** Menu items: "Show Hoppie" and "Quit".
- [x] **1.1b Two-process UI.** The tray daemon spawns one short-lived `hoppie --ui` child. Verified daemon memory across five open/close cycles and child cleanup on Quit and on daemon loss. [Measurements](docs/decisions/two-process-ui.md)
- [x] **1.2 Bubble window.** Show Hoppie reveals a fixed 160×160 logical-pixel window after the centered 112 px mascot decodes. The bubble floats 24 logical px from the primary work area's bottom-right edges, with a transparent background, no frame, shadow, or taskbar entry. Esc closes the UI process.
- [x] **1.2c Bubble corner.** Default to the top-right corner of the primary monitor’s work area, with 24 logical px of clearance below the top bar and from the right edge. All four corners are tested at 1× and 2×.
- [x] **1.2d Remove the unused Tauri opener plugin.** Verified a warning-free build and passing Rust tests. Show Hoppie opens the bubble and Esc closes it.
- [x] **1.3 Global hotkey.** The daemon registers Ctrl+Alt+H with `tauri-plugin-global-shortcut`. The hotkey and Show Hoppie share `summon()` to toggle the UI child. Esc closes the bubble. The tray works when the shortcut is unavailable. [Decision](docs/decisions/global-hotkey.md)
  - Done when: the shortcut toggles the bubble with a browser focused on Xorg, and held keys and presses within 300 ms do not toggle it again.
- [x] **1.3w Wayland tray and bubble.** On Wayland, the tray daemon tries XWayland for the bubble when `DISPLAY` is set and retries failed startup once with the native backend. Monitor selection falls back from primary to current to the first available display. The bubble opens even if positioning fails. The daemon logs a shortcut hint on Wayland and uses the existing global hotkey on X11.
  - Verified on Ubuntu 26.04 Wayland. Show Hoppie opened the bubble 24 px from the top and right of the work area with transparent corners. Esc exited the UI with code 0, and the RAM script showed only the daemon after closing.
- [x] **1.4 Bubble states.** The daemon sends idle, listening, thinking, and speaking over a private Unix socket. The UI displays Rust events with CSS animations. `HOPPIE_DEMO_STATES=1` cycles the states while the bubble is connected. [Decision](docs/decisions/ui-channel.md)
  - Verified all four animations inside the 160×160 XWayland bubble on Ubuntu Wayland. The UI socket had mode 0600 and was removed after dismissal and tray Quit.
- [x] **1.4b Bubble animation CPU.** Idle stays still between timed hops. Active states animate once on entry and keep their colored rings under reduced motion. [Effect measurements](docs/decisions/animation-cost.md)
  - The XWayland release measured 1.70% combined CPU in steady idle with a hop and at most 7.80% in the active states. XDamage reported zero repaints between hops. [Release CPU](docs/decisions/ram-baseline.md#release-animation-cpu)
- [x] **1.5 CLI trigger.** `hoppie --summon` toggles the bubble through a private Unix socket in the single-instance daemon. The GNOME shortcut installer binds Ctrl+Alt+H and can remove its entry. [Decision](docs/decisions/cli-trigger.md)
  - Verified on Ubuntu 26.04 Wayland with another app focused. Ten rapid presses produced at most one UI process. Removing the shortcut unbound Ctrl+Alt+H.
- [x] **1.5b Bubble pointer pass-through.** Tauri asks the bubble window to ignore clicks and scrolls while it stays visible and on top. The summon shortcut toggles the bubble, and Esc closes it when focused. [Decision](docs/decisions/bubble-pointer-input.md)
  - Verified toolbar clicks and scrolling in native Wayland Firefox beneath the XWayland bubble. The summon shortcut and focused Esc both closed the UI with exit code 0.
- [x] **1.6 Release performance baseline.** Measured idle and open RAM, ten summon latencies, and animation CPU on Ubuntu Wayland. Set the release performance budgets. [Release baseline](docs/decisions/ram-baseline.md)
- [x] **1.7 Movable bubble.** Enter temporary move mode from the tray or `hoppie --move`. Save the bubble position in logical pixels and offer a tray reset to the configured corner. [Decision](docs/decisions/movable-bubble.md)
  - Verified dragging and position restore on XWayland, click-through to native Wayland Firefox, and corner fallback on reset, corrupt files, and off-screen positions.
- [ ] **1.7b Always-draggable bubble.** Reserve a mascot-shaped input region for dragging and leave the transparent margin click-through.

## Phase 2: Voice loop 🎙️
Goal: you talk, Hoppie answers.

- [x] **2.0 Voice decisions.** [Provider decision](docs/decisions/voice-providers.md)
- [x] **2.0b Piper benchmark.** Measured three voices on this laptop. The tested setup exceeded the latency and memory budgets and was rejected for v1 TTS. [Benchmark](docs/decisions/tts-benchmark.md)
- [x] **2.0c TTS decision.** Groq Orpheus is provisional pending the owner's manual test and console checks. [Provider decision](docs/decisions/voice-providers.md#text-to-speech)
- [x] **2.1 Fake pipeline and bubble states.** `HOPPIE_FAKE_VOICE=1` enables cancellable simulated turns over `ui.sock`. Verified on GNOME Wayland with the XWayland bubble. [Decision](docs/decisions/voice-pipeline.md)
- [x] **2.1b Draft flow and result card plan.** Record how users draft, review, tweak, and confirm. [Decision](docs/decisions/draft-flow.md)
- [x] **2.1c Memory and agent design.** Record the memory tiers, tool result delivery, confirmations, and the authorization check. [Memory design](docs/decisions/memory-design.md) · [Agent plumbing](docs/decisions/agent-plumbing.md)
- [x] **2.2 Mic capture.** Opt-in recording with silence detection and recorder cleanup. Verified on GNOME Wayland, including Esc and tray Quit during capture. [Decision and measurements](docs/decisions/mic-capture.md)
- [x] **2.3 Groq STT.** Opt-in, cancellable transcription with `whisper-large-v3-turbo`. Verified a full turn on GNOME Wayland with the XWayland bubble and generated speech. [Decision and verification](docs/decisions/groq-stt.md)
- [x] **2.3b Voice safety and error feedback.** Allowlist child environments, scan the frontend bundle, reject short or saturated input, recover and clean up recorders, and show a static error ring for two seconds. [HTTP client decision](docs/decisions/http-client.md)
  - Passed 51 Rust tests and the bundle scan. A release XWayland run with saturated PCM emitted `error` for 2,000 ms and exited with code 0. Release idle PSS was 44.87 MB, 7.08 MB above the target.
- [~] **2.4 LLM provider.** Opt-in OpenAI-compatible streaming with six recent turns in memory and cancellable requests. [Decision](docs/decisions/llm-provider.md)
  - Passed 57 Rust tests. Live sessions stopped before the LLM request, and release startup measured 40.89 MB PSS against the 37.79 MB target.
- [x] **2.5 Groq TTS provider, sentence splitting and playback.** Opt-in streamed sentences, bounded synthesis, and cancellable audio playback. [Decision](docs/decisions/tts-playback.md)
  - The owner verified live Groq playback with a canned reply. Two runs played all three chunks through PipeWire. The full microphone-to-speaker turn and live cancellation remain unverified.
- [ ] **2.6 Streaming and latency tuning.**
- [ ] **2.7 Offline handling.**
- [ ] **2.8 RAM, CPU, and data check.** Measure audio download data usage.
- [ ] **2.9 Result card.** Add a larger, clickable window with the mascot beside it. Display plain text or safe Markdown with raw HTML disabled. Keep card text in memory only and out of logs.
  - Include follow-up, pin, copy, dismiss, and more in the toolbar. The `< >` maximize and minimize control switches among **compact** (first lines), **expanded** (full text, scrollable and selectable), and **minimized** (a small badge on the mascot with click-through restored).
  - Flip the card to the other side of the mascot near screen edges and keep it inside the work area. Start with a spike on resizing the window under XWayland, with a second window as the fallback.
- [ ] **2.10 Conversation mode.** After Hoppie finishes speaking, open a follow-up listening window of about 8 seconds with the bubble visibly in `listening`. Users can keep talking without pressing the shortcut for each turn.

## Phase 3: Agent and tools ⚙️
Goal: Hoppie can do things, safely.

- [ ] **3.1 Tool registry.** Each tool defines name, description, input schema, risk level, handler.
- [ ] **3.2 Agent loop.** Tiny version (about 100 lines): LLM asks for tool, we run it, feed result back, repeat until done. Test with a fake LLM.
- [ ] **3.3 Safety gate.** Reads the risk level. `read` runs automatically, `write` and `destructive` ask for confirmation. No bypass.
- [ ] **3.4 Action log** in SQLite (tool, timestamp, summary, confirmed or not, undo info where possible).
- [ ] **3.5 First tools:** `search_files`, `open_file`.
  - Done when: "Open my OS slides" works, and risky actions ask first.
- [ ] **3.6 Security review** of safety gate and file tools (planner reviews).
- [ ] **3.x Tools.** Add `save_note`, `read_selection`, and `draft_email`. Limit `draft_email` to preparing drafts and route every send action through the safety gate. [Draft flow](docs/decisions/draft-flow.md)

## Phase 4: Student brain 🎓
Goal: Hoppie remembers your academic world.

- [ ] **4.1 SQLite + migrations.**
- [ ] **4.2 Courses and deadlines tables.** Tools: `add_deadline`, `get_deadlines`.
- [ ] **4.3 File index.** Index only folders the student picks. Use inotify events, low priority, no full rescans.
- [ ] **4.4 Memory of what you studied** (short summaries).
  - Done when: "What's due this week?" is answered from memory.
- [ ] **4.5 Calendar import** (Google Calendar, read only).

## Phase 5: Proactive 🔔
Goal: Hoppie speaks up first, within limits.

- [ ] **5.1 Scheduler** on a slow timer (about every 15 min) or on events.
- [ ] **5.2 Nudge rules** (deadline tomorrow and file untouched, lecture soon).
- [ ] **5.3 Quiet hours + "not now" button.**
- [ ] **5.4 Chattiness dial** in settings.
- [ ] **5.5 CPU/RAM check** while idle.

## Phase 6: Backend ☁️
Goal: safe to share with other people.

- [ ] **6.1 Laravel API** (`laravel new hoppie-api`, no starter kit) that proxies LLM/STT/TTS so no keys live in the app.
- [ ] **6.2 Accounts and auth.**
- [ ] **6.3 Usage limits per user and plan.**
- [ ] **6.4 Billing.**
- [ ] **6.5 Remove all dev keys from the app.** Verify with a search of the built binary and repo.

## Phase 7: Senses 👀
Goal: Hoppie understands what is on screen.

- [ ] **7.1 Screen text via AT-SPI.**
- [ ] **7.2 Portal screenshots + vision fallback** (only on request, downscaled).
- [ ] **7.3 Wake word "Hey Hoppie"** as an optional setting. Calls the same `summon` event as the hotkey.
- [ ] **7.4 Data-saver mode** (shorter audio, cached answers, fewer proactive checks).

## Phase 8: Ship 🚀
Goal: real students using it.

- [ ] **8.1 Wayland support and fallbacks.**
- [ ] **8.2 Packaging:** `.deb` (main) + AppImage (fallback). Test on a clean VM.
- [ ] **8.3 Beta with 10 Lincoln students.** Ask: "What is the most annoying thing about managing your school week on your laptop?"
- [ ] **8.4 Fix what hurts.**
- [ ] **8.5 Windows port** (WebView2, UI Automation) behind `platform/`.

---

## Standing rules (every phase)

- One milestone per brief. Each brief has **Do / Don't / Done when / Report back**.
- Done means tested. Run it and report real results.
- Measure release idle RAM at the end of every phase. Fix any overage before adding features. [Release performance budgets](docs/decisions/ram-baseline.md)
- Log decisions in `docs/decisions/`.
- Security-sensitive work (key storage, file actions, safety gate) goes to the planner for review.
- Unfinished features stay behind feature flags in `config.rs`.
- Update the status boxes in this file when a milestone is finished.

## Change log

- Initial roadmap created.
