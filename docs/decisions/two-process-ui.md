# Separate tray and UI processes

The visible development-build baseline was about 420 MB RSS and 258 MB PSS. Closing a window does not guarantee that WebKit releases its process-wide resources. The tray daemon therefore never creates a webview. It launches the same executable with `--ui` for the starter window, and dismissing that window ends the UI process and releases its WebKit resources.

The daemon retains the child handle. A repeated Show request leaves the running child alone. A reaper waits for the child's output pipe to close, collects its exit status and clears the handle. Quit kills and waits for the child before allowing the daemon to exit. The UI checks its launch parent's PID every two seconds so it can exit even if the daemon receives SIGKILL.

The daemon writes `hoppie.YYYY-MM-DD.log` and the UI writes `hoppie-ui.YYYY-MM-DD.log`. Each retains seven dated files. The spawn and first completed page load share a request ID. The ready interval starts immediately before spawning and includes process startup, window construction and loading the starter page. Child lifetimes use a monotonic clock. A normal dismissal logs exit code 0. Signal exits use the shell convention, so SIGKILL is recorded as 137.

## Desktop measurements

Measured on Linux/X11 with a debug build and bundled starter UI assets. Each row is one run of `./scripts/measure-ram.sh` in decimal MB. Only the window-open sample included a UI child and WebKit helpers.

| Tray action | Daemon RSS | Daemon PSS | Total RSS | Total PSS |
| --- | ---: | ---: | ---: | ---: |
| Fresh start | 66.03 | 55.74 | 66.03 | 55.74 |
| Show Hoppie | 66.22 | 30.73 | 472.80 | 269.67 |
| Close 1 | 66.34 | 54.16 | 66.34 | 54.16 |
| Close 2 | 66.34 | 52.60 | 66.34 | 52.60 |
| Close 3 | 66.30 | 55.79 | 66.30 | 55.79 |
| Close 4 | 66.33 | 55.83 | 66.33 | 55.83 |
| Close 5 | 66.29 | 50.63 | 66.29 | 50.63 |

The daemon finished 0.26 MB RSS above fresh start. A second Show while the window was open kept the same UI PID and window. Each normal dismissal exited with code 0 and released both WebKit helpers. Quit with the sixth window open reaped the UI (exit code 137) and the daemon exited with code 0. In a separate run, killing the daemon with SIGKILL left the UI alive for at most 0.767 s. A PID check after each shutdown found no surviving Hoppie or WebKit processes from the run.

The five open/close cycles logged `UI window ready` at 41,149, 2,614, 1,248, 1,392 and 1,252 ms. The Quit and orphan runs logged 1,260 and 1,229 ms. All seven debug measurements exceeded the provisional 500 ms summon target. Release-build latency remains unmeasured.
