# CLI summon trigger

`hoppie --summon` sends one line to `$XDG_RUNTIME_DIR/hoppie/ctl.sock` and exits. The daemon accepts requests on a background thread and passes accepted requests to the same `summon()` handler used by the tray and X11 hotkey. The existing UI supervisor serializes the toggles and debounces repeated presses.

The runtime subdirectory has mode `0700` and the socket has mode `0600`, which limits access to the local account. Each connection gets one line of up to 64 bytes and a short read timeout. The only accepted payload is `summon`. Rejected inputs are logged by category so their contents stay out of the logs. The daemon dispatches a fixed action with a request ID generated locally.

Before initializing the tray, the daemon takes an exclusive standard-library file lock in Hoppie’s state directory. This also covers startup with `XDG_RUNTIME_DIR` unset. A lock alongside the socket protects the runtime path across launches with different state directories. The daemon keeps these lock files in place so launches lock the same inodes. On a graceful exit it unlinks the socket. On restart it can replace a stale socket if the old listener has gone away. Without a usable runtime directory it logs an error and the tray remains available.

`scripts/install-gnome-shortcut.sh [path-to-hoppie]` reads the compiled default hotkey from the selected binary and previews the GNOME custom shortcut before applying it. The shortcut runs that binary by absolute path with `--summon`. The installer preserves the existing custom shortcut list and owns the `hoppie-summon` entry. Run the script with `--remove` to remove that entry.
