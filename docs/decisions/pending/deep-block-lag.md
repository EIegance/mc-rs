# DEEP-BLOCK-LAG (bug, user 2026-11-08, 0.7.4)

Symptom: placing / breaking blocks fast at ~100 ms ping in the Deep lags and rubber bands; not on the surface.

## Cause
Block changes themselves took the same path as the surface (`BlockChangeV2` / `BlocksChangeV2` per tick from the holder's list, the
client applies them on its prediction). The difference was the light: `proto2_send_band_light` (WG-D5b) sent every band section whose
light was written in a tick as a whole `BandSections` (blocks, metadata, light). In the Deep nearly every placed / broken block near a
light source (lava, torch) changes light, so each change was followed, a tick later, by a snapshot of the whole section as of the
server's tick. That snapshot reaches the client ~100 ms later, when the client has already placed / broken further blocks: the
snapshot replaced the client's section and put those newer blocks back until their own packets (and the next snapshot) caught up.

## Fix
- New S2C packet 249 `BandLight` (`mc-net/src/proto2.rs`): the light (block + sky when the world has it) of band sections the client holds,
  no blocks. Client `apply_band_light` copies the light arrays into held sections only; blocks are never touched.
- `proto2_send_band_light` sends `BandLight`. Whole `BandSections` remain for the window pass (a section the client does not have yet,
  nothing to revert) and for the >63 changes in one column per tick overflow (a bulk edit, not a player's click rate).
- `mc_update::COMPAT` 21 -> 22 (new packet).
- Test harness: `MemoryPipe::set_lag(ticks)` / `lag_step()` delays the in-process link (test only use; 0 = shipped behaviour).

## Decisions
- A separate packet id, not a flag in `BandSections`: the packet counts per id show in the flight recorder and the tests.
- Not done: the overflow path still resends whole sections (it carries the very changes the 64-entry list could not hold). A version stamp
  per section would be the general guard; nothing else sends a stale copy now.
