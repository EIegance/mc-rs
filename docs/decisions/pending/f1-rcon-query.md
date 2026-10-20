## D-pending: F1 RCON and Query listeners (ported; probe-checked against the original)

What: `enable-rcon` and `enable-query` now run in `mc_serve`, as `RconServer`/`RconClient` and `QueryResponseHandler` of 1.6.4 do:
`crates/mc-server/src/rcon.rs`, `crates/mc-server/src/query.rs`, wired after the world loads (`mc_serve.rs`) and polled in the tick
(no threads). A remote command runs on the server as the `Rcon` command source (`Source::Rcon`, `Net::run_rcon_command`): what the
command tells it is the reply (`Console.INSTANCE`). Tests: `tests/rcon_query.rs` (the original's RCON replies verbatim, the query
replies built as the original builds them), plus `tools/scripts/rcon_query_probe.py` (the differential probe).

Evidence: `python -I tools/scripts/rcon_query_probe.py all`: both modes (explicit ports, and defaults) identical on 25 steps
(12 query, 13 RCON: wrong and right password, unauthenticated command, list, say, time set, unknown command, usage error,
unknown request type, empty password, short packet and bad length (both close)). Test: `rcon_query` 3 tests pass (GCP).

Why / decisions:
- Bind address: the address the game listens on (`--host`, 127.0.0.1 by default), for RCON and the query, not vanilla's
  `0.0.0.0` when `server-ip` is empty. A remote console on every interface would trigger the Windows firewall prompt and
  contradicts the loopback default; the owner sets `--host 0.0.0.0` to open it, as for the game.
- Query `hostip`: the vanilla rule applied to that address: a specific address is reported as it is; `0.0.0.0` reports the
  machine's own IPv4 (`InetAddress.getLocalHost`). The default is therefore 127.0.0.1, not the machine's LAN address.
- Polled by the tick rather than per-client threads: each RCON poll takes what has arrived (at most 1460 bytes) as one packet,
  as `RconClient` reads it; the query runs its 30 s token clean-up and 5 s full-stat cache on the same clock. Output is the
  same; the timing of a reply is at most one tick (50 ms) later.
- Session ids and tokens: the original's `new Random()` is unseeded; the port seeds its own from the clock (as
  `unseeded_random_long`). The probe masks the tokens; the bytes are otherwise identical.
- Query `hostport`/basic port: the server's port as `mc_serve` runs (`--port` or `server-port`).

Left out (not reached by the probe): a RCON command output over 4096 characters (split into several packets, implemented but
not compared); two requests sent in one TCP segment (vanilla's BufferedInputStream drops the second one, timing dependent: the
port keeps the first 1460 bytes of what has arrived, the same rule, not tested); query tokens older than 30 s (the clean-up).
Non-ASCII session ids (the original's default charset) are kept as bytes.

Also noted, not F1: `mc_serve` writes `op-permission-level`, `enable-command-block` and `spawn-protection` into server.properties;
the original 1.6.4 dedicated server does not add them in this path (the probe lists it, the comparison does not).
