## D-pending: integration-b3 gaps closed (dupefurn, cmds8, SHRT, savesoak3)

Parity lane; the four open items of `integration-b3.md`. None needed a golden capture: the existing goldens held the answers.

- **dupefurn** (`oracle_dupefurn`, un-ignored; three causes, none in the removed furnace's packets as the integration note thought):
  1. At the menu's OPEN (tick 10, before anything is broken) a burning furnace gets its cook / fuel / total fuel time twice:
     `FurnaceMenu.addListener` is `super.addListener` (contents, then the virtual `updateListeners()`, which sends every property that
     differs from the new menu's fields, all 0) followed by the three unconditional sends. The port sent only the unconditional three (it
     matched while the furnace was idle). `open_furnace` resets `furnace_props` and calls `furnace_properties(false)` before `(true)`.
  2. A container removed under an open menu: vanilla's `breakBlock` leaves the drained stacks in the block entity's array with size 0
     (not null) and the menu's slots are those objects, so the resync after a rejected click (`WindowItems`) carries them as `id damage`
     with count 0. `ghost_gone` (furnace, brewing stand, dispenser/dropper, hopper) sets the menu copy's sizes to 0 instead of emptying
     it; horse and cart menus keep `drain_gone` (not in this probe).
  3. The removed furnace / brewing stand object keeps its fields and the open menu still compares them with its copies at the viewer's
     next tick (the last TE update ran after the player's tick, so a burning furnace sends cook / fuel once more, a brewing stand its
     brew time). `World::gone_furnaces` / `gone_stands` (last 16) remember the values at removal; `furnace_properties` /
     `brewing_properties` read them when the block entity is gone.
- **cmds8** (`oracle_cmds8`, un-ignored): `mc_jvm::jdouble` ports JDK 8 `sun.misc.FloatingDecimal.BinaryToASCIIBuffer.dtoa` +
  `getChars` for `Double.toString` and `Float.toString` (the integer fast path with `insignificantDigitsForPow2`, the int / long /
  `FDBigInteger` digit loops with their `b + m > tens` vs `>=` stop tests, the tie rule, `roundup` keeping its trailing zeros,
  `estimateDecExp`); `commands::jv::double_to_string` / `float_to_string` delegate to it. The big-integer path uses exact arithmetic
  (the normalising shift of `FDBigInteger` scales everything alike). Unit tests: `2.82879384806159008E17` (the golden), `4.9E-324`, ...
  Unverified beyond the probe (written from the JDK 8 source as remembered, no JDK source on the box): the int / long paths' strict `b + m > tens` (an exact tie such as 1e23 then prints `9.999999999999999E22`), and `insignificantDigitsNumber` entries above index 8 (floats above 2^25 printed by commands: none exist).
- **SHRT** (`right_turn_reads_writes_and_places`): not a port bug. `fillWithOutline(.., true, ..)` replaces only non-air blocks and the
  test's box (Nether y 70..74) was air. The test now fills the box with netherrack first and asserts the wall opening (z 0 for the right
  turn, z 4 for the left turn at facing 1), the far wall, the roof and the inside.
- **savesoak3** (`lc`): not a port bug either. The probe's `lc` is recorded at the START of its iteration `i` (`begin` -> `cdelta` ->
  `snapshot`), i.e. after tick `i - 1`; the test compared it with the port after tick `i`. Tick 40 (+163): the second player joins in
  iteration 40, after the sample. Tick 355 (-41): `save-on` runs at the end of tick 350, 4 unload ticks (400 chunks) by the sample, 5 by
  the test's. The test now compares every `lc` with the count after the previous tick, exactly (no offset, no window).
