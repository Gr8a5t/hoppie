# Microphone capture

## Recorder

Start the daemon with `HOPPIE_FAKE_VOICE=1` and `HOPPIE_REAL_MIC=1` to use the microphone in the fake voice pipeline. The daemon starts the recorder after the bubble reports that it is visible in `listening`. STT, LLM, and TTS still run the fake steps.

Try `parec`, `pw-record`, then `arecord`. A missing executable advances to the next choice. A recorder that starts and then fails ends the turn and closes the bubble. The log records the failure reason.

On this Ubuntu Wayland machine, `parec` was absent. PipeWire 1.6.2 produced 29,982 bytes of raw PCM in a one-second probe with the selected command. `s16` is little-endian on this machine. The ALSA fallback also produced raw PCM in a separate one-second probe.

```sh
pw-record --raw --rate=16000 --channels=1 --format=s16 --latency=20ms \
  '--properties={application.name=Hoppie media.name=Hoppie}' -
arecord -q -t raw -f S16_LE -r 16000 -c 1 -
```

## Listening thresholds

The reader processes 20 ms frames of 16 kHz mono signed 16-bit PCM. Each frame contains 320 samples or 640 bytes. The median energy of the first 300 ms establishes the noise floor. A live probe showed that louder startup frames raised the average enough to hide speech. A later frame counts as speech when its RMS exceeds both 256 and three times the calibrated RMS floor. After speech starts, 1000 ms of quiet ends listening and advances to thinking. A second summon also advances to thinking.

Without speech, the turn closes after 4 seconds with a `NoSpeech` outcome. The hard recording cap is 30 seconds. Both deadlines also apply by elapsed time so a blocked recorder cannot extend the capture. The thresholds live in `config.rs`.

## Lifecycle and privacy

The blocking reader runs for one capture. The voice worker waits for input or recorder notices and blocks on its turn channel when idle. Each listening exit kills and reaps the recorder before the next voice state, so a blocked read wakes when its pipe closes. Esc and UI exit cancel the turn. Quit cancels the turn and joins the voice worker before the daemon exits. Linux delivers `SIGKILL` to the recorder when its parent dies. The child checks its parent immediately after arming that signal to cover a daemon death during spawn.

PCM goes from the recorder's stdout directly into a bounded buffer in the daemon. The turn owns at most 960,000 bytes of PCM and drops the buffer when it ends. The recorder uses stdout instead of an output file. Logs contain durations, byte counts, speech detection, and recorder status. Recorder stderr is discarded.

## Verification on this laptop

The user's quiet probe showed clipping near the 16-bit limit in about half the samples at PipeWire source volume `1.0`. At `0.30` the quiet probe showed zero clipping. Two spoken turns with the built-in microphone later stopped 1,024 and 1,026 ms after the last detected speech frame and entered `thinking`.

Five release trials fed generated PCM through an injected recorder command. The measured interval runs from the end of the generated signal to the `thinking` transition.

| Trial | Delay to `thinking` |
| --- | ---: |
| 1 | 1,000.6 ms |
| 2 | 1,002.6 ms |
| 3 | 1,001.5 ms |
| 4 | 1,001.8 ms |
| 5 | 1,001.1 ms |

Quiet input closed the bubble with `NoSpeech` after 4,000 ms. Sustained input reached the cap at 30,002 ms with 958,080 buffered bytes. All 35 Rust library tests passed.

The built-in recorder stopped on early summon, UI exit, Esc, and tray Quit. In the final tray run the recorder stopped 2.2 ms after the Quit log. GNOME's mixer listed the capture stream during listening and removed it afterward. The process check returned exit status 1 with empty output after early summon, UI exit, daemon `kill -9`, and the final tray Quit.

```text
Quit requested request_id=15e34ee0
Microphone recorder stopped request_id=15e34edf recorder="pw-record" outcome=Err(UiClosed) duration_ms=2770 pcm_bytes=81920 speech_detected=true speech_tail_ms=Some(487)
Voice state transition request_id=15e34edf from="listening" state="idle" event=UiClosed duration_ms=3537 closed=true
```

### Release RAM and CPU

`./scripts/measure-ram.sh` with the built-in microphone selected produced these snapshots.

```text
Daemon idle
PID      Name                         RSS (MB)     PSS (MB)
130390   hoppie                          59.30        34.92
         Total                           59.30        34.92

Listening
PID      Name                         RSS (MB)     PSS (MB)
130390   hoppie                          59.55        22.79
130425   hoppie                         144.40        65.76
130440   WebKitNetworkProcess            53.02        17.17
130457   WebKitWebProcess               183.49       113.04
         Total                          440.46       218.77

After close
PID      Name                         RSS (MB)     PSS (MB)
130390   hoppie                          59.61        35.18
         Total                           59.61        35.18
```

The recorder added 9.56 MB RSS and 3.95 MB PSS, bringing the listening total to 222.72 MB PSS. Over the 1.25-second built-in microphone sample, the daemon used 0.00% CPU, the recorder 1.60%, and the UI plus `WebKitWebProcess` 2.40%. The UI and web process averaged 1.20% combined over ten seconds of listening with generated PCM. The idle daemon averaged 0.00% over ten seconds after close.

The release test's `find /tmp ~/.local/state/hoppie -type f -newer <marker>` check listed only logs in readable locations. Twelve private temporary paths were inaccessible.
