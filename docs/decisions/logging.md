# System logging

Hoppie uses `tracing` for structured events. `tracing-subscriber` formats them as text and filters Hoppie's events at INFO, or DEBUG when `FeatureFlags.debug_logging` is enabled. Development builds also write to the terminal. Panic records contain the source location and omit the payload, which can include user input.

`tracing-appender` rotates files daily in the user's state directory and moves disk writes to a background worker. After the first write of each UTC day or process start, the worker keeps the seven newest dated logs. Pruning after the write preserves the seventh file when the app restarts on the same day. Tauri holds the worker guard until exit so queued records can flush.
