# Movable bubble

The tray’s **Move Hoppie** item and `hoppie --move` temporarily enable pointer input so the mascot can be dragged. The outline uses white and dark borders and stays static. Outside move mode, the bubble passes clicks and scrolling through to the app underneath.

The existing private `ctl.sock` accepts `summon` and `move` in lines of at most 64 bytes. The daemon sends `{"mode":"move"}` or `{"mode":"normal"}` over `ui.sock` alongside the existing state frames. The UI validates both fields and values and applies a 256-byte line limit. The inherited daemon-to-child pipe carries tray Reset and an open bubble’s summon action. The UI decides whether summon leaves move mode or closes a bubble that is already in normal mode.

Rust disables pointer input again after ten seconds without a drag or window movement, on Esc, on summon, or on close. Reset also leaves move mode and cancels any pending save. The window capability permits Tauri’s `startDragging()` for the bubble.

The UI saves `{"x":710.0,"y":240.0}` in logical pixels once the window has stopped moving for 500 ms. The file is `$XDG_CONFIG_HOME/hoppie/bubble.json` or `~/.config/hoppie/bubble.json`. The Hoppie directory uses mode `0700` and the file uses mode `0600`. The UI writes a temporary file in the same directory and renames it into place. The next opening restores the position if the whole bubble fits within a current monitor work area. Reset removes the file and puts the bubble back at its configured corner. Under native Wayland, the compositor owns absolute placement, so the UI skips saving and restoring coordinates.

Milestone 1.7b can restrict the native input region to the mascot silhouette so dragging is always available and the transparent margin passes pointer events through. That needs its own Linux input-region decision. [Bubble pointer input](bubble-pointer-input.md)
