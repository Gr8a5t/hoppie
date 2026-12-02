# Bubble animation cost

The release bubble used 16.29% combined UI and WebKit CPU in idle and 17.79% in speaking in the 1.6 run. With GNOME animations disabled, the user measured 0.0–0.5% CPU per process over eight seconds. [Release baseline](ram-baseline.md)

## Effect measurements

Measured on Ubuntu 26.04.1 with GNOME animations on and the bubble running under XWayland. Each debug run loaded the built frontend and applied a temporary CSS override to an otherwise static bubble. Samples used ten seconds of user and system CPU time from `/proc/<pid>/stat` after the window settled. The ring animation trials use the static green ring as their reference. The hop trial includes one full 800 ms hop.

| Effect | UI (%) | WebKitWebProcess (%) | Combined (%) |
| --- | ---: | ---: | ---: |
| Static mascot | 0.10 | 0.10 | 0.20 |
| Continuous float | 10.20 | 5.20 | 15.40 |
| Timed idle hop | 0.80 | 0.70 | 1.50 |
| Static listening ring (green) | 0.20 | 0.10 | 0.30 |
| Static thinking ring (purple) | 0.00 | 0.20 | 0.20 |
| Static speaking ring (pink) | 0.20 | 0.20 | 0.40 |
| Static mascot scale (1.05×) | 0.00 | 0.20 | 0.20 |
| Continuous ring scale | 9.70 | 5.40 | 15.10 |
| Continuous ring opacity | 10.70 | 5.80 | 16.50 |
| Continuous ring scale and opacity | 10.40 | 5.50 | 15.90 |
| Continuous mascot tilt | 9.80 | 5.30 | 15.10 |
| Continuous mascot bounce | 10.40 | 6.10 | 16.50 |

## Decision

Idle stays still between 800 ms hops ten seconds apart. The eight-second candidate reached 3.70% combined CPU when two hops landed in the same ten-second sample. Listening pulses a plain green border once on entry and keeps the mascot at 1.05×. Thinking tilts the mascot once inside a purple ring. Speaking gives it one quick bounce inside a pink ring. The three rings remain visible after their cues. The animation class sets `will-change` on the moving element and clears it on completion. Hiding the page or enabling reduced motion clears the class and cancels the idle timer. The static mascot and rings identify all four states under reduced motion.

## WebKit switches

The user tested both switches on the earlier release. With `WEBKIT_DISABLE_COMPOSITING_MODE=1`, UI CPU rose slightly to about 10–11%. With `WEBKIT_DISABLE_DMABUF_RENDERER=1`, UI CPU stayed around 10%. This milestone uses WebKit's defaults.

## Release verification

XDamage reported 52 events during each of two idle hops and zero in the quiet intervals. Frames sampled from the 160×160 XWayland window left at least 10 px clear at each edge. With GNOME animations disabled, idle showed a still mascot and each active state showed a static colored ring. The test restored the previous GNOME setting. [Release CPU](ram-baseline.md#release-animation-cpu)
