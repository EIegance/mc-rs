# packets-audit-fixes (audit 2026-11-25, `U:/mcwt/reports/fable-packets-1125.md`)

Decisions made where the audit left the numbers open:

- **M1 (MCRS|Ids)**: a level rise now only marks a resend (`fb_resend_from`, the lowest level it came from); `Net::ids_flush` runs once per player after the tick's packets
  and resends at the final level. At most one resend per `IDS_RESEND_GAP` = 10 ticks (0.5 s) per connection: a rise inside the gap waits for it (the level itself is in
  force at once, so chunks sent meanwhile are already rewritten for it). A connection takes at most `MAX_IDS_RISES` = 8 rises (a client announces once or twice); later
  ones are dropped. Both are always on. Not done: skipping `ids_resend_bands` / `ids_resend_entities` when no row differs between old and new (the collapse bounds the cost).
- **S1 (always-on caps)**: `hardening::gap(hardened, strict)` = the strict gap with `server-hardening`, else a quarter of it with a floor of 2 ticks (vox edit 2, patrol edit 2,
  voice change 5, art begin / list 2 (art delete 2), Proto2 deep toggle / re-REGISTER 5). Proto2 echo of bounds that are active already: once per 20 ticks without the
  switch (once only with it). REGISTER: 32 per connection without the switch (8 + canonicalised with it). Content session: 4x the packs without the switch (2x with it).
  The strict set stays behind `server-hardening`. The voice-state "pending" flush uses the same effective gap.
- **S2**: every relay lock goes through `lock()` (poison -> log line, take the data over); a panic on one datagram / fallback frame is caught per frame and logged.
- **S3**: a `Missing` / `Removed` answer counts as one of `CHUNKS_PER_TICK` (4) in `poll_downloads` (a two-line change in the download poll; `want` untouched).
- No COMPAT bump: no packet or id changed.
