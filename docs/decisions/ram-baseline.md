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

## Provisional budget

- When Hoppie is hidden and idle, the Rust core alone should use about 50 MB PSS or less, with no webview.
- Set the visible bubble's PSS ceiling after measuring the release build.
- The bubble should appear in under about 500 ms after it is summoned.

Re-measure with a release build. Destroy the webview while hidden.
