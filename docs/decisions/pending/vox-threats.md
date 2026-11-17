# vox-threats: stage 2 decisions (2026-11-17)

- **One alarm rule.** `events.rs` `vox_alarm_look` no longer starts an alarm (nor picks the "nearest awake adult" ringer). It keeps a ringing alarm
  up while monsters are inside and tells the threats a monster was seen. A new alarm comes only from the Consul (he saw a monster within 10 or
  a guard fetched him) or a player's ring. This applies to ordinary night monsters too (user: "only the Consul rings, and the player").
- **Steering threat mobs:** a threat mob is spawned with its goals and targets stripped to `Swim` (the muster stands, the horde walks where the
  threat sends it with `nav_move_to`), and gets a fresh vanilla set of its kind back (`new_animal`'s selectors) when it is inside, at a gap, or
  the entry is open. Sappers are never released: their fuse is lit by setting `creeper_dir = 1` (no ignite goal turns it down again). Saved
  mobs come back as ordinary monsters after a reload; the strike is set up again from the record.
- **The assessment is stored** on the threat record (`Assault`, saved): judged at the roll (with the last measured walls) and once more at the
  muster of a loaded village; the off-screen fight reads the stored one.
- **`PHASE_REPAIR = 18`** (class 4, work) for the mason's repair walk and pose; it comes before the mason's own work in the work window.
- **No chunk-load hook:** off-screen results and credited repairs are applied by the 20-tick step once the centre chunk is loaded (every 200
  ticks per village while something is pending).
- **Player edits:** every block write into a ledger cell (the POI block-write hook) deletes the entry when somebody else's block now stands there.
- **`Threat` save array version 2** (version 1 was never shipped: it reads as "no threat").
