# Bubble pointer input

The UI process calls Tauri’s `set_ignore_cursor_events(true)` after requesting that the window be shown. The desktop can then route clicks and scrolling to the app beneath the bubble while the mascot stays on top. The UI logs the result and keeps showing the bubble if the call returns an error. The summon shortcut still toggles the bubble, and Esc closes it when it has keyboard focus.

On XWayland, the installed Tao runtime leaves a 1×1 input rectangle at the window’s top-left corner. That pixel can still receive pointer events.

Dragging and clicking to expand will need an input region shaped like the mascot. That region would reserve the mascot pixels for Hoppie and let pointer events through the surrounding transparent margin. On Linux, configuring the region will probably need the `gtk` crate and its own decision.
