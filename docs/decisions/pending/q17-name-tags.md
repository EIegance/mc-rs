## D-pending: Q17 name tags of named mobs (the crosshair rule) and the nameless visible tag

**What.** The client drew a mob's name tag only when its "always show" flag (synced data 11) was set. A mob named with a name
tag (item: `setCustomName` only, flag stays 0) never showed one: vanilla's `MobRenderer.shouldRenderNameTag` is
`entity.shouldShowNameTag() || (entity.hasCustomName() && entity == dispatcher.targetEntity)`, `targetEntity` being
`Minecraft.targetEntity` (set by `GameRenderer.pick` for a living entity under the crosshair, nearer than the block).

**Port.**
- `crates/client/src/name_target.rs`: `GameRenderer.pick`'s entity half (entity reach 3, creative 6; block distance `var4`/`var11`,
  the `var11 == 0` quirk, the vehicle looked through, pick radius 0.1 / fireball 1.0, a non-living entity in front takes the target
  and gives None). `Game::name_target` feeds it the camera's eyes at the frame's partial tick, the lerped angles and `self.target`.
- `View.target` / `View.camera`: the tag's distance is `entity.squaredDistanceTo(dispatcher.camera)` (the camera entity's own x/y/z,
  not the interpolated eye).
- `mob_name_info`: shown = flag || (has custom name && targeted). A mob with the flag but no custom name shows `getName()` of its
  kind ("Pig": `mc_core::world::mob_display_name`); `kind_name`. Bats now get tags too (they had none).
- A sleeper's not-sneaking tag hangs 1.5 lower (`renderNameTag(entity, name, dx, dy - 1.5, dz, 64)`), `name_tag_plan`.
- Client data: `kv_of` keeps data 11 without a name (true only for 1, was `!= 0`), a wither / dragon rebuilt in place takes 10 / 11.
- Scenes `nametag_mob_look`, `nametag_mob_always`, `nametag_mob_unnamed`, `nametag_player`: 0.000 % against the original (the
  scene capture goes through the real `GameRenderer.pick`). `SceneKinds.java`: `cnamevisible` alone is honoured.

**Why this was the bug.** Packets (40 / 24) and the data merge were fine (tests `net_client::name_tag_tests`); the missing piece was
the crosshair condition.

**Alternatives.** Reusing `pick_remote_entity` (used by attack / interact, per-tick, fixed 0.1 radius, no `var11` rules): kept as is;
the render path has its own partial-tick ray. Not done: see below.

**Open (not ported).**
- `PlayerRenderer`'s scoreboard line under the name (display slot 2): the client has no scoreboard.
- `isInvisibleTo(player)` for a player invisible but on the viewer's team (`showFriendlyInvisibles`): teams are not on the client.
- The ender dragon's renderer returns before the tag (a named dragon shows none); the horse GUI model does not know
  `Minecraft.targetEntity` (a horse looked at when its screen opens would show its name behind the screen in vanilla).

**Evidence.** `testpar -p client -p mc-core -p mc-server`: 1068 passed (GCP); client tests `name_target` (9), `entity_render` name tests (5), `net_client::name_tag_tests` (4); `SCREENS OK 5/5` (4 new scenes + ents_names, 0.000 %); clippy OK. Mutants (`tests/mutants/q17_name_tags.py`, 16, GCP `-n 1`, `-k name`): 16 KILLED. `Game::name_target` / the `show` gate in `render_living` are covered by the GPU scenes only.
