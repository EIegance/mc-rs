# far-fix-c: upload caps of the far ring (SRV-RD slice C)

Spec: `U:/mcwt/reports/far-ring-cost.md` ("Caps that look wrong" 1-3). Code: `crates/mc-server/src/far_ring.rs` (`far_affordable`, `far_refill`),
tests `far_ring_caps_tests.rs`. Off (`max-lod-render-distance` 0) never reaches any of it; a memory connection (integrated server) has no caps.

Decisions (the spec left the numbers open):
- **Four caps, all on the send step, fixed-rate and HZ-2 paths alike:** (a) a per-connection byte bucket, 1 MB/s (`CONN_BYTES_PER_TICK` 50 000, burst 2
  ticks); (b) the socket backlog (`Player::write_backlog`, set by `netio::write_out_net` from the writer's `pending` bytes) plus this tick's far
  bytes must stay under 48 KB (`BACKLOG_MAX`; a real chunk waits at most about 0.2 s at 2 Mbit/s); (c) with the pacer at most 2 unacked batches
  (`FAR_MAX_UNACKED`, the report's proposal; the pacer's own 8 stays for real chunks); (d) the server-wide bucket.
- **Server setting `far-upload-limit`**, Mbit/s for all players together, default **8** (about half of a typical home upload of 10-20 Mbit/s; the same as
  one player's HZ-2 fill speed, so a lone player's fill time is unchanged), 0 = unlimited, range 0-1000, Restart, dedicated only (the integrated server
  has none, so it needs no single-player switch). The share is split evenly between players with far chunks ready or being read; unspent share stays in the
  bucket (burst 4 ticks).
- A chunk may overshoot the allowance by its own size (debt repaid by the next refills), so a chunk bigger than the allowance still goes.
- No COMPAT bump: no packet, id or world format changed.
- Open to LAN guests of the integrated server are socket players: they get caps (a) to (c); the server-wide limit is 0 there (no setting).
