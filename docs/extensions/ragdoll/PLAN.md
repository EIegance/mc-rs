# RAGDOLL: physics bodies for deaths, and the collapse key (QUEUE row RAGDOLL)

User roadmap 2026-11-03: "ragdoll key easter egg: the player collapses into a physics ragdoll". This plan covers that key and the
bigger half that makes it worth building: mob and player deaths that fall as physical bodies instead of vanilla's tip-over
(`LivingEntityRenderer` rolls the whole model 90 degrees about Z in 20 ticks). Client-side visual: no gameplay change, nothing the
server decides except the relay of the collapse key. With every switch off the client draws and ticks exactly as today.

## 1. What the player sees

- **Death ragdoll (`ragdoll`).** When a mob or player dies, its model's boxes (head, body, arms, legs, ...) become rigid bodies held
  together at the model's own pivots. They keep the pose and speed of the moment of death (a zombie hit mid-stride falls mid-stride, a
  knock-back throws it), fall, tumble, hit blocks (stairs, slabs, fences, walls, ledges) and settle. The red hurt tint, the 20 `explode`
  puffs and the removal keep vanilla timing by default (1 s), the puffs rise where the body lies, not where it stood.
- **Linger (`ragdoll_linger`).** Optional: the body stays N seconds after the vanilla removal, then sinks and fades into the puffs.
- **Collapse key (`key.ragdoll`, easter egg).** Press it: your player goes limp and collapses on the spot; the view swings to a third
  person camera looking at your body (orbit-camera controls). Press it again, or press a movement key, to get up. Other players with
  our client see you collapse (through the server relay); a vanilla client sees a player standing still.
- **Everything else is vanilla.** Hitboxes, drops, XP, death messages, the death screen and the own first-person death roll are untouched.

## 2. Ideas taken from mods (ideas only, no code)

As far as their public descriptions go (not verified against their code):
- **Physics Mod (Haubna)**: model cuboids become rigid bodies joined at their pivots, collide with block shapes, with a cap on live
  ragdolls and a lifetime; the costly part is the solver when many bodies pile up. Takeaways: per-part rigid bodies from the existing
  model, a hard cap, sleeping bodies, block-shape collisions.
- **Better Animations Collection / Fresh Animations (EMF)**: procedural death poses without physics. Takeaway: our fallback for models we
  do not rig (squid, ghast, dragon) stays the vanilla roll, and a single tumbling box is a cheap middle ground.
- **Corpse-style mods**: keep the body around for a while. Takeaway: `ragdoll_linger`.
- Literature for the solver: Jakobsen, "Advanced Character Physics" (Verlet + constraints, GDC 2001); Mueller et al., "Meshless
  deformations based on shape matching" (2005) and "Detailed rigid body simulation with XPBD" (2020); Mueller et al., "A robust method
  to extract the rotational part of deformations" (2016).

## 3. Design

### 3.1 The trick: a pose override, not a new renderer
`entity_render.rs::render_living_with` already draws every model part with its pivot (`Part.x/y/z`) and its rotations Z, Y, X
(`PartDraw::render`), after the root transform (translate to the entity, `rotate(180 - bodyYaw, Y)`, the death roll, `scale(-1,-1,1)`,
`applyScale`, the lift). The ragdoll does not draw anything itself: after the model's `setup(anim)` it **overwrites each top-level part's
pivot and rotation** with the values that put the part where the physics says, expressed in the model space of a frozen root. Then the
normal draw runs: textures, the hurt overlay, armor (the armor model gets the same override), held items and head items (vanilla draws
them through `arm.postRender` / `head.postRender`, so they follow the overridden part), stuck arrows, spider / enderman eyes, the creeper
charge, sheep fur. Child parts (horse, dragon) follow their overridden parent.

Consequences:
- **No render code per renderer**: it works through the same calls on OpenGL and on Vulkan (`emu` + N1 instanced parts). GPU cost = the
  same boxes the living mob drew: zero extra on weak iGPUs (see decision D4 on the Vulkan-only rule).
- Root frozen at death: translate to the corpse anchor (the torso's centre each tick, so the light, shadow, frustum and occlusion use
  where the body is), `rotate(180 - deathBodyYaw)`, no death roll, same flip / scale / lift. Model space = inverse(root) * world.
- Part rotation back to Euler: R = Rz * Ry * Rx (the `glRotatef` order of `ModelPart.render`), extracted from the part's world matrix in
  model space. Near |ry| = 90 degrees the extraction is ill-conditioned but still exact for drawing (choose rz = 0 at the singularity).
- The cape (`PlayerRenderer` draws it in root space with its own swing) does not follow the body part: in ragdoll mode it is drawn in the
  body part's frame (slice 3) or hidden (slice 1-2).

### 3.2 The physics: position-based rigid parts (CPU)
Per corpse, a `Body` of up to 12 parts. Each part = the 8 corners of its main box as particles (equal mass; a part with several boxes
uses the bounding box of its boxes; the box size comes from `mc_model::CuboidBox` and the part's scale). One step:

1. Integrate (Verlet): `x' = x + (x - x_prev) * damping + g * dt^2`, g = 0.08 blocks/tick^2 like entities (vanilla living gravity) times
   `ragdoll_gravity`(fixed 1.0 in v1), air damping 0.98 per tick.
2. Iterate N times:
   - **Shape matching** per part: best-fit rotation of the rest corners onto the current ones (polar decomposition by the iterative
     quaternion method of Mueller 2016, warm-started from the last rotation: 2-3 iterations), then move the corners onto the rigid fit.
     This keeps boxes rigid without solving rigid-body dynamics.
   - **Joints**: each joint is the child part's pivot (the model's `Part.x/y/z`, the point the limb rotates about) stored in both parts'
     rest frames. The two anchor points are pulled together, each part translated by its share (inverse-mass weighted). Rigid fit next
     iteration turns the translation into rotation.
   - **Limits** (cone + twist, per joint, from the rig table): head within 50 degrees of the torso axis, arms 150, legs 110 forward /
     30 sideways, tail and wolf neck loose. Applied as a correction of the child's far point toward the cone.
   - **Blocks**: every particle against the block collision boxes gathered once per tick (`World::get_block_collisions` over the body's
     bounds grown by its speed, public in mc-core `world/entities.rs`): a particle inside a box is pushed out along the smallest
     penetration, and its tangential move this step is scaled by `1 - friction` (0.6 for most blocks; ice and packed ice 0.02, slime not
     in 1.6.4). Liquids: a part whose centre is in water / lava gets buoyancy (g * -0.5) and drag 0.8 (slice 3).
3. Sleep: when every particle moved less than 0.002 blocks for 10 ticks, the body sleeps (no step) until a block under it changes (the
   box list is re-gathered every 20 ticks while asleep and compared).

Rate: 3 substeps per client tick (60 Hz), 4 iterations each. Rendering lerps each part between the last two ticks' frames by the partial
tick (position lerp, rotation slerp), so frame rate does not matter. Not deterministic across clients: nothing depends on it.

Cost (estimate, to confirm with a bench in slice 1): humanoid 6 parts = 48 particles; per substep 48 integrations, 6 polar fits, 5 joints,
48 x ~15 boxes; about 20-40 us per awake body per tick on a laptop CPU, 0 for a sleeping one. Cap `ragdoll_max` (default 16): past it the
oldest awake body is put to sleep early, and a new death past the cap of live bodies uses the vanilla roll. Worst case (16 awake) ~0.6 ms
per 50 ms tick on the main thread. No GPU work, no new buffers.

### 3.3 Rigs (which models, which parts)
`ragdoll/rig.rs` has one row per model: its top-level parts in the order of `mc_model::pose::model_for_base` (documented there), the root
part (the torso), the joints (child, parent) and their limits, and a mass per part (torso heavy, head / limbs light).

| Model | Parts (order) | Slice |
|---|---|---|
| Humanoid: player, zombie, pigman, zombie villager, skeleton, wither skeleton, enderman (long limbs) | head, body, r arm, l arm, r leg, l leg (+ hat follows head) | 1 |
| Quadruped: pig, cow, mooshroom, sheep (+ fur model same override) | head, body, 4 legs | 2 |
| Creeper, wolf (+ tail, neck), ocelot / cat, chicken (+ beak, waddle on head, wings on body), villager / witch (arms one part), spider, cave spider (8 legs) | as the models | 2 |
| Iron golem, snow golem, horse family (children follow), blaze (rods), silverfish, bat | later, by the user's call | 4 |
| One-box tumble: slime, magma cube | the model as one rigid box (a body of one part) | 2 |
| Vanilla roll kept: squid, ghast, ender dragon (own death animation), wither, giant | - | - |

A model without a rig row, or a corpse whose pose was never captured, takes the vanilla roll: nothing breaks.

### 3.4 Life cycle and hooks
1. **Death** (`net_client/entities.rs`, the client tick at `l.health <= 0.0 && l.death_ticks < 20`): when `death_ticks` becomes 1 and the
   option is on and a rig exists, `ragdoll::Corpses::start(id, kind, velocity)` registers a pending corpse. Velocity = the entity's motion
   over the last tick (`x - last_x`), plus the knock-back the server sent (packet 28 on the hurt tick) already in it.
2. **Capture** (render side): the next time `render_living_with` draws that entity, it has the model posed by `setup(anim)` (walk swing,
   attack, sneak, head turn): it computes each top-level part's world frame (the same matrices as `mc_model::mesh::flatten`, made public as
   `mc_model::mesh::part_frames(parts, scale) -> Vec<Frame>`) and hands them to `Corpses::capture(id, frames)`. A corpse not drawn in its
   first 2 ticks (culled, behind the camera) is captured from the neutral pose (`model_for_base`) facing its body yaw.
3. **Tick** (`game/remote.rs::tick_remote`, in the world-tick block after `entities.tick`): `Corpses::tick(world)` steps awake bodies and
   ages them. Seeded `JavaRandom` per corpse (seed = entity id ^ world time) for the small spin it gets at start: **never the entity's own
   `random`** (the 20 death puffs draw from it; their count and order stay vanilla).
4. **Puffs** (tick 20): `death_puffs(pos, ...)` gets the corpse's anchor instead of the entity position when a corpse exists (same draws).
5. **Removal**: with `ragdoll_linger` = vanilla the corpse ends with the entity (status-3 entity removed at 20, or packet 29). With a
   linger time the corpse detaches: it keeps a clone of the `Entity` (as `game/pickup.rs` keeps one to draw) and is drawn by the entity pass
   after the table's entities (`game.rs` ~4376 `draw` closure, main thread only), culled by the frustum; the last 20 ticks it sinks 0.5
   blocks and the puffs come at the end. A dimension change or disconnect clears all corpses.
6. **Parallel entity recording** (`entity_par`): the override is read from an `Arc<HashMap<i32, PartPoses>>` snapshot the main thread
   publishes once per frame (`ragdoll::publish_frame(partial)`), so side threads can draw ragdolled entities too. Detached corpses draw on
   the main thread.

### 3.5 The collapse key (easter egg)
- Key binding `key.ragdoll`, `KEY_INDEX = 22` (21 is the inventory-sort deposit key; check `options.rs` key list when building). Default
  per D3.
- Press: the own player goes limp. Client: movement, jump, attack, use and hand are blocked (as `orbit` blocks them in `tick_remote`), the
  body keeps its physics (gravity, knock-back); a corpse-like `Body` is built for the own player and drawn in third person; the camera is
  the orbit camera (`game/orbit.rs`, `orbit_cam.rs`) aimed at the body's torso, mouse orbits, wheel zooms. Press again or press a movement
  key: get up (the body blends from the ragdoll frames back to the animated pose over 6 ticks).
- The own player is never a ragdoll in first person: the view is forced to the orbit view while collapsed.
- Relay: `MCRS|Ragdoll` (new `crates/mc-net/src/ragdoll_channel.rs`): client -> server `Collapse { on: bool, seed: u32 }`; server ->
  viewers `Collapse { entity: i32, on: bool, seed: u32 }`. Server side (`crates/mc-server/src/ragdoll_net.rs`, the relay pattern of
  `skin_share.rs`, registered like `ext_net.rs` channels): forwards to the players that track the sender (`tracker.rs`), and to a player
  who starts tracking a collapsed player (so a late viewer sees the body); rate limit 4 messages / s per player; dropped while the server
  switch is off. The flag ends on death, respawn, dimension change, disconnect. Remote viewers build the body from the player's pose at
  that moment and anchor it softly: if the player entity moves more than 2 blocks from the body (pushed, teleported), the body is moved
  by the same offset.
- Spectators (game mode 3) cannot collapse (they are invisible).

### 3.6 Settings (registry rows in `crates/mc-settings/src/registry.rs`)

| key | page | kind | default | notes |
|---|---|---|---|---|
| `ragdoll` | new page "Ragdolls" (Graphics > Animations) | toggle, Live | user (D1) | death ragdolls; off = vanilla roll, byte for byte |
| `ragdoll_max` | Ragdolls | slider 1..64, Live | 16 | live bodies cap; `.cost(C::LowCost)` |
| `ragdoll_linger` | Ragdolls | choice vanilla / 5 s / 15 s / 30 s, Live | vanilla (D2) | |
| `ragdoll_players` | Ragdolls | toggle, Live | on | also for players (some find it grim) |
| `ragdoll_key` | World Rules | toggle, NextWorld, `.integrated("ragdoll-key")` | on (D3) | server relay + SP switch (rule: every server extension has one) |
| `key.ragdoll` | Controls | key binding | D3 | |

Env: `MC_RAGDOLL`, `MC_RAGDOLL_MAX`. Hints read like vanilla ("Dead mobs fall as loose bodies instead of tipping over.").

## 4. Files

New:
- `crates/client/src/ragdoll/mod.rs`: `Corpses` (table by entity id, start / capture / tick / publish_frame / clear), settings view.
- `crates/client/src/ragdoll/sim.rs`: `Body`, `PartSim`, `Joint`, the step (integrate, shape match, joints, limits, blocks, sleep). Pure,
  no GL; takes a `FnMut(&Aabb) -> Vec<Aabb>` for block boxes so tests run without a world.
- `crates/client/src/ragdoll/rig.rs`: the rig table (3.3) and `trait RigParts { fn parts_mut(&mut self) -> Vec<&mut Part>; }` for
  `entity_model.rs` `Humanoid`, `Quadruped`, `Chicken`, `Creeper`, `Spider`, `Slime`, and `animal_models.rs` / `mob_models.rs` models.
- `crates/client/src/ragdoll/pose.rs`: world frame <-> model-space pivot + Euler ZYX; frozen root.
- `crates/client/src/ragdoll/collapse.rs`: the key, input block, camera hand-off, `MCRS|Ragdoll` client side.
- `crates/client/src/ragdoll/tests.rs`.
- `crates/mc-net/src/ragdoll_channel.rs`, `crates/mc-server/src/ragdoll_net.rs`.

Changed:
- `crates/mc-model/src/mesh.rs`: `Aff` public as `Frame`; `pub fn part_frames(parts: &[Part], scale: f32) -> Vec<Frame>` (top-level
  parts, same matrices as `flatten`). World Studio unaffected.
- `crates/client/src/entity_render.rs` `render_living_with` (~line 1994): look up the override by `network_id`; root without the death roll;
  after `setup(a)` apply the override to the model and its armor / fur models; capture hook.
- `crates/client/src/net_client/entities.rs` (~line 1758): corpse start at `death_ticks == 1`; puff position at 20; detach on removal.
- `crates/client/src/game/remote.rs` `tick_remote`: `Corpses::tick` after the entities' tick; collapse input block next to the `orbit` one.
- `crates/client/src/game.rs` entity pass (~4376): draw detached corpses; publish the frame's poses before the pass.
- `crates/client/src/options.rs` (key 22), `crates/mc-settings/src/registry.rs` (rows), `crates/mc-server` channel registration.

## 5. Slices (each lands with its own tests; `preland.py --quick`)

| # | Slice | Size | Tests |
|---|---|---|---|
| RD-1 | Solver + humanoid rig + death ragdolls for humanoids (players, zombies, skeletons, endermen), vanilla timing, behind `ragdoll` (off in code until D1) | M | sim: a box dropped on a floor rests on it (penetration < 0.01) and sleeps within 60 ticks; box sizes stay within 1 %; joints gap < 0.01 after settling; limits hold; a body on a stair edge slides off; pose round trip: frames captured from a posed `Humanoid` and turned back into overrides give the same `flatten` vertices (max error 1e-4); option off: entity tick, death puffs (same Random draws) and the drawn GL call list unchanged (dry draw compare); bench test prints us / body / tick |
| RD-2 | Quadrupeds, creeper, wolf, ocelot, chicken, villager / witch, spiders, slime tumble; armor / fur / held-item overrides | M | per rig: capture round trip, settles on a floor without exploding (energy decays), every rig's joints within limits |
| RD-3 | Linger + detached corpses, sink and fade, puffs at the end; cape in body frame; water buoyancy / lava | S-M | a corpse outlives packet 29 with linger, ends at its time, clears on dimension change; cap enforcement (oldest sleeps, new deaths past cap use the roll) |
| RD-4 | Collapse key: input block, orbit camera on the body, get-up blend; `MCRS|Ragdoll` relay with SP switch | M | channel codec round trip; integrated two-client test: A collapses, B gets `Collapse{A}`; late tracker gets it; switch off = nothing sent or relayed; rate limit |
| RD-5 | (optional, user) more rigs: golems, horses, blaze, bat; ragdoll on the own first-person death (camera on the head) | S-M | rig round trips |

Screenshot check for the user (no gate): `screens.py` scene with 6 dead mobs on stairs / slabs / a fence, ragdoll on vs off.

## 6. Risks

- **Pose extraction errors**: a wrong frame order shows limbs swapped or mirrored (models are drawn flipped by `scale(-1,-1,1)`). The round
  trip test against `flatten` catches it per rig.
- **Exploding bodies**: deep initial penetration (a mob dying inside a block corner, in a 1-block tunnel) can push particles violently.
  Clamp the per-step correction to 0.2 blocks and the speed to 1 block / tick; if a body still diverges (NaN, energy up 10 ticks), it
  falls back to the vanilla roll.
- **Death in odd states**: riding (the body starts unmounted), sleeping players, invisible mobs (no body), baby mobs (scaled rig: the
  baby head scale of `QuadrupedModel` is a separate draw; capture must use the same scale), a converting zombie's shake (ignored).
- **Thread-safety with `entity_par`**: the per-frame snapshot must be published before the pass starts; a missing entry = vanilla draw.
- **Light / culling at the anchor**: the root follows the torso, so a body that slides away is lit and culled correctly; parts far from
  the anchor (a long-fallen enderman) can pop at the frustum edge: grow the corpse's culling box by 1 block.
- **Parity tests**: everything is behind `ragdoll`; the screenshot oracle and goldens run with it off.

## 7. Open user decisions (recommendation first)

- **D1 Death ragdolls default**: (a) **on** (recommended: the visual payoff is the point; cost is CPU-only and capped) / (b) off.
- **D2 How long a body stays**: (a) **vanilla 1 s, then the puffs** (recommended: the drops and XP appear where they always do; no clutter)
  / (b) 5 s / (c) 15-30 s.
- **D3 Collapse key**: default binding (a) **unbound** (recommended: an easter egg nobody triggers by accident mid-fight; set it in
  Controls) / (b) bound to K. Server relay switch `ragdoll-key` default (a) **on** / (b) off.
- **D4 Renderer**: (a) **both renderers** (recommended: the feature adds no rendering code, only the parts' pose; with it off both draw
  vanilla) / (b) Vulkan only, per the "new graphics features are Vulkan only" rule (one `.vk()` on the row).
- **D5 Players too** (`ragdoll_players`): (a) **on** (recommended) / (b) mobs only.
- **D6 Rig set for slice 2+**: (a) **the table in 3.3** (recommended) / (b) humanoids only / (c) everything incl. golems and horses.

## 8. User decisions (2026-11-10)

- **No death ragdolls.** User: "it's not a ragdoll death. It's just a funny Easter egg where someone can hit a key to totally ragdoll
  themselves." Build only the collapse key (and its relay to other players); deaths keep the vanilla tip-over. Drop D1, D2, D5.
- Renderers / switch: "Both, it's not a feature to turn on or off" - works on both renderers, no on/off setting for the effect itself
  (the key binding is the control; D3 unbound-by-default recommendation stands unless the user says otherwise).
