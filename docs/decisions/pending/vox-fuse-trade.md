# VOX-FUSE-TRADE (2026-11-23): a lit fuse beats the trade / look-at-customer goals

Question from the stopped branch vox-combat-mustfix: a target-less guard with a customer (look-at-customer goal running, no schedule pick) next to a lit creeper.
- Guards: main (vox-fight-polish #4) was already correct. `mobs.rs` runs `vox_fuse_step_out` for a guard with no target whenever no `VoxSchedule` goal runs;
  `LookAtEntity(Customer)` only controls the look, `StopFollowingCustomer` clears the path once at its start. Scenes ported/adapted as
  `vox/fuse_trade_tests.rs` (far customer, customer beside the guard): both pass on main without a code change.
- Ordinary villagers: NOT correct on main. `StopFollowingCustomer` (priority 1, move+jump) blocked the hiss-flee `FleeZombie` (same priority, move), so a villager
  in a trade stood in the blast (test: stayed at 3.0 blocks). Fix (`villagers.rs`, overhaul only): the trade stop does not start / continue while a hissing or
  villager-hunting creeper is within the flee range (8). The flee then starts as for any villager; the trade ends as when the customer walks away
  (`customer = None`). Vanilla (overhaul off) untouched.
- Decision: no new flee behaviour; only the pin is removed. The range is the flee goal's own 8 blocks (a lit fuse blast is 3, powered 6).
