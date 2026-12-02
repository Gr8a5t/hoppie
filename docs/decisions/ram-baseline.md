# RAM baseline

The first measurement used a development build with the starter window visible.

| Process | RSS (MB) |
| --- | ---: |
| `hoppie` | 152 |
| `WebKitWebProcess` | 213 |
| `WebKitNetworkProcess` | 55 |
| **Total** | **≈420** |

**Total PSS was about 258 MB.** RSS counts shared pages in each process. PSS divides their cost among the processes sharing them and is the metric for the idle budget.

To repeat the measurement on Linux, run `./scripts/measure-ram.sh` while Hoppie is in the state being measured. The script reports decimal MB and includes every matching WebKit process visible to the shell, including helpers from other applications. An unavailable reading appears as `n/a` in both the row and its corresponding total.

## Release measurements

Measured on Ubuntu 26.04.1 LTS with GNOME Wayland and an XWayland bubble on an Intel Core i5-4300U laptop. The stripped executable at `src-tauri/target/release/hoppie` was **6,585,640 bytes (6.28 MiB)**.

The first `npm run tauri build` compiled the optimized binary in **8m 17s**. The command ran for **503.41 s** before AppImage packaging failed with `Read-only file system (os error 30)`. The same command finished the .deb, RPM, and AppImage bundles in **273.96 s** on a retry outside the sandbox with cached dependencies.

The release run used temporary runtime, state, and cache directories. The RAM readings scope `./scripts/measure-ram.sh` to the measured daemon and its descendants. Each close sample followed the exit of the UI and both WebKit helpers.

| Release sample | Daemon RSS (MB) | Daemon PSS (MB) | Total RSS (MB) | Total PSS (MB) |
| --- | ---: | ---: | ---: | ---: |
| Daemon idle | 59.95 | 27.79 | 59.95 | 27.79 |
| Bubble open, idle | 60.15 | 21.15 | 412.39 | 156.42 |
| Bubble open, speaking | 60.15 | 21.15 | 417.60 | 161.14 |
| After first close | 60.15 | 27.98 | 60.15 | 27.98 |
| After five open/close cycles | 60.18 | 28.01 | 60.18 | 28.01 |

The ten `elapsed_ms` values from the UI window ready log were **583, 520, 499, 512, 514, 486, 510, 504, 517, 505 ms**. The first summon after daemon startup took **583 ms**, the median was **511 ms**, and the worst was **583 ms**.

With `HOPPIE_DEMO_STATES=1`, the CPU test summed user and system time from `/proc/<pid>/stat` for the UI and `WebKitWebProcess`. Each average covers six intervals within the named state across successive demo cycles. Percentages are relative to one logical CPU.

| State | Sampled seconds | UI (%) | WebKitWebProcess (%) | Combined (%) |
| --- | ---: | ---: | ---: | ---: |
| Idle | 10.005 | 10.39 | 5.90 | 16.29 |
| Speaking | 10.005 | 10.89 | 6.90 | 17.79 |

## Release budget

| Metric | Target or ceiling | Basis |
| --- | --- | --- |
| Idle daemon | **37.79 MB PSS** | 27.79 MB measured plus 10 MB |
| Bubble open | **190 MB total PSS** | 161.14 MB plus 20 MB, rounded up to a multiple of 10 MB |
| Summon latency | **700 ms** | 583 ms worst observed plus 100 ms, rounded up to a multiple of 100 ms |
| Animation CPU | **25% of one logical CPU** | 17.79% highest state average plus 5 percentage points, rounded up to a multiple of 5 percentage points |

The open-bubble budget covers the daemon, UI process, and WebKit helpers. Compare summon latency using the ready log’s `elapsed_ms` and animation CPU using ten seconds sampled per state.
