# Mob caps and the monster spawn light limit (server extensions)

Extensions of this port's server (not vanilla 1.6.4). Every key is in `server.properties`, read only when the file has it, never
written back, and equal to vanilla when absent. Server Manager: Properties tab and Extensions tab. All need a server restart.
Vanilla clients keep working; vanilla 1.6.4 servers ignore the keys.

## `monster-spawn-max-light` (block-light limit)

| Key | Range | Default | Meaning |
|---|---|---|---|
| `monster-spawn-max-light` | 0..15 | 7 | Hostile mobs spawn only where the **block** light (torches, lava, glowstone; the sky excluded) is at most this. |

Vanilla's rule is kept untouched: the sky light against `nextInt(32)`, then the combined, sky-darkened brightness against
`nextInt(8)`, with exactly vanilla's random draws. The limit is an extra condition on the block light alone, the way 1.18+ separates
the two. So `0` keeps every lit area (any torch, lava, glowstone) free of spawns, while the night surface (sky brightness 4) still
spawns under vanilla's rule. Vanilla's rule already implies a block light of at most 7, so 7 and above change nothing. Before
2026-10-25 the limit capped the combined brightness and stopped all surface spawning at night. The swamp slimes' light check
follows the same limit. Mobs with no light check in vanilla (ghast, blaze, zombie pigman, magma cube, silverfish) are not affected.

## Mob caps

`NaturalSpawner.tick` counts the (non-persistent) mobs of a category in the whole world and spawns nothing in it while
`count > cap * chunks / 256` (integer division). `chunks` is the spawner's chunk map: 289 (17 x 17) for one player at the default
simulation distance, so vanilla's 70 monsters allow 79 per player area. The count is taken once per pass, so a pass can overshoot
by a few groups (vanilla).

| Key | Range | Default | Category |
|---|---|---|---|
| `mob-cap-monsters` | 0..1000 | 70 | hostile mobs |
| `mob-cap-animals` | 0..1000 | 10 | passive animals (pigs, cows, sheep, chickens, wolves, horses, ocelots) |
| `mob-cap-ambient` | 0..1000 | 15 | bats |
| `mob-cap-water` | 0..1000 | 5 | squid |

Units: mobs per 17 x 17 chunk player area (scaled by the number of chunks in the spawner's map, as vanilla). A cap of `0` switches that
category off (vanilla's own comparison would still let the first group through). The defaults are vanilla; the oracle tests of natural
spawning run through the same code with them.

## Split monster cap (default off)

| Key | Range | Default | Meaning |
|---|---|---|---|
| `mob-cap-split-monsters` | true/false | false | Replace the single monster cap by two pools. |
| `mob-cap-monsters-surface` | 0..1000 | 70 | Cap of the pool of monsters that can see the sky. |
| `mob-cap-monsters-underground` | 0..1000 | 70 | Cap of the pool of monsters under blocks. |

With the split on, `mob-cap-monsters` is not used. A monster belongs to the surface pool when `World.canBlockSeeTheSky` is true at
its feet block (`floor(x), floor(y), floor(z)`: nothing above it in the column's height map), else to the underground pool; the Nether
and the End use the same test (a bedrock ceiling puts the Nether underground). The test is one height-map lookup per monster and
per spawn spot, only while the split is on. A spawn spot is judged by the same test at its own position: when the surface pool is
full only open-sky spots are refused, when the underground pool is full only covered spots; both full skips the category. A refused
spot costs no random draw beyond what vanilla already made for the spot.

Example for dangerous caves and fast farms: `mob-cap-split-monsters=true`, `mob-cap-monsters-surface=40`,
`mob-cap-monsters-underground=140`.

## The Deep cap (DEEP-CAP, default on; acts only in a world whose bounds reach below y 0)

| Key | Range | Default | Meaning |
|---|---|---|---|
| `deep-mob-cap` | true/false | true | A third spawn region: the Deep (y < 0) apart from everything above. |
| `mob-cap-deep-monsters` / `-animals` / `-ambient` / `-water` | 0..1000 | 70 / 10 / 15 / 5 | The Deep's cap per category. |

The spawner's chunk map is vanilla's. A chunk is eligible for the part above the Deep (the core band's random spot and the high band) when a
player standing above the Deep (feet y >= 0) is within range, and for the Deep (the deep band's attempt) when a player in the Deep (feet y < 0)
is. A chunk near both kinds of players does both. Mobs are counted by where they stand (feet y < 0 is the Deep), and each region's cap is scaled by
the chunks of its own players: `count > cap * chunks / 256`. With only players above the Deep there are no attempts in it; with only players in the
Deep none above. The sky split (`mob-cap-split-monsters`) applies to the part above the Deep only, the Deep's monsters are one pool under
`mob-cap-deep-monsters`. Off, or a world without a Deep: the single pool and the deep band attempts for every player, as before.

Tests: `crates/mc-core/tests/mob_caps.rs` (cap math, caps 0 / low, the pools), `crates/mc-core/tests/monster_spawn_light.rs`
(night surface, torches, draws), `crates/mc-server/src/settings.rs` (key reading and clamping), `crates/mc-core/src/world/spawner.rs`
(`deep_cap_tests`: the Deep cap).

## Light overlay default (user decision 2026-11-27)

The light overlay (`light_overlay`, `light_overlay_red`, `light_overlay_source`) keeps its defaults: red at light 0 only, source Block.
The user: "users can use the slider to set the light level higher if a server is that way" (the slider goes to 7, 1.6.4's own spawn limit,
`monster-spawn-max-light`). No default change; the hint ("0 is the modern spawn rule, 7 is 1.6.4's") stays as it is.
