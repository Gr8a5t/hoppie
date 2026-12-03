# Piper TTS benchmark

Measured on December 3, 2026 on the Intel Core i5-4300U laptop running Ubuntu 26.04.1 LTS. The benchmark used Python 3.14.4, Piper 1.8.0, ONNX Runtime 1.32.0, and NumPy 2.5.5.

## Maintenance

GitHub lists the original MIT-licensed `rhasspy/piper` repository as archived, and its README points to the Open Home Foundation's `OHF-Voice/piper1-gpl` fork. The GPL-3.0 fork released v1.8.0 on September 4, 2026 and had a recorded push on December 2, 2026. Its README is recruiting maintainers. [Original repository](https://github.com/rhasspy/piper) · [Active fork and install instructions](https://github.com/OHF-Voice/piper1-gpl) · [v1.8.0 release](https://github.com/OHF-Voice/piper1-gpl/releases/tag/v1.8.0)

## Voices and licenses

The model cards list these licenses under **Dataset**. A release would need to confirm the terms for redistributing the model weights and comply with Piper's separate GPL-3.0 terms.

| Voice | Locale | Quality and sample rate | ONNX bytes | Config bytes | License in model card |
| --- | --- | --- | ---: | ---: | --- |
| `en_US-ljspeech-medium` | US English | Medium, 22,050 Hz | 63,531,379 | 4,972 | Public domain, LJ Speech dataset. [Model card](https://huggingface.co/rhasspy/piper-voices/blob/main/en/en_US/ljspeech/medium/MODEL_CARD) |
| `en_GB-cori-medium` | UK English | Medium, 22,050 Hz | 63,221,984 | 6,354 | CC BY 4.0, NVIDIA's Hi-Fi Multi-Speaker English TTS Dataset. Keep the required attribution. [Model card](https://huggingface.co/rhasspy/piper-voices/blob/main/en/en_GB/cori/medium/MODEL_CARD) |
| `en_US-ryan-low` | US English | Low, 16,000 Hz | 63,104,526 | 4,165 | CC BY-NC-SA 4.0, RyanSpeech. The dataset terms restrict commercial use. [Model card](https://huggingface.co/rhasspy/piper-voices/blob/main/en/en_US/ryan/low/MODEL_CARD) |

## Test sentences

- Short — “Your next lecture starts at nine.”
- Medium — “Before tomorrow's seminar, check the reading list, finish the first two chapters, and bring one question to discuss with your group.”
- Long — “For the group presentation next Thursday, review the two sources we selected during the last meeting, write a short summary of the argument each author makes, compare the evidence they use to support their conclusions, and bring your notes to the library so we can decide together which points to include in the slides and who will introduce them.”

## Synthesis timings

Each combination of voice, sentence, and thread setting ran five times for 90 trials in total. Each trial launched a fresh process with the OS file cache left in place. Cold start runs from process launch to a loaded voice. First audio runs from launch to the first available PCM bytes. Synthesis time runs from submitting text to completing PCM generation. RTF is synthesis time divided by generated audio duration. These single sentences returned one PCM chunk each, so time to first PCM after loading matched synthesis time to the nearest millisecond. The smallest first PCM time after loading was 135 ms. The audio stayed in memory.

Cells show **median / worst**.

| Voice | ONNX threads | Sentence | Cold start (ms) | First audio from launch (ms) | Total synthesis (ms) | RTF |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| LJ Speech | 1 | Short | 1060 / 1194 | 1386 / 1574 | 323 / 379 | 0.164 / 0.191 |
| LJ Speech | 1 | Medium | 1081 / 1330 | 2519 / 2604 | 1278 / 1438 | 0.162 / 0.186 |
| LJ Speech | 1 | Long | 1133 / 1201 | 4505 / 4772 | 3303 / 3621 | 0.175 / 0.193 |
| LJ Speech | 2 | Short | 1060 / 1150 | 1293 / 1434 | 233 / 284 | 0.119 / 0.145 |
| LJ Speech | 2 | Medium | 1076 / 2152 | 1894 / 3774 | 828 / 1619 | 0.110 / 0.207 |
| LJ Speech | 2 | Long | 1084 / 1567 | 3296 / 4119 | 2204 / 2760 | 0.116 / 0.145 |
| Cori | 1 | Short | 757 / 1008 | 1092 / 1360 | 334 / 418 | 0.165 / 0.207 |
| Cori | 1 | Medium | 751 / 1363 | 1905 / 3120 | 1134 / 1756 | 0.156 / 0.241 |
| Cori | 1 | Long | 748 / 758 | 3910 / 4278 | 3151 / 3524 | 0.175 / 0.199 |
| Cori | 2 | Short | 751 / 760 | 985 / 1003 | 226 / 251 | 0.114 / 0.126 |
| Cori | 2 | Medium | 863 / 1089 | 1705 / 2346 | 954 / 1397 | 0.130 / 0.190 |
| Cori | 2 | Long | 788 / 894 | 3159 / 3507 | 2298 / 2622 | 0.128 / 0.148 |
| Ryan | 1 | Short | 811 / 869 | 1022 / 1081 | 208 / 236 | 0.129 / 0.143 |
| Ryan | 1 | Medium | 797 / 957 | 1609 / 1790 | 798 / 833 | 0.129 / 0.134 |
| Ryan | 1 | Long | 807 / 843 | 2974 / 3588 | 2223 / 2745 | 0.136 / 0.164 |
| Ryan | 2 | Short | 789 / 1089 | 939 / 1240 | 150 / 173 | 0.096 / 0.103 |
| Ryan | 2 | Medium | 803 / 858 | 1354 / 1383 | 524 / 567 | 0.087 / 0.092 |
| Ryan | 2 | Long | 789 / 819 | 2341 / 2456 | 1545 / 1671 | 0.093 / 0.102 |

## Piper resources during synthesis

The harness set ONNX Runtime's intra-op count to 1 or 2, with sequential graph execution and one inter-op thread. Linux reported one additional thread in each process. The sampler read `/proc/<pid>/smaps_rollup` with a 5 ms wait between reads and captured 14–285 samples per synthesis. RSS and PSS are sampled peaks in decimal MB. Average CPU divides process CPU time by elapsed synthesis time. 100% is one logical CPU.

Cells show **median / worst** across the five trials.

| Voice | ONNX threads | Sentence | Peak RSS (MB) | Peak PSS (MB) | Average CPU (%) |
| --- | ---: | --- | ---: | ---: | ---: |
| LJ Speech | 1 | Short | 205.9 / 207.1 | 198.9 / 200.1 | 98.8 / 99.0 |
| LJ Speech | 1 | Medium | 338.6 / 342.4 | 331.5 / 335.4 | 99.2 / 99.4 |
| LJ Speech | 1 | Long | 558.2 / 564.9 | 550.5 / 557.8 | 99.4 / 99.7 |
| LJ Speech | 2 | Short | 208.1 / 208.1 | 201.1 / 201.1 | 191.5 / 193.2 |
| LJ Speech | 2 | Medium | 340.5 / 342.2 | 333.5 / 334.2 | 195.8 / 196.9 |
| LJ Speech | 2 | Long | 559.4 / 564.1 | 551.8 / 557.2 | 195.0 / 197.2 |
| Cori | 1 | Short | 200.6 / 202.5 | 193.3 / 195.4 | 98.5 / 98.9 |
| Cori | 1 | Medium | 324.5 / 325.3 | 317.3 / 318.2 | 99.3 / 99.5 |
| Cori | 1 | Long | 531.8 / 536.8 | 524.7 / 529.8 | 99.4 / 99.8 |
| Cori | 2 | Short | 201.8 / 203.4 | 194.3 / 196.3 | 191.7 / 192.8 |
| Cori | 2 | Medium | 326.9 / 327.4 | 319.9 / 320.2 | 188.3 / 195.7 |
| Cori | 2 | Long | 537.1 / 539.2 | 530.1 / 532.2 | 191.8 / 197.5 |
| Ryan | 1 | Short | 180.5 / 181.4 | 173.4 / 174.2 | 98.5 / 98.7 |
| Ryan | 1 | Medium | 250.2 / 252.9 | 242.7 / 245.2 | 99.1 / 99.4 |
| Ryan | 1 | Long | 398.6 / 440.3 | 391.5 / 433.3 | 99.2 / 99.6 |
| Ryan | 2 | Short | 181.3 / 182.8 | 174.3 / 175.2 | 187.3 / 189.5 |
| Ryan | 2 | Medium | 250.1 / 253.1 | 242.4 / 246.2 | 195.6 / 196.1 |
| Ryan | 2 | Long | 399.9 / 439.3 | 392.9 / 432.3 | 197.4 / 197.8 |

In `trials.json`, **172.76 MB PSS** is the lowest individual Piper synthesis peak across all 90 trials. It came from the fifth Ryan Low short-sentence trial with one thread. That group's five per-trial peaks had a **173.4 MB median** and a **174.2 MB worst**.

The **432.3 MB PSS** value is the highest per-trial peak across the five Ryan Low long-sentence trials with two threads. It is the lowest worst-case peak among the long-sentence groups. The two-thread group's median was **392.9 MB**, and the lightest individual long-sentence trial peaked at **388.55 MB** with one thread.

## Combined RAM during playback

The release bubble ran under XWayland on GNOME Wayland. It warmed up for 55 seconds with `HOPPIE_DEMO_STATES=1`. On each speaking transition, PipeWire's `pw-play` started playing the generated short sentence. The harness took one RAM reading before asking the same Piper worker to synthesize the long sentence during the rest of playback.

The harness ran `./scripts/measure-ram.sh` with a temporary `pgrep` shim that supplied the PIDs of the test daemon, UI, two WebKit helpers, and Piper. The separate playback helper sat outside that five-process total. The peak column selects the snapshot with the highest total PSS during actual playback and gives RSS from that same snapshot.

| Voice | ONNX threads | Samples | Total PSS with short clip only (MB) | Piper PSS at combined peak (MB) | Total RSS at peak (MB) | Peak total PSS (MB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| LJ Speech | 1 | 19 | 420.42 | 340.01 | 795.89 | 563.68 |
| LJ Speech | 2 | 16 | 424.22 | 494.84 | 950.85 | 718.73 |
| Cori | 1 | 19 | 417.94 | 340.58 | 796.27 | 564.10 |
| Cori | 2 | 14 | 419.33 | 410.98 | 866.85 | 634.66 |
| Ryan | 1 | 15 | 397.05 | 267.27 | 726.64 | 494.47 |
| Ryan | 2 | 13 | 398.41 | 391.71 | 848.67 | 616.61 |

The largest combined sample was LJ Speech with two threads.

```text
PID      Name                         RSS (MB)     PSS (MB)
28753    hoppie                          58.74        21.31
28767    hoppie                         142.29        63.54
28797    WebKitNetworkProcess            52.55        16.46
28812    WebKitWebProcess               194.17       122.57
29205    piper                          503.11       494.84
         Total                          950.85       718.73
```

## Recommendation

Piper was rejected for v1 TTS. Every tested combination of voice and thread count exceeded the cold first-audio and Piper memory limits. Even playback of the short clip alone exceeded the combined memory limit. [Provisional Groq TTS decision](voice-providers.md#text-to-speech)

| Budget | Best observed result and measurement |
| --- | ---: |
| Piper peak PSS at most 100 MB | 172.76 MB, lowest individual synthesis peak |
| First audio under 500 ms from cold launch | 905 ms, fastest individual trial |
| Total PSS while speaking at most 340 MB | 397.05 MB, lowest combined PSS snapshot during short-only playback |

The lowest peak across the full playback runs was **494.47 MB combined PSS**. Those runs also requested long-sentence synthesis during short-clip playback.

Loading the model ahead of time gave all short trials first PCM within 500 ms. Every medium and long group still missed that limit on its worst run after loading, and keeping Piper loaded would add to Hoppie's idle footprint. The fastest short voice was Ryan, whose model card lists noncommercial dataset terms. The result applies to the tested Piper Python package and CPU settings.

## Commands

Run the measurements from the Hoppie checkout. The installed package, model cards, benchmark harness, and raw JSON results are kept in the external benchmark directory.

```bash
bench_dir="$HOME/.local/share/hoppie-bench/piper-2.0b"
mkdir -p "$bench_dir/voices"
python3 -m venv --without-pip "$bench_dir/.venv"
wget -nv -O "$bench_dir/pip.pyz" https://bootstrap.pypa.io/pip/pip.pyz
"$bench_dir/.venv/bin/python" "$bench_dir/pip.pyz" --disable-pip-version-check \
  install --no-cache-dir --only-binary=:all: 'piper-tts==1.8.0'
"$bench_dir/.venv/bin/python" -m piper.download_voices --data-dir "$bench_dir/voices" \
  en_US-ljspeech-medium en_GB-cori-medium en_US-ryan-low
stat -c '%s %n' "$bench_dir"/voices/*.onnx "$bench_dir"/voices/*.onnx.json

PYTHONDONTWRITEBYTECODE=1 "$bench_dir/.venv/bin/python" "$bench_dir/bench.py" run \
  --data-dir "$bench_dir/voices" --repetitions 5 --output "$bench_dir/trials.json"
PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 "$bench_dir/live.py" \
  --bench-dir "$bench_dir" --binary src-tauri/target/release/hoppie \
  --output "$bench_dir/live.json" --warmup 55
/usr/bin/python3 "$bench_dir/tables.py" "$bench_dir/trials.json" --live "$bench_dir/live.json"
```
