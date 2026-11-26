# RM-1 `mc-remote`: decisions (builder, 2026-11-26)

Plan: `docs/extensions/remote-manager/PLAN.md` sections 2, 3, 7. All of these are the closest reading of the plan; change freely.

- **Crates**: `snow =0.9.6` (not 0.10: edition 2024, newer rand stack; 0.9.6 shares rand_core 0.6 with spake2), `spake2 =0.4.0`,
  `sha2 =0.10.9` (END hashes), `getrandom =0.2.17`, `zeroize =1.9.1`. `Cargo.lock` carries the 170 new lines (generated on the VM).
  Workspace `members = ["crates/*"]` already covers the crate: no `Cargo.toml` members edit.
- **Transport**: `StatelessTransportState` split into a `Sealer` (writer thread) and an `Opener` (reader thread) with explicit
  u64 nonce counters, so reader and writer never share a lock.
- **Prologue** = client prelude (9 bytes) + the agent's 6-byte answer (the plan said "the prelude bytes"; this also binds the chosen version).
- **Ready frame**: after either handshake the agent's first transport frame is a PONG; the client's `connect` / `pair` waits for it.
  Reason: with a wrong pair code the failure only shows at the agent's reading of Noise message 3, which the client cannot check;
  without the frame `Conn::pair` would return Ok and fail later. Every refusal (wrong code, no active code, unpaired key, rate or
  connection limit) is a silent close and shows as `Error::Rejected`.
- **Counted failure** = a pairing handshake whose Noise message 3 does not authenticate (`AgentPolicy::pair_failed`). Connections refused
  before crypto (no active code, 1 per 2 s) are not counted. Burn after 10 is `PairCode` (valid 30 min, single use); the daemon (RM-2)
  owns the file and calls `mark_used` after `pair.finish`.
- **Key file** = 64 bytes, secret then public (snow cannot derive the public key from a secret). 0600 via a 0600 temp file + rename.
  DPAPI wrapping for the Manager (plan section 2) is RM-5's: it wraps `Keypair::to_bytes()`.
- **Pairing connection**: only `pair.finish` is served until it answers ok (then the connection is a normal session); any other op gets
  `denied`; no `pair.finish` within 10 s closes it.
- **Stream protocol details the plan left open**: a RES with `"more": true` is a header (stream stays open: `fs.write`'s `{resume_from}`);
  a final RES (no `more`), a server END or a CANCEL closes a stream. `Conn::upload` reads the header RES, sends DATA from `resume_from`
  (reading the skipped prefix once for the sha256), END `{sha256,size}`, then waits for the agent's final RES. `Conn::download` expects
  DATA then END (or a failing RES). A request dropped by the handler without an answer is cancelled for the client.
- **Threads**: one thread per REQ on the agent (bounded by 16 open streams); the "4 concurrent transfers" cap is the agent's (RM-3) to
  enforce with `res_err("busy", ..)`.
- **Not bumped**: `mc_update::COMPAT` (no game packet, block or world format changes).
- Latency test asserts p90 < 100 ms and max < 1 s of REQ/RES while a 50 MB upload, a 20 MB download and an event stream run
  (strict max < 100 ms would flake on a loaded VM).
