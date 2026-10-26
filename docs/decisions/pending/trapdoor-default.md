# TRAPDOOR-DEFAULT: modern trapdoors on by default in the client (user 2026-10-26)

User: "anything needed from the client to place trap doors the modern way, should be on by default." Builds on `trapdoor.md`.

1. Client option `modern_trapdoors` defaults to ON (registry row `on`, `ExtOptions::default()` true). Single-player passes it to the
   integrated server (`integrated_start.rs`), so single-player places trapdoors the modern way unless the player turns it off.
2. Client prediction follows the SERVER, not the client's option. The server announces `modern-trapdoors` on the plugin channel
   `MCRS|Ext` (`mc-net::ext_channel`, payload `[VERSION=1][flags]`, bit 0 = modern), once, in answer to the client's `REGISTER`
   (the REGISTER now lists `MCRS|Ext` next to `MCRS|Skin` and `MCRS|Ench`). `Remote::ext_message` sets the world's flag; a dimension
   change keeps it (`Remote.modern_trapdoors`, read by the respawn handler).
3. Prediction is vanilla (false) for: a vanilla server (never answers), a Rust server with the switch off (sends nothing, so its packets
   are unchanged), and a client that never registers. The integrated server takes the same path (it is a Rust server too).
4. Dedicated server default unchanged: `modern-trapdoors` absent from server.properties = off. The owner opts in in server.properties or
   the Server Manager. The server's `Net.modern_trapdoors` is set by `Server::set_modern_trapdoors`, so the announcement follows the
   switch read at start (no live change, as before).
5. This supersedes decision 3 of `trapdoor.md` (client prediction followed its own option; no handshake was then in scope).
6. A vanilla server or a Rust server with the switch off still removes a floor/ceiling trapdoor on the next update ("server rules win");
   the client shows it only until then, as before.
7. `testdata/rust-extensions-sample.txt` (every key at a non-default value) now carries `modern_trapdoors=off`.

Open: none for the default. Not covered by a test: a dimension change while the announcement is set (the respawn path only copies the flag).
