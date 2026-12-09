# LLM provider

Use one OpenAI-compatible Chat Completions client behind `LlmProvider`. It assembles role-tagged messages, parses SSE, and shares the Groq client's `reqwest` configuration and cancellation path. The client uses a five-second connect timeout and a 30-second total timeout and disables redirects. `config.rs` selects the API base URL, model, and credential name, which defaults to `LLM_API_KEY`. Remote URLs use HTTPS. Local mock servers can use HTTP on loopback.

The daemon reads the key from its environment or the ignored `.env` and normalizes a copied `Bearer` prefix. The child environment allowlist keeps credentials in the daemon. The voice worker retains six completed exchanges in memory. The current transcript and prior user messages sit in separate `user` messages, with a short system prompt asking for one or two spoken-style sentences. The model receives no tool definitions in this milestone.

The default NVIDIA request sends `chat_template_kwargs.enable_thinking=false`. Other hosts receive the standard chat fields. The SSE decoder consumes answer content, ignores separate reasoning fields, and strips common inline reasoning blocks before passing the reply to the simulated speaking stage. Logs capture status, the time to the first visible answer delta, total time, bytes, and token counts when supplied by the server.

NVIDIA's free endpoint is **development only** under the trial terms. The Build listing shows the free prototype endpoint and lists neither a partner endpoint nor a download for this model. Use a production-licensed provider before serving real users. [NVIDIA Build](https://build.nvidia.com/nvidia/nemotron-3.5-bolt-e4b)

## Development launch

Set `LLM_API_KEY` locally in `.env` and launch from the repository root.

```sh
HOPPIE_FAKE_VOICE=1 HOPPIE_REAL_MIC=1 HOPPIE_GROQ_STT=1 \
HOPPIE_REAL_LLM=1 npm run tauri dev
```

## Verification

All 57 Rust tests passed, including loopback SSE, mid-stream cancellation, HTTP 401 and 429, and a total timeout. The two release sessions ran on GNOME Wayland with XWayland bubbles. The first session stopped at local key parsing, which now accepts the copied `Bearer` prefix. The second captured 118,400 bytes with zero voiced frames from the built-in mic. The generated-speech turn detected 67 voiced frames and stopped with `NetworkOrTimeout` in Groq STT after 5,031 ms. Neither session reached NVIDIA, so zero of five first-token measurements are available.

The Linux daemon releases free allocator pages after startup and after opted-in voice turns. These startup samples were taken before opening the bubble, three seconds after the CLI listener was ready.

| Release sample | RSS | PSS | Threads | PSS over 37.79 MB target |
| --- | ---: | ---: | ---: | ---: |
| First session | 61.88 MB | 42.66 MB | 12 | 4.87 MB |
| Second session with heap trimming | 60.02 MB | 40.89 MB | 12 | 3.10 MB |

PSS comes from `/proc/<pid>/smaps_rollup` in decimal MB. Thread counts come from `ls /proc/<pid>/task | wc -l`. End-to-end timing and the idle budget remain open.
