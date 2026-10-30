# Backports BP-7 (modern leads, `bp_leads`): choices made

Spec: PLAN.md item 23 and user answer 10 (boats keep ONE rider, the old lead knot). No decompiled 1.21.7 at hand (`reference/modern/` does not exist):
the numbers are from the plan and from my memory of `Leashable.tickLeash` (1.21.5+), all in `mc-core/src/bp_ext/leads.rs`. Code: `world/leash.rs`
(mobs + the boat half at the end), `world/boats.rs` (tick / destroy hooks), `entity_nbt.rs`, `mc-server/src/tracker.rs`, client `entity_render.rs`
(`LeashEnd`), `net_client/entities.rs`, `entity_cull.rs`; tests `world/bp7_tests.rs`, `bp_ext/leads.rs`, a client test.

- **Rope**: break at 12 (centre to centre of the two boxes; sound `bp.lead.break` at the holder, lead drops). Elastic range 6 less both widths, and the
  pull starts when the two rope ends (70 % of each body's height) are 6 apart: a force `(distance - 6)` along the rope added to the velocity every tick,
  x0.3 when the led entity already moves towards the holder. No teleport, no snap. Torque / angular momentum not ported (no sideways rope offset).
- **Mobs, modern**: inside the elastic range a led mob is NOT walked to the holder any more (1.6.4 walked from 4 blocks); it wanders as it likes but
  still inside 5 blocks of the holder (1.6.4's "go to the walk target" goal, kept). A pulled mob drops its path and its fall distance is reset to 1 (the
  yank is no fall). A sitting pet is not pulled and breaks at 12 (was 10). This is my reading of 1.21.5+; if it feels wrong the 1.6.4 walk is one branch.
- **Which mobs**: modern's list among the 1.6.4 mobs equals 1.6.4's (every animal, squid, wolf / ocelot (tame: owner only), horse not angry, iron and snow
  golem). No monster, no bat (ambient), **no villager** (`AbstractVillager.canBeLeashed` is false in modern). So no new mob; `leads::accepts_lead` + a test pin it.
- **Boats**: `BoatEntity` got the five leash fields of `LivingBase`. A lead in hand ties a boat (lead used up, creative keeps it); the holder's click frees it
  (lead drops unless creative) instead of boarding; the fence knot takes boats like mobs (within 7 blocks). Packet 39 type 1 carries the boat's network id
  (viewers get it on tracking, the client sets/clears it, a data packet keeps it); saved as a `Leash` tag like a mob's, resolved in the boat's first tick.
  A destroyed / crashed boat or a gone holder drops the lead. With the switch off a boat that still carries a lead drops it at its next tick.
- **Towing**: the rope's force goes onto the boat's velocity before its own tick; the boat's 0.35 speed cap still applies. An empty led boat gets 0.9
  horizontal drag per tick (modern's water friction; today's 0.99 would coast it past the holder). Ridden boats keep their own physics. bp_boats may replace this.
- **Shears** (new, from the plan row): shears on a led mob or boat whose holder is not the clicker cut the lead (drops, shears wear 1), except on a sheep /
  mooshroom (they get sheared as in 1.6.4). **Sounds**: `bp.lead.tied` / `untied` on tie and on the holder's / shears' release, category Friendly;
  files `sound/bp/lead/*` (manifest, fallback none, so silent without the files). Pitch 1.0 (no extra Random draw).
- **Look**: the existing rope renderer, now fed by a small `LeashEnd` (the same numbers for a mob); a boat's rope leaves its side at the top of the hull.
  Not seen in a window (no local build); knot texture unchanged.
- **Not done**: leads between two mobs (a mob as holder), minecart leads, prediction of the tie on the client (the server's packet shows it), `/summon`.
