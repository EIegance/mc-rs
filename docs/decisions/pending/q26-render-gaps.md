## D-pending: Q26 render gaps behind the C1 zoo masks (client)

**What.** The three masked port-vs-original gaps of the C1 culling scenes (`occl_zoo`, `occl_zoo2`, `occl_zoo_open`) are closed and the
`mask=` lines are gone; all three scenes are 0.000 % (also with `MCR_CLIENT_FEATURES=perf-layer`); the whole screens suite is 221/221.
The masks hid different things from the brief's list; the findings (`crates/client/src/entity_render.rs`):

1. **Dying / hurt mobs: the red overlay used brightness 1.** `LivingEntityRenderer.render` colours the overlay passes
   `glColor4f(entity.getBrightness(tickDelta), 0, 0, 0.4F)` (the brightness table at the entity's cell; `BlazeEntity` / `MagmaCubeEntity`
   answer 1), a wet wolf's shade uses the same value. The port had `bright = 1.0` everywhere, which only matches in daylight (every `ents_*`
   scene), not in the lit caves of `occl_caves` (a dying spider's red was saturated: the additive spider-eyes pass redrawn untextured
   with the overlay colour adds `255 * brightness`). Now `living_brightness` calls the `View.brightness` callback (which existed, unused).
   The sheep fur / wolf collar / armour colours stay `1.0F * dye` as in vanilla. A primed TNT (`PrimedTntRenderer`) and the item / painting
   renderers still pass 1: TNT should use `getBrightness` too (not shown by any scene: all daylight) - left, see below.
2. **An angry enderman shakes.** `EndermanRenderer.render`: `dx += random.nextGaussian() * 0.02; dz += ...` from the renderer's own
   `new Random()` (unseeded). Ported as `enderman_shake` (a thread-local `JavaRandom`, clock-seeded live). The capture pins it:
   `SceneShot.pin()` replaces `EndermanRenderer.random` with `new Random(endseed)` after every client tick (the frame read follows the last
   pin), the port reseeds in `begin()` of every frame (`endseed=<n>` in the scene; the three zoo scenes use 77). Draw order = entity order.
3. **A converting zombie shakes whatever it is.** `ZombieRenderer.applyRotation` tests `entity.isConverting()` (the data flag), not
   `isVillager()`: the port only shook zombie villagers (`zombie_shake`; `Kind::Zombie` / `ZombiePigman` now carry `converting`).
4. **Not reproduced: the standing sign at metadata 8.** `occl_f5` and `occl_chests` are 0.000 % without any mask. New scenes
   `sign_rows_a/b/c` (the 16 standing + 4 wall signs of the blocks world, seen from the front, the back and in third person at eye level)
   are 0.000 %; the sign renderer is exact, the C1 note's box must have belonged to the dying-mob / enderman gaps.
5. The dying rotation (`deathTime` roll, `getDeathMaxRotation`) was already exact (`ents_states`, the zoo corpses).

**Alternatives.** Pinning the enderman Random by reseeding every frame in the capture hook (not just after ticks): same result, more
state. Treating `bright` as a per-entity parameter of every renderer: only `LivingEntityRenderer` and `WolfRenderer` read `getBrightness`.

**Evidence.** `screens.py all`: 221/221 SCREENS OK (new goldens: occl_zoo, occl_zoo2, occl_zoo_open recaptured with `endseed`, sign_rows_a/b/c);
unit tests `entity_render::tests` (shake draws and reseed, brightness, converting angle); `remote.py clippy`: CLIPPY OK. Mutants: tests/mutants/Q26_render_gaps.py, 10 of 10 killed (oracle VM).
Left: `PrimedTntRenderer` brightness; the spawner-display and GUI callers keep brightness 1 (their `View.brightness` is the constant 1).
