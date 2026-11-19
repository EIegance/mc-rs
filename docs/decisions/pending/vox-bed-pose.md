# vox-bed-pose (playtest 1118)

- Server position of a sleeper is unchanged: the middle of the two bed blocks, y = bed top (9/16), yaw = bed orientation. Test per direction: `vox/bed_pose_tests.rs`.
- Cause of "floats, lies too high, not in the middle" was the client's lying transform (`vox_show::LIE_LIFT` 0.3, `LIE_SHIFT` 0.5). The model is 2 blocks long from the
  feet (the pivot) to the top of the head and its back is ~0.18 above its pivot line: now lift 0.2 (back on the mattress), shift 1.0 (centred; head on the pillow, feet at
  the foot end). A child (half scale) gets half of both.
- Picked 0.2 (not 0.18) so the head's back (0.23) sinks half a pixel into the mattress rather than the body floating.
- "Sleeping villagers can be pushed": no entity push (both push paths, `Entity::is_pushable`) and no water flow (`liquid_push_off` around the base tick) on a villager with
  `SLEEPING_NOW`; the sleeper does not push others either (`living.pushes` false while asleep); the client ignores velocity packets for a sleeper and pins its own tick
  (the server pinned the position already, but the pushed velocity was sent to clients, which moved their copy and never got a correction). Hit/damage still wakes it.
- No packet or format change, no COMPAT bump.
- integ-b22: town_bench EXPECTED_STATE hashes 2 and 3 recaptured (sleeping villagers now lie on the bed top, a position in the state hash); hash 1 (day) unchanged.
