# CUSTOM-ART A2 (branch worktree-agent-a317176f80afa430a): decisions

Slice A2 = the `MCRS|Art` channel, the server store, quotas, validation, the client cache and the up/downloader. No windows (A4/A5), no entity (A3).

- **COMPAT 12 -> 13** (new channel and messages). Take the next free number at merge.
- **Hello carries `ca-enabled`** (closes the A1 open point): a client on a server over the network sets `custom_art::set_active(false)` at connect and follows the
  `Hello` flag, so creative entries and crafting match the server; a vanilla/older server sends no Hello, so they stay off. The integrated server keeps the client's setting.
- **Code layout**: wire + client state machines in `mc-net` (`art_channel.rs`, `art_client.rs`; mc-net now depends on `mc-update` for the sha256, no new crate);
  server in `mc-server` (`art_net.rs` state + `Net` glue, `art_store.rs`, `art_validate.rs`); new server deps `png`, `lewton` (both already in the lock).
- **Settings**: only the three server keys this slice uses, on a new dedicated page "Custom Art" (the Server page is full): `ca-uploads`, `ca-quota-mb`, `ca-rate-kbps`
  (server.properties, Restart, never written back). The single-player/LAN server uses the defaults. Not added yet: `ca_cache_mb` (client; fixed 512 MB
  `DEFAULT_CACHE_BYTES`, the cache takes the limit as a parameter), `ca_max_px`, `ca_max_disc_secs`, `ca_max_size`, `ca_approval`, `ca_show` (A3/A4/A5/A7 use them).
  Limits that are constants for now: 64 px per block, 360 s, painting PNG <= 1 MiB, disc <= 12 MiB, 100 paintings and 20 discs per player.
- **PNG is validated, not re-encoded**: the plan said the server re-encodes; that would make the hash differ from what the client computed and tie every client to the
  server's exact `png` version. Instead the server requires 8-bit RGBA, exactly `w*px x h*px`, a clean full decode and nothing after IEND. The hash is of the uploaded bytes.
- **Ogg**: lewton decodes fully on the worker thread (<= 2 s, <= max seconds + 1 s of samples, 44.1/48 kHz, mono/stereo, length within 1 s of the declared seconds).
  Test fixtures: two 5 KB sine files made with ffmpeg in `crates/mc-server/tests/data/`.
- **Resume**: a partial upload is kept per player name (case-insensitive) for 6000 ticks (5 min, not the plan's 60 s, so it survives a reconnect), at most 32 held.
  `Begin` is answered `Continue{offset}`; the client sends 4 chunks per poll without per-chunk acks (TCP is in order); a gap is answered with `Continue{offset}`.
  Downloads resume by the length of the client's `.part` file; verified by sha256 before it enters the cache.
- **Download pacing**: `ca-rate-kbps` as a per-tick byte credit, at most 4 chunks a tick per client, skipped while the client's outbox holds > 256 KB.
- **Dedup**: a stored hash is answered `Ok` at once to any uploader (no quota charge for the second uploader); a removed hash is `NotAllowed`; state `Pending` exists in
  the index but nothing sets it yet (A7).
- **`Begin.window`** (13 / 14) is on the wire but the server does not read it until the Easel / Disc Writer windows exist (A4/A5 should require it then).
- **Hello again after each stored upload** so the client's "used space" stays right.
- Not done here: the `AddCustomPainting` / `PlayDisc` messages (A3/A6), `/art` commands, approval, bans, the Server Manager page, fuzz targets (proptest of the decoders: the
  unit tests cut every message at every length instead).
