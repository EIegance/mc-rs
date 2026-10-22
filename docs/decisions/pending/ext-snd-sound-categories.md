## D-pending: EXT-SND sound category sliders (Options > Music & Sounds...)

**What.** Nine volume levels in the Rust client (not vanilla): Master Volume, Music, Jukebox/Note Blocks, Weather, Blocks,
Hostile Creatures, Friendly Creatures, Players, Ambient/Environment. Screen: Options > "Music & Sounds..." (the empty slot after
Touchscreen), a `RustGraphicsScreen` page (`Page::Sounds`, rows `gfx_rows::SOUNDS`; also `--open rustgfx:sounds`). Launcher:
Extensions page > "Sound volumes". Levels apply at once in game (`set_volumes` each tick -> `SoundEngine::mix_changed`).

**Storage.** `rust-graphics.txt` keys `sound_master|music|jukebox|weather|blocks|hostile|friendly|players|ambient` = 0..100
(default 100, env `MC_GFX_SOUND_<X>`). options.txt keeps only vanilla's `music:` / `sound:`, so the original client is
untouched and reads nothing new.

**Math.** gain = vanilla gain x level(category) x level(Master); 100 % is `100/100 = 1.0f32` exactly, so every gain handed to the
mixer is bit-identical to vanilla (test `at_100_percent_every_gain_is_the_vanilla_gain_bit_for_bit`). The sound log
(`Played.volume`) is untouched. A category at 0 plays nothing (after the pool pick, so the pool's random stream stays vanilla's).

**Vanilla's Sound slider is NOT mapped to Master (deviation from the brief's suggestion).** In 1.6.4 "Sound" scales effects and
records but not the background music (Sound 0 / Music 100 % plays music). Making it Master would multiply music by it and change
what the vanilla screen does. So Master is its own level (scales everything incl. music) and Sound/Music keep exact vanilla
behaviour; options.txt stays compatible.

**Mapping** (`sound_category::category_of`, first prefix wins, unknown -> Ambient; modern `SoundSource` where the name tells it):
ambient.weather.* Weather; ambient.* / fireworks.* / portal.* Ambient; step. dig. tile. fire.fire liquid.* (except swim/splash)
random.door_/chest/click/fizz/explode/glass/anvil_ Blocks; note.* records Jukebox; music Music; mob.{zombie,zombiepig,skeleton,
creeper,spider,endermen,enderdragon,ghast,blaze,slime,magmacube,silverfish,witch,wither}.* and mob.attack Hostile; all other mob.*
and minecart.* Friendly (modern NEUTRAL); damage.* fire.ignite liquid.swim/splash and the other random.* (eat, drink, burp, orb,
pop, bow, break, levelup, successful_hit, bowhit, splash) Players. Ambiguous names (1.6.4 reuses one name for several sources):
random.fuse -> Hostile (creeper; TNT shares it), random.bow -> Players (skeleton shares it).
GUI button click (`play_gui("random.click")`) has no category but Master (modern: UI sounds are Master only).

**Jukebox quirk kept.** `volumeChanged` (Music slider) still sets the record's gain to the Music slider value (paulscode quirk);
a Jukebox/Master change sets a playing record to `0.5 x Sound x level`, stops it at level 0; Music level 0 stops the music.

**Alternatives.** Sound slider as Master (rejected, above); levels in options.txt (rejected: the original would see/rewrite them);
category by call site instead of by name (rejected: a bigger change across ~100 sites, same result for 1.6.4 names).

**Evidence.** Unit tests in `sound.rs` (Spy output: gains, stops), `sound_category.rs` (mapping, math), `gfx_options_tests.rs`,
`gfx_rows.rs`, launcher sample-file tests. The visual check of the screen (`--open rustgfx:sounds`, and the Options screen with
the new button) needs the PC GPU: left for the coordinator.
