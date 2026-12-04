# Fake voice pipeline

Set `HOPPIE_FAKE_VOICE=1` when starting the daemon to exercise a full turn. The existing summon shortcut, tray item, and `hoppie --summon` all use the same path and the same 300 ms press guard. The fake pipeline sends the four existing states over `ui.sock`, with the voice turn taking precedence over the visual demo timer on that connection.

```mermaid
stateDiagram-v2
    [*] --> Listening: Summon opens the bubble
    Listening --> Thinking: 2500 ms cap or summon
    Thinking --> Speaking: STT and LLM finish
    Speaking --> Idle: TTS wait finishes
    Idle --> [*]: 3000 ms or summon
    Thinking --> [*]: Summon cancels
    Speaking --> [*]: Summon cancels
```

The daemon starts listening when it launches the child. The UI receives the current state on connection. Thinking uses a 600 ms transcription wait followed by a 900 ms reply wait. Speaking waits 250 ms per word of the canned reply. Auto-close ends the state connection after the idle hold, and the existing UI reader closes the window on EOF.

Esc in the normal bubble closes the child. When the child exits, the turn's event channel disconnects and the worker resets to idle. An XWayland startup retry before the bubble has been shown is part of the same launch. **Move Hoppie** ends any active fake turn and gives the open bubble to the existing move controls. A bubble opened for movement uses those controls from the start.

One worker blocks for incoming turns and handles them serially. While a turn is active, the same interruptible wait handles the listening cap, each synchronous provider, and the idle hold. The child supervisor keeps at most one bubble and applies voice updates only to the matching launch. Each transition logs the turn's request ID and time spent in the previous state. Provider logs give text byte counts.

Milestone 2.3 will choose an HTTP client and decide whether real provider requests need async. Record that choice and its cancellation behavior in a separate decision note.
