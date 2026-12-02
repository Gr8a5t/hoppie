# Bubble state channel

The daemon opens a Unix socket at `$XDG_RUNTIME_DIR/hoppie/ui.sock` for each bubble launch. The launcher owns the socket for the child’s lifetime and unlinks it when it reaps the child or quits. `ctl.sock` takes short-lived summon commands from the CLI. The separate UI socket carries state in one direction over a connection that lasts as long as the bubble.

Both sockets use the user’s runtime directory. The Hoppie subdirectory is mode `0700`, and the UI socket is mode `0600`. Each newline-delimited JSON object has one `state` field with a literal value of `idle`, `listening`, `thinking`, or `speaking`. The reader allows up to 256 bytes before the newline. It discards oversized lines and logs invalid JSON and unknown states without including the payload. Only the validated state reaches the frontend. A closed connection exits the UI process.

The daemon sends the current state upon connection. Rust holds it until the frontend subscribes to `hoppie://state`, then emits state changes to the bubble. The UI defaults to idle when the runtime directory is unavailable. The optional `HOPPIE_DEMO_STATES=1` timer advances every two seconds while the UI is connected. The daemon and UI log state names and the launch request ID.
