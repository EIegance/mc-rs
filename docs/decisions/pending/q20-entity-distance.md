## D-pending: Q20 entity render distance like vanilla, plus a launcher factor (extension)

**What.** Playtest 3: mobs and entities drew much farther than in vanilla. The Rust client did no culling at all in
`render_entities` (everything the server or world held was drawn; only the F3 count used a rule). Now
`crates/client/src/entity_cull.rs` ports `WorldRenderer.renderEntities`' per-entity test: `shouldRender(cameraPos)` and
`(ignoreCameraFrustum || culler.isVisible(shape) || rider == camera player)`, else a leashed mob whose holder is in view, then
`isChunkLoaded`. Per kind (`Entity.shouldRender` and its overrides): default `avgSide * 64 * viewDistanceScaling`; remote players
and arrows scaling 10; projectiles / thrown / ender eye / bobber `avgSide * 4 * 64`; fireworks 4096; leash knot 1024; item frame
`16 * 64`; painting, items (16 blocks), xp orbs, minecarts, boats, mobs: the default. `ignoreCameraFrustum`: bobber, dragon.
Block entities: `getSquaredViewDistance` 4096, **beacon 65536** (the old code used 4096 for the beacon too: fixed).

**Extension (not vanilla).** `--entity-distance <factor>` / `MC_ENTITY_DISTANCE` (flag wins), clamped 1..4, default 1 =
vanilla exactly (a factor of 1.0 multiplies every radius by 1.0). The factor scales every limit's radius, block entities included.
Launcher: Settings `entity_distance_percent` (100..=400, default 100), a slider "Entity render distance" for the Rust build, always
passed as flag and variable (so the launcher's own environment never leaks into an instance).

**Why a factor and not "unlimited".** The old behaviour had no limit beyond what the server tracks (80 blocks for mobs, 64 for
items); a 4x ceiling covers it for items (64) and pigs (230) without an unbounded setting.

**Alternatives.** Scaling only `viewDistanceScaling` (leaves the fixed 1024 / 4096 kinds unchanged); rejected: the knot, firework
and block entities would not follow the slider.

**Evidence.** Unit tests `entity_cull::tests` (14: per kind just inside/outside for pig, item, arrow, painting, item frame, knot,
minecart, boat, player local/remote, projectiles, chest/beacon block entities, the factor scaling and parse, frustum/chunk/rider/
leash rules), launcher tests (flag + env plumbing, settings round trip, factor text). GPU scene `ents_far` (item / chicken / pig /
cow / zombie / minecart / arrow / ghast at 10..108 blocks): 0.000 % against the original at the default, 0.022 % with
`MC_ENTITY_DISTANCE=4`; the 33 existing entity/chest scenes stay 0.000 %. The scene world `ents_far` is registered in
`build_world.py` after the `WORLDS` dict (a separate line).
