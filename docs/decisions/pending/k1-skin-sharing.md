## D-pending: K1 - launcher-profile skins visible to the other Rust-client players (`MCRS|Skin`)

**What.** An extension (no effect on vanilla clients or servers). 1.6.4 downloads a player's skin by name from a skin server, which an
offline name never has, so the profile's skin (`--skin`) only ever reached the local body (`skins::player_skin`: the profile's skin for
the player with the profile's name, Steve for everyone else). Now a Rust client shares it through a custom payload (packet 250):

- `REGISTER` (the Bukkit/Forge convention, a NUL separated channel list) with `MCRS|Skin`: sent by every Rust client right after the login
  (with `MC|Brand`). The server sends the channel only to clients that registered it, so a vanilla client is sent nothing (an
  `oracle_*` run, which never registers, is byte-identical: 1280 tests pass).
- `MCRS|Skin` client -> server: `[1][RGBA 64x32 = 8192 bytes]`; server -> client: `[1][name length][name][RGBA]`. Codec and validation in
  `mc_net::skin_channel` (version byte, exact length, payload <= 16 KB, name 1..48 bytes without control characters).
- `mc_server::skin_share`: stored per player for the session (`ServerPlayer.skin`), relayed to every other registered player, sent to a
  client at its registration for the skins already there. Only a registered player may upload, at most 8 uploads per session.
- Client: `skins::RemoteSkins` (by name, at most 256 players, keys `remote/skin/<name>`), the texture is made on first bind
  (`Ctx::bind`), a new skin of a known player drops its old texture. The own name is ignored (the profile's skin wins).
- Toggles: launcher "Share my skin with other Rust players" (default on; off passes `--no-share-skin`; receiving stays on), the server
  property `share-skins` (default true; read only when the file has it and never written, like `simulation-distance`, so the file stays
  what vanilla writes). Net default true, so the integrated server (LAN) shares too.

**Why raw RGBA, not a PNG.** The receiver needs no PNG decoder (nothing to crash on hostile data: the length is the whole validation), it
always fits packet 250's 16-bit length (a 64x32 PNG of noise is ~8.3 KB, a 64x64 one over 16 KB), and the sender already has the sheet
(`skin_sheet` folds a 64x64 skin into the 1.6.4 layout). The client decodes only its own launcher-checked file.

**Alternatives.** An HTTP skin server (needs a service; Mojang's is off limits - offline accounts only); sending the PNG (decoder on
every client + size limits); relaying through entity metadata (no vanilla field fits). A `REGISTER`-less design (send to every client)
was rejected: a vanilla client would receive an unknown payload, harmless for 1.6.4 but not guaranteed for other servers/proxies.

**Evidence.** Unit tests in `skin_channel`, `skin_share`, `skins`, `settings`, launcher `game`; `mc-server/tests/skin_share.rs` (the packet
path), `mc-server/tests/skin_live.rs` (real sockets with the encrypted login; the real `mc_serve` binary, two clients, A's bytes arrive at
B; `share-skins=false` stops it), `net_client::tests::a_published_game_relays_the_skins_to_the_rust_clients_that_registered` (two Rust
`Remote`s over the LAN, late joiner, vanilla-like guest).

**Known limits.** Textures replaced by a new skin are not deleted (render-gl has no texture delete; 8 uploads x 8 KB per player at most).
A player who leaves keeps its skin in the other clients' cache for the session (a rejoin with a new skin replaces it). No GPU scene.
