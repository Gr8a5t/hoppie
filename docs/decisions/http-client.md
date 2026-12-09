# HTTP client

Hoppie uses `reqwest` 0.13 for Groq STT. It supplies HTTPS certificate verification, multipart upload, response streaming, and request deadlines. Tauri already supplies Tokio. The voice worker blocks on its turn channel, and cancellation aborts the pending HTTP task on that runtime. The client is created per upload.

Set `default-features = false` and enable `multipart` and `native-tls-no-alpn` on Linux. Multipart attaches the in-memory WAV. Native TLS uses the system trust store. HTTP/1.1 suffices for a single upload, so ALPN and HTTP/2 are disabled. The daemon uses its existing `serde_json` for decoding the bounded response.

A small blocking client such as `ureq` could reduce the HTTP dependency footprint. Blocking I/O would require a separate design for promptly interrupting an upload or stalled response. Keep `reqwest` for its existing cancellation path and reassess a blocking client if the release daemon exceeds its memory target.

## Release idle measurement

Measured on GNOME Wayland on 2026-12-09 using the binary from `npm run tauri build -- --no-bundle`. The test used an isolated runtime directory with the voice, real mic, and Groq flags enabled, three seconds after the CLI listener was ready. The daemon was idle with no bubble, capture, or upload.

| RSS | PSS | Threads | PSS target | Difference |
| ---: | ---: | ---: | ---: | ---: |
| 62.20 MB | 44.87 MB | 12 | 37.79 MB | 7.08 MB over |

Memory comes from `/proc/<pid>/smaps_rollup` in decimal MB. The thread count comes from `ls /proc/<pid>/task | wc -l`. These figures cover the whole daemon, including Tauri and the voice worker.
