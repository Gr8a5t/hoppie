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

The 156–161 MB PSS readings were taken early after the bubble opened, during the initial idle state and the first speaking state. At about 55 seconds, the matched 1.4b run measured about 213–217 MB PSS with the bubble open.

The ten `elapsed_ms` values from the UI window ready log were **583, 520, 499, 512, 514, 486, 510, 504, 517, 505 ms**. The first summon after daemon startup took **583 ms**, the median was **511 ms**, and the worst was **583 ms**.

## Release animation CPU

Milestone 1.4b measured the previous and optimized release builds under XWayland with GNOME animations enabled and WebKit defaults. With `HOPPIE_DEMO_STATES=1`, each average covers five two-second state intervals after startup, including entry into the state. The test summed user and system CPU time from `/proc/<pid>/stat`. Percentages are relative to one logical CPU. [Effect measurements](animation-cost.md)

| State | Before UI (%) | Before WebKitWebProcess (%) | Before combined (%) | After UI (%) | After WebKitWebProcess (%) | After combined (%) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle | 10.30 | 5.90 | 16.20 | 0.20 | 0.50 | 0.70 |
| Listening | 9.70 | 6.70 | 16.40 | 2.90 | 3.60 | 6.50 |
| Thinking | 9.80 | 6.00 | 15.80 | 4.20 | 3.60 | 7.80 |
| Speaking | 9.90 | 6.50 | 16.40 | 2.90 | 2.50 | 5.40 |

The separate steady-idle release test measured **1.70% combined** in each of two ten-second samples. With one full hop in the sample, the UI used 1.00% and WebKit used 0.70%. With the sample straddling consecutive hops, the UI used 0.90% and WebKit used 0.80%.

In the matched 1.4b RAM check, total PSS in idle at about 49 seconds was 212.46 MB before and 216.80 MB after. In speaking at about 55 seconds, it was 212.64 MB before and 216.97 MB after. After closing, the optimized daemon used 33.36 MB PSS.

Any continuous animation costs about 15% CPU in this window regardless of the CSS property, so motion must be short bursts. Voice-reactive effects must be stepped at 12 fps or less and measured.

## Release budget

| Metric | Target or ceiling | Basis |
| --- | --- | --- |
| Idle daemon | **37.79 MB PSS** | 27.79 MB measured plus 10 MB |
| Bubble open | **240 MB total PSS (transient)** | 216.97 MB at about 55 seconds plus 20 MB, rounded up to a multiple of 10 MB |
| Summon latency | **700 ms** | 583 ms worst observed plus 100 ms, rounded up to a multiple of 100 ms |
| Bubble CPU | **≤3% in `idle`, ≤10% in each of `listening`, `thinking`, and `speaking`** | UI and `WebKitWebProcess` combined, as a percentage of one logical CPU |

The open-bubble budget covers the daemon, UI process, and WebKit helpers. Compare summon latency using the ready log’s `elapsed_ms` and animation CPU using ten seconds sampled per state.
