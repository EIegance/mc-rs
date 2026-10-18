## D-pending: P6-small - client minecart loudness (pan law), flame arrows, client primed TNT, Ctrl sprint while flying

**What.** Four Rust-client bugs of playtest 6.
- **P6-1 minecart too loud.** Every link of the chain was compared with the jar: `MinecartSoundInstance.tick` (already a line-by-line port: volumes
  0.7 * clamp(2 * v / 4) outside, 0.75 * v / 4 inside, pitch +0.0025 a tick from 0, the same-tick `playing()` lag), `SoundEngine.play(entity)`
  (range 16, `newSource` attenuation model 2, volume capped at 1), and paulscode / LWJGL OpenAL from `javap -c` of the jars in `libraries/`
  (`SourceLWJGLOpenAL.calculateGain`: model 2 = `1 - distance / distOrRoll` clamped, AL_ROLLOFF_FACTOR 0, AL_GAIN = gain * sourceVolume
  set by `positionChanged`, which every `setVolume` / `setPosition` / listener move calls; `Library.setPitch` clamps to 0.5..2). All of that
  was already right. The only deviation found is in the mixer after it: positioned sounds were panned with `cos/sin * sqrt(2)` (centre 1.0
  a side, hard side 1.41) where OpenAL Soft's constant-power law gives 0.707 at the centre and 1.0 at the side, i.e. every positioned sound
  was sqrt(2) (3 dB) too loud, and a stereo buffer (`minecart.inside`) was collapsed to mono and panned although OpenAL does not position a
  stereo buffer. Fixed both (`sound_mixer.rs`). **Unverified by ear** (no audio oracle exists): if the minecart still feels louder than the
  original, the next suspects are OpenAL Soft's stereo panning of off-axis sources and the device's output gain.
- **P6-4 flame arrow.** On a client `Entity.baseTick` zeroes `onFireTimer` and never writes the flag; `isOnFire` is the synced flag (data 0
  bit 0). Our `merge` ignored data 0 for the client-ticked projectiles and `thrown_base_tick` (shared by arrows and throwables) rewrote the
  flag from the timer every tick. Now: the flag is taken from the data packet and a client tick (`remote_mob_move`) leaves it alone.
- **P6-5 primed TNT.** The client had no `PrimedTntEntity.tick`: it moved on position packets only (every 10 ticks). Added
  `World::client_tnt_tick` (gravity 0.04, move, drag 0.98, ground 0.7 / -0.5, `fuseTimer-- <= 0` removes it with no explosion, else a `smoke`
  puff 0.5 up) and the add-packet constructor state (`new PrimedTntEntity(world, x, y, z, null)`: fuse 80, own Random, sideways push from
  `Math.random`). A data packet no longer rebuilds it from a scene line (that reset the fuse to the scene default 40). Also found by the new
  scene `arrow_fire`: `PrimedTntEntity.getShadowHeightOffset()` is 0, ours was height / 2 (shadow drawn at the wrong height).
- **P6-8 Ctrl sprint flying.** Vanilla's double tap needs `onGround` (`InputClientPlayerEntity.mobTick`), so it does NOT start a sprint in
  the air in 1.6.4 (a sprint begun on the ground carries into the flight). The Ctrl sprint is the project's own extension, so it now also
  starts while `abilities.flying`; the double tap is unchanged (a test pins that it does nothing in the air).

**Why / alternatives.** Rejected: leaving the mixer (the 3 dB is measurable, the cart chain is proven equal); a Ctrl sprint in any airborne
state (a jump or fall stays like the double tap).

**Evidence.** client tests `a_flame_arrow_burns_by_the_synced_flag_all_through_its_flight`, `a_primed_tnt_falls_and_smokes_on_the_client_tick`,
`ctrl_sprint_starts_...` (flying cases), mixer tests; scene `arrow_fire` 0.000 % against the original client (arrows with `onfire`, two TNTs);
all 238 scenes 0.000 %; mutants `tests/mutants/p6_small.py`.
