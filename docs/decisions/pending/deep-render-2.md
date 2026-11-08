# deep-render-2: DEEP-EXPOSED-VIEW and DEEP-SLOW-CHUNKS (user 2026-11-07)

## DEEP-EXPOSED-VIEW (option `deep_view`, Video > Details "Deep View", default on, live)
* Opening test: a column is open when a cell of its height map is under y 0 (a hole through the bedrock; the height map already walks the Deep, so no new
  per-column state). `mc-server/src/proto2_net.rs`: `open_low_of` (section of the hole's floor, one more under it), `open_low_near` (the 8 columns round an
  open one share its depth: a shaft's wall may stand in the next chunk), `open_bits`.
* Server: a v2 client that said "deep view" gets those Deep sections (-1 down to the floor + 1) out to the view's edge, on top of the old window rule; a world
  with no opening sends nothing more (test: no hole = no Deep section, same band packet count as a client that did not ask). The opening closing drops them again.
  Per pass the cost is one `min` over 256 ints per loaded column of the view square.
* Client says so with a 2-byte message `[VERSION, flags]` on `MCRS|Proto2` (bit 0 = `DEEP_VIEW_FLAG`), after the bounds echo and whenever the option changes.
  The 5-byte echo is untouched, a server without the message ignores it. `mc_update::COMPAT` 20 -> 21. SP: the same message goes over the in-process link, so
  the one option is the single-player switch too (no separate server key: it is the client's look option, the server only follows the client).
* Off = today's look: no sections, the dark disc (`MC_DEEP_VIEW=0` env stays the older hook: also the blue sky plane and no fog ease).
* Known limits: the openings' sections are sent whole (a mostly-stone section compresses to a few hundred bytes); a Deep cave beside the shaft floor beyond one
  section under it is not sent; a hole seen at a far distance shows what the 3x3 columns hold, the rest is the disc.

## DEEP-SLOW-CHUNKS
* Cause (user's flight recorder "The deep fps drops": `w_update` 9.4 ms of 11.7 ms every frame at y -50; 331 one-section `BandSections` packets in 10 s, all at the
  view's far ring): `MeshQueue::notify_bands` marked the column's WHOLE band and the 3 x 3 columns round it dirty for every band packet. The Deep arrives
  a section or two per packet, so each packet re-marked (and re-meshed) what the earlier ones had just made; the queue never drained and the fill budget
  (`fill_budget`, up to 6 ms a frame while more than 64 sections wait) was spent on it every frame.
* Fix: `Event::BandsLoaded` carries a mask of the sections that came or went; `notify_band_sections` marks those and their 3 x 3 x 3 neighbours only.
  Same meshes, fewer re-meshes; no setting.
* Not changed: block / light changes of the Deep, the settle logic, the fill budget. Meshing every section of a far Deep that nobody can see (cave
  culling would hide it) is still done once each; skipping those would pop when the view opens, not done.

## Deep fall (user's recording "Deep fall chunk rendering", 0.7.3)
* The recording (10 s at y -85..-99 after the fall): exactly 8 `BandSections` packets in every busy tick, 707 in 10 s, still arriving after the landing:
  the far ring (up to ~1700 columns at view 20) went out at `COLUMNS_PER_TICK` = 8, 10 s at 20 TPS and twice that under load, the far Deep empty fog meanwhile.
* Fix (`proto2_net.rs`): a player down in the Deep or falling into it (>= 1.5 blocks a tick between passes, under y 80) gets 16 columns a tick, and the far ring
  starts with the fall (`wanted_fall`), not at y -16. Numbers (client test `a_fast_fall_into_the_deep_has_the_far_deep_sooner`, view 8, 4 blocks/tick fall
  80 -> -60): ticks after the landing until 285 of 289 columns have the Deep: before 35, now 17 (view 20: ~210 -> ~105 ticks). Cost: the Deep of a
  jumper off a cliff (>= 1.5 blocks/tick under y 80) is sent in a burst and dropped again above y 16; the server reads/generates 16 Deep columns a tick
  while it lasts (the per-column cost was not measured on a loaded server: if the tick time shows it, lower `DEEP_COLUMNS_PER_TICK`).
