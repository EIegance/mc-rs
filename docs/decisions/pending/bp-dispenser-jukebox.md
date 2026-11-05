## D-pending: Backport - dispensers put discs in jukeboxes (`bp_dispenser_jukebox`)

- Setting: `bp_dispenser_jukebox`, "Dispenser Jukebox", Backports > Gameplay, default on (needs the `backports` master switch), server key
  `bp-dispenser-jukebox`. Server-only: no `MCRS|Ext` flag bit, no wire change, no COMPAT bump (event 1005 already carries any disc id).
- Rule (user: "any disc incl. custom ones", modern): a dispenser facing a jukebox (block 84) with a record (2256..=2267 or Custom Disc 2402) in the
  picked slot inserts ONE disc through `World::jukebox_insert(x, y, z, &stack)` (the player's own path, refactored out of `music_disc_use_on`;
  event 1005 with the disc id, metadata 1, comparator via `jukebox_signal`), then the dispenser's click (1000) and smoke (2000).
- Decision: a FULL jukebox (or no jukebox, or another facing) leaves the normal dispense behaviour: the disc is shot out as an item. Modern's
  failing-behaviour fallback is the default dispense; nothing was ruled otherwise.
- Not done: hoppers taking discs out of a jukebox (optional in the brief; the 1.6.4 jukebox is not an inventory).
- Tests: `crates/mc-core/src/world/bp_dispenser_jukebox_tests.rs`.
