# RAGDOLL: the collapse key easter egg (QUEUE row RAGDOLL)

User roadmap 2026-11-03: "ragdoll key easter egg: the player collapses into a physics ragdoll". User 2026-11-10 (section 8): only that
key, no death ragdolls (deaths keep vanilla's tip-over), both renderers, no on/off setting for the effect (the key binding is the
control). Client-side visual plus a relay so other players see it; no gameplay change.

## 1. What the player sees

- Press the ragdoll key (`key.ragdoll`, Controls): your player goes limp and collapses on the spot, keeping the pose and speed it had
  (running = falls forward and tumbles). The view swings out to a third-person camera on the body (orbit-camera controls: mouse orbits,
  wheel zooms).
- While limp you cannot walk, jump, attack, use, drop or open the inventory; chat, Esc and F-keys work. The body still has physics:
  gravity, knock-back and water push the player entity, and the ragdoll follows it.
- **Getting up**: press the key again, or any movement / jump key (D7; being hurt is not a trigger: the player stays limp if they
  want). The limbs blend from where they lie back to the standing pose over 6 ticks (0.3 s), the player entity stands where it
  already is, the camera returns to the view it had before. Automatic get-up: death, respawn, dimension change, mounting (cannot happen while
  limp: use is blocked), being teleported more than 8 blocks, game mode change to spectator, disconnect.
- Other players with our client see you collapse and get up, with their own physics (not the same frames: the body's bounce differs per
  client; nothing depends on it). A vanilla client sees a player standing still.
- Single player: works the same (the own view only).

## 2. Ideas from mods and literature (ideas only, no code)

- **Physics Mod (Haubna)**: model cuboids become rigid bodies joined at their pivots and collide with block shapes. Takeaway: per-part
  rigid bodies from the existing player model, block-shape collisions.
- Solver: Jakobsen, "Advanced Character Physics" (Verlet + constraints, 2001); Mueller et al., "Meshless deformations based on shape
  matching" (2005); "A robust method to extract the rotational part of deformations" (2016).

## 3. Design

### 3.1 The trick: a pose override, not a new renderer
`entity_render.rs::render_living_with` (~line 1994) draws every model part with its pivot (`Part.x/y/z`) and its rotations Z, Y, X
(`PartDraw::render`) after the root transform (translate to the entity, `rotate(180 - bodyYaw, Y)`, `scale(-1,-1,1)`, `applyScale`
0.9375 for players, the lift). For a ragdolled player, after `setup(anim)` it **overwrites each top-level part's pivot and rotation** with
the values that put the part where the physics says, in the model space of a root frozen at the collapse yaw and anchored at the torso.
The normal draw then runs: skin, armor (the armor model gets the same override), held item and head item (vanilla draws them through
`arm.postRender` / `head.postRender`, so they follow), stuck arrows, the hurt tint.
- Works through the same calls on OpenGL and Vulkan (`emu` + N1 instanced parts): no renderer code, no extra GPU work.
- Root: translate to the torso's centre each frame (light, shadow, frustum, occlusion use where the body is), `rotate(180 - yaw0)`, flip,
  scale, lift. Model space = inverse(root) * world. Part rotation back to Euler: R = Rz * Ry * Rx (the `glRotatef` order of
  `ModelPart.render`); at |ry| = 90 degrees take rz = 0 (exact for drawing).
- Cape: `PlayerRenderer` draws it in root space with its own swing; while limp it is drawn in the body part's frame (offset 0.125 behind,
  hanging along the body, no swing).
- Name tag: above the anchor, as for any player.
- Own body: the local player is drawn by the third-person path while limp (the camera is outside it); the first-person hand is hidden.

### 3.2 Physics: position-based rigid parts (CPU)
Body = 6 parts (head, body, right arm, left arm, right leg, left leg; the hat follows the head). Each part = the 8 corners of its box as
particles. Per step:
1. Verlet integrate: `x' = x + (x - x_prev) * 0.98 + g * dt^2`, g = 0.08 blocks / tick^2 (vanilla living gravity).
2. 4 iterations of: **shape matching** per part (best-fit rotation by the iterative quaternion method, warm-started; corners moved onto the
   rigid fit), **joints** (neck, shoulders, hips: the child's pivot point stored in both parts' rest frames, pulled together by inverse
   mass), **limits** (cone: head 50 degrees from the torso axis, arms 150, legs 110 forward / 30 sideways; twist +-45), **blocks** (every
   particle against the block collision boxes gathered once per tick with `World::get_block_collisions` (mc-core `world/entities.rs`,
   public) over the body's bounds grown by its speed: pushed out along the smallest penetration, tangential move scaled by 1 - friction,
   0.6 most blocks, 0.02 ice), **anchor** (soft: the torso centre pulled toward the player entity's box centre with stiffness 0.2, so the
   body follows the entity when it is pushed or falls, but can flop around it).
3. Water / lava: a part whose centre is in a liquid gets buoyancy -0.5 g and drag 0.8.
4. Sleep when every particle moved < 0.002 blocks for 10 ticks; wake when the entity moves or a block in the bounds changes.

3 substeps per client tick (60 Hz); drawing lerps / slerps each part between the last two ticks by the partial tick. Safety: per-step
correction clamped to 0.2 blocks, speed to 1 block / tick; a body that goes NaN or gains energy for 10 ticks is rebuilt from the
standing pose lying flat. Start: the parts' world frames from the player model posed by the current `Anim` (computed with
`mc_model::mesh::part_frames`, see files), initial velocity = the entity's motion of the last tick plus a small spin from a `JavaRandom`
seeded by the relay `seed` (never the entity's own Random). Cost: 48 particles, ~20-40 us per awake body per tick; only collapsed players
exist, so it is negligible.

### 3.3 Getting up
- Blend 6 ticks: each part's frame goes from its ragdoll frame (frozen at the start of the blend) to the animated standing pose by
  position lerp and slerp, smoothstep in time; the root moves from the torso anchor back to the entity's root. Then the override ends and
  the normal draw resumes.
- The player entity's position never jumped (it stayed under the body thanks to the anchor), so the server sees nothing special: the
  client sends its normal movement packets throughout (standing still, falling if it falls).
- Camera: back to the perspective it had before (first person / F5 / F5 front), blending like orbit camera's exit.

### 3.4 The relay to other players (`MCRS|Ragdoll`)
- `crates/mc-net/src/ragdoll_channel.rs`: client -> server `Collapse { on: bool, seed: u32 }`; server -> client `Collapse { entity:
  i32, on: bool, seed: u32 }`. Versioned first byte.
- Server (`crates/mc-server/src/ragdoll_net.rs`, the relay pattern of `skin_share.rs`, channel registration as in `ext_net.rs`): keeps the
  set of limp players; forwards a change to the players that track the sender (`tracker.rs`); when a player starts tracking a limp player
  (`tracker_update_player`), sends `Collapse{on}` after the spawn packet so late viewers see the body; clears the flag and tells trackers
  on death, respawn, dimension change, disconnect, spectator mode. Rate limit 4 messages / s per player (more are dropped). A spectator's
  message is dropped (invisible anyway).
- Client receive (`net_client/mod.rs` 250 arm): builds / ends a body for that entity id (`ragdoll::Bodies`), posed from the remote
  player's current animation.
- **Switch**: the effect has no setting (user). The relay is a server extension, so per the house rule it gets the server key and the
  single-player switch: `ragdoll_relay` (World Rules, `NextWorld`, `.integrated("ragdoll-relay")`, default **on**, `Shown::FileOnly` so
  no screen offers it, matching "not a feature to turn on or off"). With it off the server drops the messages: others never see you
  collapse; your own collapse still works locally.
- The client sends only to a server that announced the channel (`MCRS|Ext` / channel registration); on a vanilla server the collapse is
  local only.

### 3.5 Key
`key.ragdoll`, `KEY_INDEX = 22` (21 is the inventory-sort deposit key; check the `options.rs` key list when building), default unbound
(D3, section 8) with the vanilla-style label "Ragdoll". Pressing it while a screen is open, while dead, sleeping, riding or in spectator
mode does nothing.

## 4. Files

New:
- `crates/client/src/ragdoll/mod.rs`: `Bodies` (by entity id, the own one included): start / end / tick / `publish_frame` / clear on
  disconnect or dimension change.
- `crates/client/src/ragdoll/sim.rs`: `Body`, parts, joints, limits, blocks, anchor, sleep, get-up blend. Pure, no GL; block boxes come
  through a `FnMut(&Aabb) -> Vec<Aabb>` so tests run without a world.
- `crates/client/src/ragdoll/pose.rs`: world frame <-> model-space pivot + Euler ZYX; the player rig (parts, joints, limits, masses).
- `crates/client/src/ragdoll/collapse.rs`: the key, the input block, camera hand-off, the client side of the channel.
- `crates/client/src/ragdoll/tests.rs`; `crates/mc-net/src/ragdoll_channel.rs`; `crates/mc-server/src/ragdoll_net.rs`.

Changed:
- `crates/mc-model/src/mesh.rs`: `Aff` public as `Frame`; `pub fn part_frames(parts: &[Part], scale: f32) -> Vec<Frame>` (the matrices
  of `flatten` for the top-level parts). World Studio unaffected.
- `crates/client/src/entity_render.rs` `render_living_with` and `render_player` (~944): the override for a ragdolled player (read from an
  `Arc<HashMap<i32, PartPoses>>` the main thread publishes per frame, so `entity_par` side threads can draw it too); cape in body frame.
- `crates/client/src/game/remote.rs` `tick_remote`: input block next to the `orbit` one; `Bodies::tick` after the entities' tick.
- `crates/client/src/game/orbit.rs`, `orbit_cam.rs`: the orbit view targeting a point (the torso) instead of the player's eyes.
- `crates/client/src/net_client/mod.rs`: the channel in the 250 arm; `crates/client/src/options.rs` (key 22);
  `crates/mc-settings/src/registry.rs` (`ragdoll_relay`); `crates/mc-server` channel registration and tracker hook.

## 5. Slices (each lands with its own tests; `preland.py --quick`)

| # | Slice | Size | Tests |
|---|---|---|---|
| RD-1 | Solver + player rig + pose override; the key collapses the OWN player (local only): input block, orbit view on the torso, get up by key / movement key with the blend, automatic get-up cases | M | sim: a body dropped on a floor rests on it (penetration < 0.01) and sleeps within 60 ticks; part boxes keep their size within 1 %; joint gaps < 0.01 after settling; limits hold; a body on a stair edge slides off; anchor keeps the torso within 1 block of the entity; pose round trip: frames captured from a posed `Humanoid` turned back into overrides give the same `flatten` vertices (max error 1e-4); get-up blend ends exactly on the animated pose; no override = the drawn call list unchanged (dry-draw compare); input blocked while limp, released after |
| RD-2 | Relay: `MCRS|Ragdoll` codec, server relay with tracker hook and rate limit, `ragdoll_relay` row with the SP switch, remote bodies on viewers | M | codec round trip; integrated two-client test: A collapses, B receives `Collapse{A, on}`, then `off` on get-up; a client that starts tracking A while limp gets `on` after the spawn; death / dimension change / disconnect end it; switch off = nothing relayed; 5 messages in 1 s = 4 relayed; spectator's message dropped |
| RD-3 | Polish: cape in the body frame, armor / held item / head item follow (checked by screenshot), water and lava, ice friction | S | buoyancy keeps a body at the surface; a screenshot pair (standing / limp on stairs, in armor with a sword) for the user |

## 6. Risks

- **Pose extraction errors** (the model is drawn flipped by `scale(-1,-1,1)`): limbs swapped or mirrored. The round-trip test catches it.
- **Exploding bodies** when collapsing in a 1-block tunnel or against a corner: clamps, then the lie-flat rebuild.
- **Desync is fine** but a long-limp player who is pushed far must not leave the body behind: the anchor plus the 8-block teleport rule.
- **Late viewers** must get the state: the tracker hook in RD-2 (a missing message = a standing player, harmless).
- **`entity_par`**: the per-frame snapshot is published before the entity pass; a missing entry = the vanilla draw.
- **Parity**: no setting changes vanilla; with nobody pressing the key nothing runs. The relay sends nothing until someone collapses.

## 7. Open user decisions (recommendation first)

D1, D2, D4, D5, D6 of the first draft are settled or dropped by section 8.
- **D3 Key default**: (a) **unbound** (recommended, stands per section 8) / (b) bound to K.
- **D7 Get-up triggers**: (a) **key again or any movement / jump key** (recommended) / (b) the key only.
- **D8 Can others push a limp player around** (a hit knocks the body): (a) **yes, through the normal knock-back of the entity**
  (recommended; no new gameplay) / (b) bodies of others ignore hits.

## 8. User decisions (2026-11-10)

- **No death ragdolls.** User: "it's not a ragdoll death. It's just a funny Easter egg where someone can hit a key to totally ragdoll
  themselves." Build only the collapse key (and its relay to other players); deaths keep the vanilla tip-over. Drop D1, D2, D5.
- Renderers / switch: "Both, it's not a feature to turn on or off" - works on both renderers, no on/off setting for the effect itself
  (the key binding is the control; D3 unbound-by-default recommendation stands unless the user says otherwise).

## 9. V2: real physics, server-simulated (user decisions 2026-11-23; supersede RD-2 / RD-3)

### 9.1 V2 decisions (user, 2026-11-23)
- **Engine: Rapier** (`rapier3d`, Apache-2.0, pinned `=0.36.1`, `enhanced-determinism`), a dependency of `mc-server` only (the client
  crate never links it directly; single player runs it inside the integrated server). Recorded in `docs/decisions/pending/ragdoll-v2.md`.
- **Authority: the server** simulates every ragdoll and streams the limb poses to every viewer, the owner included; the owner's camera
  follows the torso; clients interpolate between the last two poses.
- **The body moves the player**: while limp the player entity's position is the body's (x, z of the torso, y of the body's lowest point);
  the server ignores the owner's move packets, the owner's client puts its own entity where the stream says.
- **Collisions**: blocks with their real collision boxes (`World::get_block_collisions`) around the body only, rebuilt when the set of
  boxes changes (the body moved, a block changed); the limbs collide with each other except across a joint, joints have human limits;
  hits / knock-back are impulses on the torso; walking mobs and players bump the nearest limb; water and lava give buoyancy and drag
  (lava: heavier drag, slow sink; the burning is vanilla's, the entity stands in the lava); impact damage when the torso slams into
  something at speed; vanilla fall damage (`ceil(fallDistance - 3)`) from the torso's fall distance.
- **Getting up depends on momentum** (user refinement 2026-11-23): the key (or a move key) gets you up AT ONCE when the torso is
  supported (a contact under it) and slow (speed < `GET_UP_SPEED` 0.15 blocks/tick and angular speed < `GET_UP_SPIN` 0.25 rad/tick, i.e.
  sliding slowly, settling, a wobble); falling or tumbling (faster, or nothing under the torso) QUEUES the press, and the get-up happens as
  soon as the body meets the rule. No automatic get-up: the player may stay limp forever.
- **Multiplayer**: `MCRS|Ragdoll` v2 relayed through the tracker (late joiners get the state), poses rate-limited; older clients are never
  kicked (they see a standing player sliding with the body); `mc_update::COMPAT` bumped.
- **Setting `ragdoll_physics`**: server key `ragdoll-physics` + single-player switch, page Mobs > Ragdolls (World Rules was full), NextWorld, **default ON**. Off (or a server
  that does not announce it): the key keeps the RD-1 local pseudo-physics collapse. The key stays unbound by default (Controls).
- **Server cost**: settled bodies sleep (no step, no packets); **no cap** on simultaneous ragdolls (user 2026-11-23: "there will never be
  that many players doing it"). Fixed step: 3 substeps of 1/60 s per 20 Hz tick, deterministic.

### 9.2 Rig
Six rigid bodies, the RD-1 parts with the player model's boxes (`K` = 0.9375 scale): head 8x8x8 px, torso 8x12x4, arms 4x12x4, legs 4x12x4.
A body's pose IS the part's frame of `pose.rs` (`Frame { pos: pivot in world, rot }`), so the stream feeds the RD-1 renderer unchanged;
the collider is the part's box offset from the pivot. Masses: torso 3, legs 1.5, head and arms 1 (x 10 kg). Spherical joints at the
neck / shoulders / hips (anchors = the child's pivot in both frames) with angular limits per axis: neck +-50 deg, shoulders +-150 / sideways
-20..+150, hips forward 110 / back 40 / side 30, twist +-45. Friction 0.6 (ice 0.02), restitution 0.05, linear damping 0.05, angular 0.3.
The simulation runs in a local frame centred where the body started (f32 near 0; world = origin + local, origin f64).

### 9.3 Packet (`MCRS|Ragdoll`, VERSION 2)
- client -> server: `[2][op]`, op 1 = collapse, 0 = get up (queued per 9.1). Max 4 per second per player.
- server -> client pose: `[2][1][entity i32][flags u8 (1 = settled, 2 = get-up queued)][origin x,y,z f64][6 x (pos 3 x f32 local, rot 4 x i16
  = quaternion * 32767)]` = 140 bytes; sent each tick a body moved more than 1/256 block or 0.5 degree, plus once when it falls asleep.
- server -> client end: `[2][0][entity i32][feet x,y,z f64]` (the standing position after the get-up).
- Only clients that registered the channel get anything; `MCRS|Ext` flag bit 16 announces `ragdoll-physics`.

### 9.4 Tick integration
`Net::ragdoll_tick(world)` once per server tick after the players' packets: per body, read the entity's velocity (knock-back) as an impulse
and zero it, bump from nearby entities, gather block boxes (rebuild colliders when changed), 3 steps, liquids per part, fall / impact damage,
set the entity position, queued get-up check, pose to trackers. Ends: death, dimension change, disconnect, spectator mode, a teleport
(server-side move > 8 blocks not made by the body), the get-up. The owner's move packets are ignored while limp.
- **Dead while limp** (user 2026-11-23): a player who dies as a ragdoll stays a body for everyone (simulated, then resting) until the respawn
  removes the entity (`World::ragdoll_hold` keeps the entity past its 20th death tick; no get-up, no more damage).
- **Easter egg: mob death ragdolls** (user 2026-11-23): a mob a player kills dies as a ragdoll with odds 1 in N, `ragdoll_mob_death_odds`
  (server `ragdoll-mob-death-odds` + single-player value, default 10000, 0 = never; the dice is a hash of the entity id and the world time,
  no Random draw). Rigs: zombie, pigman and skeleton use the player rig (their model is the biped); every other mob is one box of its
  entity size, and the whole model turns with it. Item drops at the death as vanilla, the experience at the 20th death tick as vanilla; the
  corpse then rests (asleep + 3 s, at most 30 s) and goes with vanilla's puffs.

### 9.5 PT22-RAG (0.7.22 playtest fixes; details in `docs/decisions/pending/pt22-rag.md`)
- The collapse starts from the live pose: `MCRS|Ragdoll` collapse may carry the model yaw, the speed and the six part angles (90 bytes; the short form
  still works); humanoid mob corpses start in their walk cycle. A hard stop of the fall (any part first) deals `ceil(fall - 3)` at once, and a hard
  stop after little height deals the fall its speed equals. Floating slowly in water allows the get-up; the water is calmer (buoyancy by the
  submerged share, the drawn surface). The shoulders keep arm-torso contacts. The stand spot is never a hair inside the floor and searches up, aside.
  A little more weight (gravity 34, masses x1.25, less bounce); quiet block step sounds on impacts (rate limited).
