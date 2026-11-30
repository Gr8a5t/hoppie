# Global summon shortcut

The daemon registers `config::DEFAULT_HOTKEY` (`Ctrl+Alt+H`) with the official `tauri-plugin-global-shortcut` crate. The bubble must be summonable while another application has focus and while the UI process is absent. The plugin provides native press and release events on X11 using the existing Tauri runtime. Registration and event handling stay in Rust.

Each hotkey event gets a request ID. A fresh press and the tray’s Show Hoppie action use the same summon event. The supervisor serializes toggles and ignores requests less than 300 ms apart. Closing the daemon’s end of the UI child’s stdin pipe asks the child to close its window. The daemon retains the child handle until exit.

The daemon installs the tray first. On Wayland, or if the desktop rejects the shortcut, it logs the configured key, registration error, and session type. The tray remains available.
