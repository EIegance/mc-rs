# VM mutation results (Linux cloud run)

Run on an Ubuntu VM on Oracle Cloud (20 vCPU, 47 GB) with `mutate.py ... -n 4 --recheck`. Captures ran with `oracle.py -j 6`. Every capture exited 0 (`oracle.py` runs each suite twice and checks for determinism). Killed and survived counts are the final results after the recheck pass; `SKIP` is `mutate.py`'s own label and is not counted in killed or survived. No run reported a flaky mutant (`0 FLAKY` on every report). The mutant files are the committed `tests/mutants/`; the test mapping is from each slice's commit and DECISIONS entry. Reports are on the VM under `~/mcwt/reports/<name>-<timestamp>/` (not copied; they stay on the VM).

## Validity correction (read first)

The kill counts below are **not all valid**. `mutate.py` counts a mutant as KILLED when any test fails, and it does not check the unmutated baseline. On the VM most oracle goldens were never captured, so many tests panic with `cannot read golden file` even on the unmutated tree. Those panics were counted as kills.

Baseline (unmutated, `cargo test --release --no-fail-fast -p mc-server`, all 169 test binaries): 60 PASS and 126 FAIL. Of the failing binaries, 150 panics are missing goldens; 6 are real: `oracle_cmds3` (a 1-ulp float mismatch at tick 71, `0.015064835706459008` vs `...006`), `oracle_ridelogin`, `oracle_protect`, `oracle_mobnamed`, `oracle_farmland`, `oracle_namedkill`, `oracle_adventure`, and `oracle_soak` (below). The D203 pilot tests (bowench, boltmix, thornsmm) pass at baseline, so the D203 result stands.

A kill is treated as **valid** only if some failing test binary in the mutant's log is outside that baseline-failing set. The attribution is from each mutant's log (`--test <binary>` in the cargo error), so it is a best effort:

| Report | Killed | Valid kill | Tainted |
|---|---|---|---|
| D183_pvp | 8 | 8 | 0 |
| D183_pvp2 | 5 | 5 | 0 |
| D184 | 16 | 16 | 0 |
| D186_caveegg | 1 | 1 | 0 |
| D187 | 10 | 10 | 0 |
| D193 | 47 | **0** | 47 |
| D194 (first run) | 12 | 12 | 0 |
| D194 (full tests) | 17 | 17 | 0 |
| D195 | 10 | 10 | 0 |
| D196 | 28 | 13 | 15 |
| D197 | 38 | **0** | 38 |
| D199 | 1 | **0** | 1 |
| D200 | 24 | 24 | 0 |
| D201 | 6 | 6 | 0 |
| D203 (pilot) | 41 | 41 | 0 |
| D204 (first run) | 1 | 1 | 0 |
| D204 (full tests) | 6 | 6 | 0 |
| D208 (first run) | 3 | 3 | 0 |
| D208 (full tests) | 28 | **3** | 25 |
| D210 | 14 | 14 | 0 |
| D217 | 15 | 15 | 0 |

So the earlier D208, D193, D197 and D199 numbers are wrong: the "28 killed, 0 survived" D208 rerun is 3 valid kills and 25 tainted. D196 is 13 valid of 28. D193, D197 and D199 have no valid kills at all. Their survivor lists are also unreliable, because a tainted kill hides a survivor from the real test. These slices need a rerun after the golden set is complete (or with the failing binaries removed from `--test`).

## Oracle VM soaks

- `worldsoak` captured (5.8 GB gzip golden, deterministic). `worldstormsoak` captured (64 MB, deterministic).
- `SOAK_TICKS=300000 cargo test --release -p mc-server --test oracle_soak`: **FAILED** at tick 32720, after 39 s. Entity 28507 field 0 (x): `270.50020339556727` (ours) vs `270.4821451179007` (oracle). A real divergence, reported for the porter, not fixed here. Not yet rerun to confirm it is deterministic.
- `oracle_stormsoak`: PASS (7 s).
- `testpar --profile checked -k oracle_ -p mc-server`: 47 passed, 156 failed. The unmutated release baseline also fails cmds3 with the same 1-ulp mismatch, so it is not checked-only. The 156 failures were not classified; most are expected to be missing goldens (the release baseline has 126 failing binaries).
- The checked profile is limited to `-p mc-server`: `mc-core` fails to link its `zbench` example on Linux (`-lkernel32`, a Windows-only link), so the `mc-core` oracle tests did not run here.
- The VM needed `libasound2-dev` and `pkg-config` (the client crate's ALSA dependency).


## Summary

| Mutant file | Killed | Survived | Skip | Wall (s) | Report |
|---|---|---|---|---|---|
| D203.py | 41 | 14 | 0 | 440 (pilot, incl. recheck) | `D203-20261014-234352` |
| D217.py | 15 | 0 | 0 | 75 | `D217-20261014-235141` |
| D210.py | 14 | 5 | 1 | 133 | `D210-20261014-235256` |
| D208.py | 3 | 25 | 0 | 244 | `D208-20261014-235509` |
| D201.py | 6 | 2 | 0 | 57 | `D201-20261014-235913` |
| D200.py | 24 | 4 | 0 | 183 | `D200-20261015-000010` |
| D194.py | 12 | 12 | 0 | 160 | `D194-20261015-000313` |
| D187.py | 10 | 8 | 2 | 124 | `D187-20261015-000553` |
| D186_caveegg.py | 1 | 0 | 0 | 21 | `D186_caveegg-20261015-000757` |
| D183_pvp.py | 8 | 2 | 1 | 78 | `D183_pvp-20261015-000824` |
| D183_pvp2.py | 5 | 3 | 2 | 76 | `D183_pvp2-20261015-000936` |
| D204.py | 1 | 11 | 0 | 123 | `D204-20261015-001128` |
| D197.py | 38 | 0 | 0 | 214 | `D197-20261015-001331` |
| D196.py | 28 | 0 | 5 | 223 | `D196-20261015-001705` |
| D193.py | 47 | 0 | 1 | 165 | `D193-20261015-002048` |
| D184.py | 16 | 16 | 1 | 275 | `D184-20261015-002333` |

Test lists: D203 is the pilot; D204, D197, D196, D193 and D184 use the coordinator's mapping; the rest use the test named in the slice's commit or DECISIONS entry. Mutant files with no mapping (none run here) were skipped, not guessed.

## Survivors

Each line is the mutated source file and line (from the mutant's `old` text), then the mutation. Lines marked `-1` are multi-line `old` strings that the summarizer could not match to a single line; read the mutant file for those.

### D203.py (14)
- crates/mc-core/src/world/fireworks.rs:46 (if t.base.on_fire_timer % 20 == 0 { -> if t.base.on_fire_timer % 20 != 0 {)
- crates/mc-core/src/world/projectiles.rs:741 (if f > 0.0f32 { -> if f > 0.1f32 {)
- crates/mc-core/src/world/combat.rs:-1 (assert!(self.difficulty < 3 || !matches!(kind, MobKind::Zombie | MobKi -> assert!(self.difficulty <= 3 || !matches)
- crates/mc-core/src/world/lightning.rs:156 (if b.base.on_fire_timer > 0 { -> if b.base.on_fire_timer >= 0 {)
- crates/mc-core/src/world/lightning.rs:157 (if b.base.on_fire_timer % 20 == 0 { -> if b.base.on_fire_timer % 20 != 0 {)
- crates/mc-core/src/world/lightning.rs:160 (b.base.on_fire_timer -= 1; -> b.base.on_fire_timer -= 2;)
- crates/mc-core/src/world/lightning.rs:167 (if b.base.on_fire_timer < 300 { -> if b.base.on_fire_timer < 301 {)
- crates/mc-core/src/world/lightning.rs:170 (b.base.fall_distance *= 0.5f32; -> b.base.fall_distance *= 0.6f32;)
- crates/mc-core/src/world/lightning.rs:293 (Self::fireball_take_damage(f, None, 0); -> Self::fireball_take_damage(f, None, 1);)
- crates/mc-core/src/world/lightning.rs:299 (if !b.immune_to_fire && !b.invulnerable { -> if !b.immune_to_fire || !b.invulnerable )
- crates/mc-core/src/world/projectiles.rs:969 (Self::arrow_set_on_fire_for(&mut arrow, 100); -> Self::arrow_set_on_fire_for(&mut arrow, )
- crates/mc-core/src/world/combat.rs:574 (self.entity_set_on_fire_for(target, 2 * self.difficulty); -> self.entity_set_on_fire_for(target, self)
- crates/mc-core/src/world/lightning.rs:186 (self.dragon_part_take_damage(did, k, super::dragon::DragonDamage::Othe -> // (mutant: deleted))
- crates/mc-core/src/world/nether_mobs.rs:-1 (e => {

### D210.py (5)
- crates/mc-core/src/world/mining.rs:1571 (self.hook_update_state(x, y, z, block, meta, false, -1, 0); -> self.hook_update_state(x, y, z, block, m)
- crates/mc-core/src/world/hazards.rs:252 (let offset = if p.living.sleeping { 0.0 } else { p.base.eye_height as  -> let offset = if p.living.sleeping { 0.0 )
- crates/mc-core/src/world/projectiles.rs:827 (let y = shooter.base.y - shooter.base.eye_height as f64 + 1.62f32 as f -> let y = shooter.base.y + 1.62f32 as f64 )
- crates/mc-core/src/world/hazards.rs:258 (self.is_submerged_in_water_eyes(&p.base, eyes) { -> self.is_submerged_in_water(&p.base, &p.l)
- crates/mc-core/src/world/mobs.rs:780 (self.is_in_wall_eyes(e, e.y + l.eye_height(e) as f64) -> self.is_in_wall_eyes(e, e.y - l.eye_heig)

### D208.py (11)
- crates/mc-core/src/game_rules.rs:22 (("doFireTick", "true"), -> ("doFireTick", "false"),)
- crates/mc-server/src/commands/admin.rs:133 (self.whitelist.insert(JString::from(n.as_str()), ()); -> // (mutant: deleted))
- crates/mc-server/src/commands/basic.rs:97 (p.base.fall_distance = 0.0; -> p.base.fall_distance = 0.1;)
- crates/mc-server/src/commands/jv.rs:137 (if i > 0 { -> if i > 1 {)
- crates/mc-server/src/commands/mod.rs:218 (if c.name == "seed" && self.singleplayer { -> if c.name != "seed" && self.singleplayer)
- crates/mc-server/src/commands/mod.rs:399 (Some(a) if a == "players" => index == 2, -> Some(a) if a == "players" => index == 3,)
- crates/mc-server/src/commands/mod.rs:642 ("xp" => (n == 2).then(|| matching(names(self))), -> "xp" => (n == 3).then(|| matching(names()
- crates/mc-server/src/commands/player.rs:24 (14 => "potion.invisibility", -> 15 => "potion.invisibility",)
- crates/mc-server/src/commands/player.rs:105 (if (item <= -1 || st.id == item) && (metadata <= -1 || st.metadata ==  -> if (item <= -1 || st.id == item) || (met)
- crates/mc-server/src/commands/selector.rs:60 (3 => Some("r"), -> 4 => Some("r"),)
- crates/mc-server/src/commands/selector.rs:-1 (x = parse_int_or(Some(v), x);

### D201.py (2)
- crates/mc-core/src/world/boats.rs:243 (self.entity_map.insert(rider, Entity::Bat(b)); -> // (mutant: deleted))
- crates/mc-core/src/world/boats.rs:246 (self.entity_map.insert(rider, other); -> // (mutant: deleted))

### D200.py (4)
- crates/mc-core/src/world/lightning.rs:113 (let area = crate::entity::Aabb::new(x - r, y - r, z - r, x + r, y + 6. -> let area = crate::entity::Aabb::new(x - )
- crates/mc-core/src/world/lightning.rs:129 (if volume > 1.0f32 { -> if volume >= 1.0f32 {)
- crates/mc-core/src/world/lightning.rs:163 (let lava_box = crate::entity::Aabb::new(s.min_x + 0.1f32 as f64, s.min -> let lava_box = crate::entity::Aabb::new()
- crates/mc-core/src/world/spawner.rs:60 (| MobKind::Horse | MobKind::Ocelot), -> | MobKind::Horse),)

### D194.py (6)
- crates/mc-core/src/world/mining.rs:334 ("DoorBlock" if meta & 8 != 0 => { -> "DoorBlock" if meta & 9 != 0 => {)
- crates/mc-core/src/world/boats.rs:363 (super::tools::creative_use_item_restore(&mut stack, old_size, old_dama -> // (mutant: deleted))
- crates/mc-core/src/world/brewing.rs:189 (super::tools::creative_use_item_restore(&mut result, old_size, old_dam -> // (mutant: deleted))
- crates/mc-core/src/world/maps.rs:288 (super::tools::creative_use_item_restore(&mut filled, old_size, old_dam -> // (mutant: deleted))
- crates/mc-core/src/world/pig_ride.rs:170 (super::tools::creative_use_item_restore(&mut result, old_size, old_dam -> // (mutant: deleted))
- crates/mc-core/src/world/potions.rs:-1 (if !creative {

### D187.py (6)
- crates/client/src/mining.rs:171 (w.player_start_mining(b, x, y, z); -> // (mutant: deleted))
- crates/mc-core/src/world/drops.rs:288 (let base = if lapis { 4 + self.random.next_int_bounded(5) } else { 1 } -> let base = if lapis { 5 + self.random.ne)
- crates/mc-core/src/world/drops.rs:425 (n = 2 + self.random.next_int_bounded(3); -> n = 3 + self.random.next_int_bounded(3);)
- crates/mc-core/src/world/mining.rs:75 (if self.player_submerged_in_water(p) && !p.inventory.armor.iter().any( -> if self.player_submerged_in_water(p) && )
- crates/mc-core/src/world/mining.rs:158 (return false; -> return true;)
- crates/mc-core/src/world/mining.rs:-1 (// fortune level of the held item

### D183_pvp.py (2)
- crates/mc-core/src/world/mining.rs:1863 (p.living.player_hit_timer = 100; -> p.living.player_hit_timer = 101;)
- crates/mc-core/src/world/mining.rs:1864 (p.living.attacking_player = Some(a); -> // (mutant: deleted))

### D183_pvp2.py (3)
- crates/mc-core/src/world/combat.rs:68 (let crit = p.base.fall_distance > 0.0 && !p.base.on_ground && !self.is -> let crit = p.base.fall_distance >= 0.0 &)
- crates/mc-core/src/world/combat.rs:68 (let crit = p.base.fall_distance > 0.0 && !p.base.on_ground && !self.is -> let crit = p.base.fall_distance > 0.0 ||)
- crates/mc-server/src/lib.rs:589 (world.removed_entities.remove(&v); -> // (mutant: deleted))

### D204.py (11)
- crates/mc-core/src/world.rs:675 (self.random.set_seed(seed ^ 0x0005_DEEC_E66D ^ 0x3C01); -> // (mutant: deleted))
- crates/mc-core/src/world.rs:676 (self.math_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C02); -> // (mutant: deleted))
- crates/mc-core/src/world.rs:677 (self.explosion_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C -> // (mutant: deleted))
- crates/mc-core/src/world.rs:672 (self.live_seed = Some(seed); -> self.live_seed = None;)
- crates/mc-core/src/world/entities.rs:225 (Some(Entity::PrimedTnt(_)) if self.live_seed.is_some() => {} -> Some(Entity::PrimedTnt(_)) if false => {)
- crates/client/src/net_client/mod.rs:846 (let at = (b.x, b.y, b.z); -> let at = (b.x + p.x as i32, b.y + p.y as)
- crates/client/src/net_client/mod.rs:846 (let at = (b.x, b.y, b.z); -> let at = (b.x, b.y + 1, b.z);)
- crates/client/src/net_client/mod.rs:850 (velocity: (p.playerVelocityX, p.playerVelocityY, p.playerVelocityZ) } -> velocity: (p.playerVelocityX, p.playerVe)
- crates/client/src/game/remote.rs:98 (b.base.velocity_x += v.0 as f64; -> b.base.velocity_x -= v.0 as f64;)
- crates/client/src/game/remote.rs:99 (b.base.velocity_y += v.1 as f64; -> b.base.velocity_y = v.1 as f64;)
- crates/client/src/game/remote.rs:100 (b.base.velocity_z += v.2 as f64; -> b.base.velocity_z += v.1 as f64;)

### D184.py (4)
- crates/mc-core/src/entity.rs:-1 (HangingKind::Painting { motive } => MOTIVES[motive.expect("NullPointer -> HangingKind::Painting { motive } => MOTI)
- crates/mc-core/src/world/combat.rs:248 (assert!(held != Some(383), "a spawn egg on a bat is not ported"); -> assert!(held == Some(383), "a spawn egg )
- crates/mc-core/src/world/leash.rs:256 (let uuid = (tag.get_long("UUIDMost").unwrap_or(0), tag.get_long("UUIDL -> let uuid = (tag.get_long("UUIDMost").unw)
- crates/mc-core/src/world/leash.rs:-1 (let (b, l) = (&bat.base, &mut bat.living);

## Notes

- **D203 pilot gap (42 vs 41):** the local run recorded in `U:\mcwt
eports\D203-20261014-103725` has 15 survivors and 40 killed. Its survivor list differs from the VM's in mutant 3 (`Self::arrow_punch`): it survived locally (its `m003.log` shows `bowench_matches_oracle` passing) but the VM kills it (`bowench_matches_oracle` failing). The older local run `D203-20261014-094529` also differs on mutant 8 (`if flame > 0`), which the VM kills. Neither was rerun at the current HEAD, so the cause is unconfirmed. Not timing: `bowench` is a deterministic oracle and the VM kill is a real failure.
- **D208 (3 killed, 25 survived)** and **D194 (12 survived)** are much weaker than the other slices. Their survivors are listed above; the existing `oracle_cmds`/`oracle_fixes` and `oracle_creativemine` tests may not reach most of those mutants.
- **D204 survivors in `crates/client/`** (net_client, remote.rs) cannot be caught by server oracle tests; they are client-side and would need the client suite (LWJGL, not run on Linux).

## Reruns with the full test sets

Re-run after the coordinator's mapping (same `mutate.py -n 4 --recheck`, same committed mutant files). These supersede the earlier rows for D208, D194 and D204. D210 gave the same counts as before, so its extra test changed nothing. D199 and D195 are new. The earlier partial-test results above stay as the record of the weak mapping.

| Mutant file | Tests | Killed | Survived | Skip | Report |
|---|---|---|---|---|---|
| D208.py | oracle_cmds, oracle_cmds2, oracle_cmds3, oracle_cmds4, oracle_fixes | 28 | 0 | 0 | `D208-20261015-003216` |
| D194.py | oracle_creativemine, oracle_creativeuse, oracle_mobhelmets, oracle_cartchest | 17 | 7 | 0 | `D194-20261015-003515` |
| D204.py | oracle_tntcrater, mc-core tnt_live_craters | 6 | 6 | 0 | `D204-20261015-003848` |
| D210.py | oracle_placeframe, oracle_throwarc, mc-server nether_spawning_live | 14 | 5 | 1 | `D210-20261015-003216` |
| D199.py | oracle_creativeslot, oracle_ridelogin, mc-server socket_forward | 1 | 0 | 0 | `D199-20261015-004052` |
| D195.py | mc-server creative_slot, riding_login | 10 | 17 | 3 | `D195-20261015-003550` |

D199's file has one mutant (checked), so its result says little. D195's 17 survivors are the main open item.

### Survivors (reruns)

#### D194.py (7)
- crates/mc-core/src/world/mining.rs:334 ("DoorBlock" if meta & 8 != 0 => { -> "DoorBlock" if meta & 9 != 0 => {)
- crates/mc-core/src/world/boats.rs:363 (super::tools::creative_use_item_restore(&mut stack, old_size, old_dama -> // (mutant: deleted))
- crates/mc-core/src/world/maps.rs:288 (super::tools::creative_use_item_restore(&mut filled, old_size, old_dam -> // (mutant: deleted))
- crates/mc-core/src/world/pig_ride.rs:170 (super::tools::creative_use_item_restore(&mut result, old_size, old_dam -> // (mutant: deleted))
- crates/mc-core/src/world/potions.rs:40 (st.size -= 1; -> st.size -= 2;)
- crates/mc-core/src/world/tools.rs:16 (if result.max_damage() > 0 { -> if result.max_damage() > 1 {)
- crates/mc-core/src/world/tools.rs:121 (creative_use_item_restore(&mut result, old_size, old_damage); -> // (mutant: deleted))

#### D204.py (6)
- crates/client/src/net_client/mod.rs:846 (let at = (b.x, b.y, b.z); -> let at = (b.x + p.x as i32, b.y + p.y as)
- crates/client/src/net_client/mod.rs:846 (let at = (b.x, b.y, b.z); -> let at = (b.x, b.y + 1, b.z);)
- crates/client/src/net_client/mod.rs:850 (velocity: (p.playerVelocityX, p.playerVelocityY, p.playerVelocityZ) } -> velocity: (p.playerVelocityX, p.playerVe)
- crates/client/src/game/remote.rs:98 (b.base.velocity_x += v.0 as f64; -> b.base.velocity_x -= v.0 as f64;)
- crates/client/src/game/remote.rs:99 (b.base.velocity_y += v.1 as f64; -> b.base.velocity_y = v.1 as f64;)
- crates/client/src/game/remote.rs:100 (b.base.velocity_z += v.2 as f64; -> b.base.velocity_z += v.1 as f64;)

#### D210.py (5)
- crates/mc-core/src/world/mining.rs:1571 (self.hook_update_state(x, y, z, block, meta, false, -1, 0); -> self.hook_update_state(x, y, z, block, m)
- crates/mc-core/src/world/hazards.rs:252 (let offset = if p.living.sleeping { 0.0 } else { p.base.eye_height as  -> let offset = if p.living.sleeping { 0.0 )
- crates/mc-core/src/world/projectiles.rs:827 (let y = shooter.base.y - shooter.base.eye_height as f64 + 1.62f32 as f -> let y = shooter.base.y + 1.62f32 as f64 )
- crates/mc-core/src/world/hazards.rs:258 (self.is_submerged_in_water_eyes(&p.base, eyes) { -> self.is_submerged_in_water(&p.base, &p.l)
- crates/mc-core/src/world/mobs.rs:780 (self.is_in_wall_eyes(e, e.y + l.eye_height(e) as f64) -> self.is_in_wall_eyes(e, e.y - l.eye_heig)

#### D195.py (17)
- crates/mc-core/src/world/entities.rs:174 (if (matches!(e, Entity::Player(_)) || e.base().teleporting) && self.so -> if (matches!(e, Entity::Player(_)) || e.)
- crates/mc-server/src/lib.rs:766 (if sp.drop_item_cooldown > 0 { -> if sp.drop_item_cooldown > 1 {)
- crates/mc-server/src/menu_net.rs:281 (let throw = pk.slot < 0; -> let throw = pk.slot <= 0;)
- crates/mc-server/src/menu_net.rs:281 (let throw = pk.slot < 0; -> let throw = pk.slot < 1;)
- crates/mc-server/src/menu_net.rs:-1 (s.nbt = i.nbt.as_ref().map(|n| {
- crates/mc-server/src/menu_net.rs:299 (let mut m = Menu { inv: &mut p.inventory, menu: &mut p.menu, creative: -> let mut m = Menu { inv: &mut p.inventory)
- crates/mc-server/src/menu_net.rs:304 (if sp.open_id == 0 { -> if sp.open_id == 1 {)
- crates/mc-server/src/menu_net.rs:307 (sp.own_synced = true; -> sp.own_synced = false;)
- crates/mc-server/src/menu_net.rs:310 (self.players[idx].drop_item_cooldown += 20; -> self.players[idx].drop_item_cooldown += )
- crates/mc-server/src/menu_net.rs:-1 (self.drain_entity_events(world);
- crates/mc-server/src/lib.rs:555 (e.base_mut().teleporting = true; -> e.base_mut().teleporting = false;)
- crates/mc-server/src/lib.rs:562 (ve.base_mut().teleporting = false; -> ve.base_mut().teleporting = true;)
- crates/mc-server/src/tracker.rs:1094 (if !has && (self.in_view_of_player(world, nid, player) || teleporting) -> if !has && (self.in_view_of_player(world)
- crates/mc-core/src/world/entities.rs:174 (if (matches!(e, Entity::Player(_)) || e.base().teleporting) && self.so -> if (matches!(e, Entity::Player(_)) || e.)
- crates/mc-core/src/world/spawner.rs:207 (let top = self.chunk_at(cx, cz).highest_section_offset(); -> let top = self.chunk(cx, cz).expect("a s)
- crates/mc-server/src/netio.rs:248 (0 | 3 | 7 | 10..=16 | 18 | 19 | 27 | 101 | 102 | 106 | 107 | 108 | 130 -> 0 | 3 | 7 | 10..=16 | 18 | 19 | 101 | 10)
- crates/mc-server/src/netio.rs:248 (0 | 3 | 7 | 10..=16 | 18 | 19 | 27 | 101 | 102 | 106 | 107 | 108 | 130 -> 0 | 3 | 7 | 10..=16 | 18 | 19 | 27 | 101)

## Second rerun and the classified baseline (VM, all 181 suites)

Captures: all suites except `worldsoak` were captured at `-j 12` (the capture ran at load 25 to 58). `worldnaturaljockey` FAILED its determinism check (two runs differ), and it also fails when run alone at `-j 1`, so this is not a load effect. The capture's exit status was 1 for that reason. `worldsoak` was re-captured last (`-j 1`, 5.3 GB and still growing at the time of writing); the earlier golden was overwritten by the 01:31 run and the partial one was deleted. The soak test has not been rerun on the new golden.

Baseline (unmutated release, `testpar --profile release -p mc-server -p mc-core`): 229 passed, 112 failed. A classified run (`cargo test --release --no-fail-fast`, 208 binaries and tests) shows 112 panics: 101 are missing goldens (`cannot read golden file`), and 11 are real or golden-content failures:
- `oracle_cmds3`: 1-ulp float mismatch at tick 71 (`0.015064835706459008` vs `...006`).
- `oracle_soak`: tick 32720, entity 28507 x `270.50020339556727` vs `270.4821451179007`.
- `oracle_naturaljockey` (golden non-deterministic, see above).
- `oracle_protect`, `oracle_skeleton`, `oracle_farmland`, `oracle_namedkill`, `oracle_adventure`, `oracle_survival` (hazards), `oracle_wolves`: mismatches in packets or entity state (the detail is in the log, not classified further).
- `mc-core` `oracle_d172_nbt::d172_mobs_round_trip_like_the_original`, and `worldspawnernbt.golden: the golden holds entities` (a golden-content check, not a mismatch).

Valid kills after this baseline (attribution as in the table above, using the classified baseline; 56 binaries FAIL):

| Mutant file | Killed | Valid | Tainted | Note |
|---|---|---|---|---|
| D208 | 28 | 3 | 25 | 25 killed through `oracle_cmds3` (baseline FAIL) |
| D196 | 28 | 13 | 15 | the rest through baseline-FAIL tests |
| D197 | 38 | 4 | 34 | |
| D193 | 47 | 0 | 47 | all through `oracle_adventure` (baseline FAIL) |
| D199 | 1 | 1 | 0 | the file has one mutant |

So D208, D196, D197 and D193 still have no valid survivor lists: a tainted kill hides a survivor from a passing test. The fix is to exclude the baseline-FAIL binaries from `--test` (or repair their goldens/data) and rerun. D193 needs `oracle_adventure` fixed first.
## GCP VM (2026-10-15, 48 vCPU, Linux)

All survivors below are with the test file's baseline passing. Platform failures (`testpar`, 18 of 604) are listed in `docs/CLOUD.md`; the files that contain them were left out of the sweep.

Sweep: the `tests/mutants/*.py` files that map to an oracle test file (map from `docs/DECISIONS.md` and the file names), run with `mutate.py --test ... -n 10 --recheck` in three lanes (worktree bases 0, 10, 20). Before each file its `--test` list runs unmutated (`cargo test --release -q`); a file with a failing baseline would be marked BASELINE-FAIL and not mutated. None failed. Sixteen files finished in earlier runs of this sweep (D106, D107, D108, D109, D110, D112, D113, D115, D116, D118, D124, D127, D133, D135, D138, D143); their tests passed in the release `testpar` run below, so they were kept, not rerun. D107 (7 SKIP) and D135 (13 SKIP) have stale mutant lines whose `old` text no longer occurs; those need the mutant file regenerated.

Not run on the VM: `D120_skeleton` and `D192c_soak` (their test files `oracle_skeleton` and `oracle_soak` fail on the VM, see the testpar failures below); `D180_flow`, `D184`, `D193`, `D195`, `D196`, `D197`, `D199`, `D204`, `D208`, `D210`, `D217`, `R4_perf`, `rerun_survivors` (no oracle test file mapped; skipped rather than guessed); `D183_pvp2` (no test mapping in `docs/DECISIONS.md`).

| file | killed | survived | skip | compile-error | flaky after recheck |
|---|---|---|---|---|---|
| D106_orbs | 22 | 8 | 0 | 0 | 0 |
| D107_tempt | 7 | 9 | 7 | 0 | 0 |
| D108_spawning | 21 | 7 | 1 | 0 | 0 |
| D109_attack | 13 | 10 | 6 | 0 | 0 |
| D110_breed | 14 | 5 | 5 | 0 | 0 |
| D112_shear | 19 | 4 | 2 | 0 | 0 |
| D113_signs | 30 | 7 | 2 | 1 | 0 |
| D115_doors | 23 | 14 | 2 | 1 | 0 |
| D116_bow | 19 | 5 | 3 | 0 | 0 |
| D117_zombies | 19 | 10 | 11 | 0 | 0 |
| D118_blocks2 | 15 | 9 | 0 | 0 | 0 |
| D122_creeper | 11 | 5 | 6 | 0 | 0 |
| D124_dispensers | 14 | 7 | 0 | 0 | 0 |
| D125_beds | 16 | 12 | 2 | 0 | 0 |
| D127_walk | 6 | 24 | 0 | 0 | 0 |
| D128_survival | 18 | 10 | 2 | 0 | 0 |
| D133_nightspawn | 5 | 19 | 6 | 0 | 0 |
| D134_mining | 17 | 10 | 3 | 0 | 0 |
| D135_placeblocks | 9 | 2 | 13 | 0 | 0 |
| D136_useair | 7 | 4 | 1 | 0 | 0 |
| D138_placement2 | 4 | 8 | 0 | 0 | 0 |
| D141_throw | 15 | 12 | 5 | 0 | 0 |
| D143_wolves_horses_mooshrooms | 6 | 23 | 1 | 0 | 0 |
| D145_buckets_tools | 2 | 24 | 4 | 0 | 0 |
| D147_block_entities | 5 | 19 | 4 | 0 | 0 |
| D148_status_effects | 12 | 16 | 2 | 0 | 0 |
| D156_portal_travel | 20 | 9 | 1 | 0 | 0 |
| D156_recheck17 | 1 | 0 | 0 | 0 | 0 |
| D156_survivors | 1 | 9 | 1 | 0 | 0 |
| D157_golems | 18 | 12 | 0 | 0 | 0 |
| D157_survivors | 0 | 12 | 0 | 0 | 0 |
| D158_nether_mobs | 12 | 17 | 1 | 0 | 0 |
| D158_survivors | 2 | 16 | 1 | 0 | 0 |
| D160_survivors | 0 | 22 | 0 | 0 | 0 |
| D160_vehicles | 5 | 25 | 0 | 0 | 0 |
| D162_potions | 19 | 10 | 0 | 1 | 0 |
| D162_survivors | 0 | 10 | 0 | 1 | 0 |
| D164_anvil | 14 | 14 | 1 | 1 | 0 |
| D164_anvil_survivors | 0 | 14 | 1 | 1 | 0 |
| D164_hanging | 21 | 7 | 2 | 0 | 0 |
| D164_hanging_survivors | 1 | 7 | 0 | 0 | 0 |
| D167_horseinv | 8 | 12 | 0 | 0 | 0 |
| D167_horsemenu | 3 | 0 | 0 | 0 | 0 |
| D172_mobs | 9 | 11 | 0 | 0 | 0 |
| D172_rest | 2 | 3 | 0 | 0 | 0 |
| D183_pvp | 7 | 3 | 1 | 0 | 0 |
| D183_pvp2 | 5 | 3 | 2 | 0 | 0 |
| D186_caveegg | 1 | 0 | 0 | 0 | 0 |
| D187 | 10 | 8 | 2 | 0 | 0 |
| D194 | 12 | 12 | 0 | 0 | 0 |
| D200 | 24 | 4 | 0 | 0 | 0 |
| D201 | 6 | 2 | 0 | 0 | 0 |
| D203 | 28 | 27 | 0 | 0 | 0 |

Survivors (mutant index in the file's MUTS list, source file:line of the mutated text, first match):

- **D106_orbs**: 1 crates/mc-core/src/world/orbs.rs:28; 4 crates/mc-core/src/world/orbs.rs:30; 5 crates/mc-core/src/world/orbs.rs:35; 6 crates/mc-core/src/world/orbs.rs:42; 12 crates/mc-core/src/world/orbs.rs:87; 13 crates/mc-core/src/world/orbs.rs:89; 20 crates/mc-core/src/world/orbs.rs:159; 21 crates/mc-core/src/world/orbs.rs:160
- **D107_tempt**: 1 crates/mc-core/src/world/mobs.rs:3290; 8 crates/mc-core/src/world/mobs.rs:2860; 9 crates/mc-core/src/world/mobs.rs:3474; 10 crates/mc-core/src/world/mobs.rs:3476; 11 crates/mc-core/src/world/mobs.rs:3509; 12 crates/mc-core/src/world/mobs.rs:3027; 13 crates/mc-core/src/world/mobs.rs:1936; 16 crates/mc-core/src/world/mobs.rs:2452; 20 crates/mc-core/src/world/ai.rs:391
- **D108_spawning**: 2 crates/mc-core/src/world/spawner.rs:38; 3 crates/mc-core/src/world/spawner.rs:36; 16 crates/mc-core/src/world/spawner.rs:328; 17 crates/mc-core/src/world/spawner.rs:352; 19 crates/mc-core/src/world/spawner.rs:394; 22 crates/mc-core/src/world/spawner.rs:399; 27 crates/mc-core/src/world/mobs.rs:1439
- **D109_attack**: 0 crates/mc-core/src/world/combat.rs:585; 1 crates/mc-core/src/world/combat.rs:70; 2 crates/mc-core/src/world/combat.rs:102; 5 crates/mc-core/src/world/combat.rs:208; 10 crates/mc-core/src/world/mobs.rs:489; 11 crates/mc-core/src/world/mobs.rs:493; 14 crates/mc-core/src/world/mobs.rs:541; 15 crates/mc-core/src/world/mobs.rs:532; 17 crates/mc-core/src/world/mobs.rs:1716; 27 crates/mc-server/src/interact.rs:167
- **D110_breed**: 5 crates/mc-core/src/world/mobs.rs:3085; 6 crates/mc-core/src/world/mobs.rs:3112; 17 crates/mc-core/src/world/mobs.rs:3248; 18 crates/mc-core/src/world/mobs.rs:3405; 20 crates/mc-core/src/world/mobs.rs:3157
- **D112_shear**: 3 crates/mc-core/src/world/combat.rs:288; 15 crates/mc-core/src/world/combat.rs:335; 19 crates/mc-core/src/world/combat.rs:196; 20 crates/mc-core/src/world/combat.rs:197
- **D113_signs**: 4 crates/mc-core/src/world/signs.rs:14; 7 crates/mc-core/src/world/signs.rs:29; 13 crates/mc-core/src/world/signs.rs:42; 32 crates/mc-core/src/world/signs.rs:129; 33 crates/mc-core/src/world/signs.rs:129; 34 crates/mc-core/src/world/signs.rs:132; 35 crates/mc-core/src/world/signs.rs:135
- **D115_doors**: 0 crates/mc-core/src/world/liquid.rs:104; 1 crates/mc-core/src/world/liquid.rs:104; 2 crates/mc-core/src/world/liquid.rs:106; 3 crates/mc-core/src/world/liquid.rs:106; 7 crates/mc-core/src/world/mobs.rs:1431; 8 crates/mc-core/src/world/redstone_io.rs:24; 9 crates/mc-core/src/world/redstone_io.rs:27; 11 crates/mc-core/src/world/redstone_io.rs:40; 14 crates/mc-core/src/world/redstone_io.rs:40; 18 crates/mc-core/src/world/redstone_io.rs:67; 19 crates/mc-core/src/world/redstone_io.rs:67; 27 crates/mc-core/src/world/redstone_io.rs:227; 35 crates/mc-core/src/world/redstone_io.rs:260; 36 crates/mc-core/src/world/redstone_io.rs:260
- **D116_bow**: 0 crates/mc-core/src/world/projectiles.rs:949; 11 crates/mc-core/src/world/projectiles.rs:477; 12 crates/mc-core/src/world/projectiles.rs:507; 21 crates/mc-core/src/world/mobs.rs:205; 22 crates/mc-core/src/world/mobs.rs:207
- **D117_zombies**: 2 crates/mc-core/src/world/combat.rs:91; 8 crates/mc-core/src/world/targets.rs:47; 9 crates/mc-core/src/world/targets.rs:54; 10 crates/mc-core/src/world/targets.rs:73; 11 crates/mc-core/src/world/targets.rs:74; 12 crates/mc-core/src/world/targets.rs:75; 18 crates/mc-core/src/world/targets.rs:145; 25 crates/mc-core/src/world/targets.rs:269; 30 crates/mc-core/src/world/targets.rs:344; 33 crates/mc-core/src/world/targets.rs:387
- **D118_blocks2**: 1 crates/mc-core/src/world/redstone.rs:1209; 6 crates/mc-core/src/world/redstone_io.rs:456; 11 crates/mc-core/src/world/block_use.rs:14; 13 crates/mc-core/src/world/block_use.rs:53; 15 crates/mc-core/src/world/block_use.rs:102; 19 crates/mc-core/src/world/block_use.rs:145; 20 crates/mc-core/src/world/liquid.rs:162; 22 crates/mc-core/src/world/block_use.rs:163; 23 crates/mc-server/src/interact.rs:701
- **D122_creeper**: 1 crates/mc-core/src/world/mobs.rs:2957; 8 crates/mc-core/src/world/mobs.rs:2861; 9 crates/mc-core/src/world/targets.rs:51; 15 crates/mc-server/src/tracker.rs:867; 17 crates/mc-core/src/world/combat.rs:479
- **D124_dispensers**: 0 crates/mc-core/src/menu.rs:114; 1 crates/mc-core/src/menu.rs:115; 4 crates/mc-core/src/world/hoppers.rs:151; 5 crates/mc-core/src/world/hoppers.rs:152; 6 crates/mc-core/src/world/hoppers.rs:152; 7 crates/mc-core/src/world/hoppers.rs:153; 8 crates/mc-core/src/world/hoppers.rs:157
- **D125_beds**: 0 crates/mc-core/src/entity_nbt.rs:1266; 1 crates/mc-core/src/entity_nbt.rs:1275; 2 crates/mc-core/src/entity_nbt.rs:1348; 3 crates/mc-core/src/world/beds.rs:31; 4 crates/mc-core/src/world/beds.rs:40; 6 crates/mc-core/src/world/beds.rs:50; 7 crates/mc-core/src/world/beds.rs:64; 9 crates/mc-core/src/world/beds.rs:78; 11 crates/mc-core/src/world/beds.rs:86; 19 crates/mc-core/src/world/players.rs:210; 23 crates/mc-server/src/lib.rs:521; 26 crates/mc-server/src/respawn.rs:129
- **D127_walk**: 1 crates/mc-core/src/world/entities.rs:1056; 2 crates/mc-core/src/world/mobs.rs:825; 4 crates/mc-core/src/world/mobs.rs:1044; 6 crates/mc-core/src/world/players.rs:307; 8 crates/mc-core/src/world/walk.rs:46; 11 crates/mc-core/src/world/walk.rs:89; 12 crates/mc-core/src/world/walk.rs:91; 13 crates/mc-core/src/world/walk.rs:94; 14 crates/mc-core/src/world/walk.rs:100; 15 crates/mc-core/src/world/walk.rs:104; 16 crates/mc-core/src/world/walk.rs:111; 17 crates/mc-core/src/world/walk.rs:148; 18 crates/mc-core/src/world/walk.rs:158; 19 crates/mc-core/src/world/walk.rs:162; 20 crates/mc-core/src/world/walk.rs:169; 21 crates/mc-core/src/world/walk.rs:185; 22 crates/mc-core/src/world/walk.rs:190; 23 crates/mc-core/src/world/walk.rs:195; 24 crates/mc-core/src/world/walk.rs:198; 25 crates/mc-core/src/world/walk.rs:200; 26 crates/mc-core/src/world/walk.rs:204; 27 crates/mc-core/src/world/walk.rs:204; 28 crates/mc-core/src/world/walk.rs:159; 29 crates/mc-core/src/world/walk.rs:220
- **D128_survival**: 6 crates/mc-core/src/world/hazards.rs:262; 7 crates/mc-core/src/world/hazards.rs:267; 11 crates/mc-core/src/world/hazards.rs:311; 12 crates/mc-core/src/world/hazards.rs:354; 14 crates/mc-core/src/world/hazards.rs:384; 21 crates/mc-core/src/world/hazards.rs:460; 22 crates/mc-core/src/world/hazards.rs:500; 24 crates/mc-core/src/world/items.rs:51; 27 crates/mc-core/src/world/mobs.rs:297; 29 crates/mc-core/src/world/players.rs:73
- **D133_nightspawn**: 0 crates/mc-core/src/nbt.rs:382; 1 crates/mc-core/src/world/mobs.rs:1732; 8 crates/mc-core/src/world/monsters.rs:107; 10 crates/mc-core/src/world/monsters.rs:194; 12 crates/mc-core/src/world/monsters.rs:327; 13 crates/mc-core/src/world/monsters.rs:145; 14 crates/mc-core/src/world/monsters.rs:502; 15 crates/mc-core/src/world/monsters.rs:541; 16 crates/mc-core/src/world/monsters.rs:586; 17 crates/mc-core/src/world/monsters.rs:639; 18 crates/mc-core/src/world/monsters.rs:742; 19 crates/mc-core/src/world/old_ai.rs:98; 20 crates/mc-core/src/world/old_ai.rs:158; 21 crates/mc-core/src/world/old_ai.rs:220; 23 crates/mc-core/src/world/old_ai.rs:325; 26 crates/mc-core/src/world/old_ai.rs:530; 27 crates/mc-core/src/world/old_ai.rs:570; 28 crates/mc-core/src/world/old_ai.rs:615; 29 crates/mc-core/src/world/old_ai.rs:670
- **D134_mining**: 10 crates/mc-core/src/world/entities.rs:1553; 13 crates/mc-core/src/world/entities.rs:1556; 14 crates/mc-core/src/world/entities.rs:1557; 15 crates/mc-core/src/world/entities.rs:1558; 16 crates/mc-core/src/world/entities.rs:1559; 17 crates/mc-core/src/world/entities.rs:1560; 18 crates/mc-core/src/world/entities.rs:1561; 19 crates/mc-core/src/world/entities.rs:1562; 21 crates/mc-core/src/world/entities.rs:1564; 22 crates/mc-core/src/world/entities.rs:1565
- **D135_placeblocks**: 12 crates/mc-core/src/world/mining.rs:1512; 23 crates/mc-core/src/world/mining.rs:1556
- **D136_useair**: 0 crates/mc-core/src/world/players.rs:195; 2 crates/mc-core/src/world/players.rs:196; 10 crates/mc-server/src/interact.rs:633; 11 crates/mc-server/src/interact.rs:633
- **D138_placement2**: 0 crates/mc-core/src/world/pistons.rs:159; 1 crates/mc-core/src/world/pistons.rs:160; 3 crates/mc-core/src/world/pistons.rs:205; 4 crates/mc-core/src/world/pistons.rs:206; 5 crates/mc-core/src/world/pistons.rs:206; 6 crates/mc-core/src/world/random_ticks.rs:71; 7 crates/mc-core/src/world/random_ticks.rs:71; 11 crates/mc-core/src/world/redstone.rs:1252
- **D141_throw**: 0 crates/mc-core/src/world/projectiles.rs:129; 2 crates/mc-core/src/world/projectiles.rs:198; 3 crates/mc-core/src/world/projectiles.rs:209; 4 crates/mc-core/src/world/projectiles.rs:213; 6 crates/mc-core/src/world/projectiles.rs:223; 9 crates/mc-core/src/world/projectiles.rs:246; 10 crates/mc-core/src/world/projectiles.rs:247; 17 crates/mc-core/src/world/projectiles.rs:298; 19 crates/mc-core/src/world/projectiles.rs:303; 22 crates/mc-core/src/world/projectiles.rs:370; 25 crates/mc-core/src/world/projectiles.rs:386; 30 crates/mc-core/src/world/projectiles.rs:267
- **D143_wolves_horses_mooshrooms**: 0 crates/mc-core/src/world/pets.rs:104; 1 crates/mc-core/src/world/pets.rs:107; 2 crates/mc-core/src/world/pets.rs:107; 3 crates/mc-core/src/world/pets.rs:261; 4 crates/mc-core/src/world/pets.rs:261; 5 crates/mc-core/src/world/pets.rs:392; 6 crates/mc-core/src/world/pets.rs:392; 7 crates/mc-core/src/world/pets.rs:419; 9 crates/mc-core/src/world/horses.rs:57; 11 crates/mc-core/src/world/horses.rs:136; 12 crates/mc-core/src/world/horses.rs:189; 13 crates/mc-core/src/world/horses.rs:228; 14 crates/mc-core/src/world/horses.rs:278; 18 crates/mc-core/src/world/spawner.rs:313; 19 crates/mc-core/src/world/combat.rs:105; 20 crates/mc-core/src/world/pets.rs:22; 21 crates/mc-core/src/world/pets.rs:89; 22 crates/mc-core/src/world/pets.rs:167; 23 crates/mc-core/src/world/pets.rs:215; 24 crates/mc-core/src/world/pets.rs:8; 25 crates/mc-core/src/world/pets.rs:291; 26 crates/mc-core/src/world/pets.rs:349; 27 crates/mc-core/src/world/pets.rs:441
- **D145_buckets_tools**: 0 crates/mc-core/src/world/explosion.rs:86; 1 crates/mc-core/src/world/explosion.rs:295; 4 crates/mc-core/src/world/tools.rs:29; 5 crates/mc-core/src/world/tools.rs:36; 6 crates/mc-core/src/world/tools.rs:47; 7 crates/mc-core/src/world/tools.rs:52; 8 crates/mc-core/src/world/tools.rs:59; 9 crates/mc-core/src/world/tools.rs:72; 10 crates/mc-core/src/world/tools.rs:79; 11 crates/mc-core/src/world/tools.rs:86; 12 crates/mc-core/src/world/tools.rs:88; 13 crates/mc-core/src/world/tools.rs:91; 14 crates/mc-core/src/world/tools.rs:95; 15 crates/mc-core/src/world/tools.rs:105; 17 crates/mc-core/src/world/tools.rs:113; 18 crates/mc-core/src/world/tools.rs:123; 22 crates/mc-core/src/world/tools.rs:146; 23 crates/mc-core/src/world/tools.rs:181; 24 crates/mc-core/src/world/tools.rs:146; 25 crates/mc-core/src/world/tools.rs:204; 26 crates/mc-core/src/world/tools.rs:216; 27 crates/mc-server/src/interact.rs:581; 28 crates/mc-server/src/interact.rs:683; 29 crates/mc-server/src/interact.rs:683
- **D147_block_entities**: 0 crates/mc-core/src/chunk.rs:980; 1 crates/mc-core/src/chunk.rs:981; 2 crates/mc-core/src/chunk.rs:981; 3 crates/mc-core/src/chunk.rs:982; 4 crates/mc-core/src/chunk.rs:983; 5 crates/mc-core/src/chunk.rs:983; 6 crates/mc-core/src/chunk.rs:987; 7 crates/mc-core/src/chunk.rs:983; 8 crates/mc-core/src/chunk.rs:983; 9 crates/mc-core/src/chunk.rs:989; 10 crates/mc-core/src/chunk.rs:983; 11 crates/mc-core/src/chunk.rs:983; 12 crates/mc-core/src/chunk.rs:991; 14 crates/mc-core/src/world/block_entities.rs:168; 17 crates/mc-core/src/world/block_entities.rs:194; 18 crates/mc-core/src/world/block_entities.rs:194; 19 crates/mc-core/src/world/block_entities.rs:195; 26 crates/mc-core/src/world/entities.rs:1103; 27 crates/mc-core/src/world/entities.rs:1030
- **D148_status_effects**: 0 crates/mc-core/src/world/effects.rs:33; 1 crates/mc-core/src/world/effects.rs:39; 2 crates/mc-core/src/world/effects.rs:46; 3 crates/mc-core/src/world/effects.rs:52; 5 crates/mc-core/src/world/effects.rs:78; 7 crates/mc-core/src/world/effects.rs:113; 8 crates/mc-core/src/world/effects.rs:164; 9 crates/mc-core/src/world/effects.rs:186; 10 crates/mc-core/src/world/effects.rs:188; 13 crates/mc-core/src/world/effects.rs:309; 14 crates/mc-core/src/world/effects.rs:316; 19 crates/mc-core/src/world/effects.rs:427; 21 crates/mc-core/src/world/effects.rs:462; 22 crates/mc-core/src/world/effects.rs:472; 23 crates/mc-core/src/world/effects.rs:503; 24 crates/mc-core/src/world/mining.rs:69
- **D156_portal_travel**: 1 crates/mc-core/src/world/dimension.rs:128; 2 crates/mc-core/src/world/dimension.rs:148; 6 crates/mc-core/src/world/portal.rs:254; 9 crates/mc-core/src/world/portal.rs:309; 13 crates/mc-core/src/world/portal.rs:370; 14 crates/mc-core/src/world/portal.rs:388; 15 crates/mc-core/src/world/portal.rs:403; 18 crates/mc-core/src/world/portal.rs:255; 19 crates/mc-core/src/world/portal.rs:271
- **D156_survivors**: 0 crates/mc-core/src/world/dimension.rs:128; 1 crates/mc-core/src/world/dimension.rs:148; 2 crates/mc-core/src/world/portal.rs:254; 3 crates/mc-core/src/world/portal.rs:309; 5 crates/mc-core/src/world/portal.rs:370; 6 crates/mc-core/src/world/portal.rs:388; 7 crates/mc-core/src/world/portal.rs:403; 9 crates/mc-core/src/world/portal.rs:255; 10 crates/mc-core/src/world/portal.rs:271
- **D157_golems**: 2 crates/mc-core/src/world/golems.rs:479; 3 crates/mc-core/src/world/golems.rs:482; 5 crates/mc-core/src/world/golems.rs:493; 10 crates/mc-core/src/world/golems.rs:483; 11 crates/mc-core/src/world/golems.rs:519; 12 crates/mc-core/src/world/golems.rs:523; 14 crates/mc-core/src/world/golems.rs:547; 17 crates/mc-core/src/world/mobs.rs:2027; 18 crates/mc-core/src/world/mobs.rs:3531; 20 crates/mc-core/src/world/projectiles.rs:301; 26 crates/mc-core/src/world/zombies.rs:194; 29 crates/mc-core/src/world/zombies.rs:211
- **D157_survivors**: 0 crates/mc-core/src/world/golems.rs:479; 1 crates/mc-core/src/world/golems.rs:482; 2 crates/mc-core/src/world/golems.rs:493; 3 crates/mc-core/src/world/golems.rs:483; 4 crates/mc-core/src/world/golems.rs:519; 5 crates/mc-core/src/world/golems.rs:523; 6 crates/mc-core/src/world/golems.rs:547; 7 crates/mc-core/src/world/mobs.rs:2027; 8 crates/mc-core/src/world/mobs.rs:3531; 9 crates/mc-core/src/world/projectiles.rs:301; 10 crates/mc-core/src/world/zombies.rs:194; 11 crates/mc-core/src/world/zombies.rs:211
- **D158_nether_mobs**: 0 crates/mc-core/src/entity.rs:2438; 1 crates/mc-core/src/entity_nbt.rs:775; 2 crates/mc-core/src/entity_nbt.rs:792; 7 crates/mc-core/src/world/nether_mobs.rs:115; 8 crates/mc-core/src/world/nether_mobs.rs:136; 11 crates/mc-core/src/world/nether_mobs.rs:198; 13 crates/mc-core/src/world/nether_mobs.rs:238; 15 crates/mc-core/src/world/nether_mobs.rs:294; 16 crates/mc-core/src/world/nether_mobs.rs:310; 17 crates/mc-core/src/world/nether_mobs.rs:333; 18 crates/mc-core/src/world/nether_mobs.rs:351; 19 crates/mc-core/src/world/nether_mobs.rs:373; 22 crates/mc-core/src/world/nether_mobs.rs:430; 26 crates/mc-core/src/world/nether_mobs.rs:593; 27 crates/mc-core/src/world/nether_mobs.rs:615; 28 crates/mc-core/src/world/nether_mobs.rs:630; 29 crates/mc-core/src/world/spawner.rs:384
- **D158_survivors**: 0 crates/mc-core/src/entity.rs:2438; 1 crates/mc-core/src/entity_nbt.rs:775; 2 crates/mc-core/src/entity_nbt.rs:792; 6 crates/mc-core/src/world/nether_mobs.rs:115; 7 crates/mc-core/src/world/nether_mobs.rs:136; 8 crates/mc-core/src/world/nether_mobs.rs:198; 9 crates/mc-core/src/world/nether_mobs.rs:238; 10 crates/mc-core/src/world/nether_mobs.rs:294; 11 crates/mc-core/src/world/nether_mobs.rs:310; 12 crates/mc-core/src/world/nether_mobs.rs:333; 13 crates/mc-core/src/world/nether_mobs.rs:351; 14 crates/mc-core/src/world/nether_mobs.rs:373; 15 crates/mc-core/src/world/nether_mobs.rs:430; 16 crates/mc-core/src/world/nether_mobs.rs:593; 17 crates/mc-core/src/world/nether_mobs.rs:615; 18 crates/mc-core/src/world/nether_mobs.rs:630
- **D160_survivors**: 0 crates/mc-core/src/entity.rs:664; 1 crates/mc-core/src/entity_nbt.rs:1065; 2 crates/mc-core/src/world/boats.rs:5; 3 crates/mc-core/src/world/boats.rs:100; 4 crates/mc-core/src/world/boats.rs:264; 5 crates/mc-core/src/world/boats.rs:309; 6 crates/mc-core/src/world/boats.rs:375; 7 crates/mc-core/src/world/entities.rs:560; 8 crates/mc-core/src/world/explosion.rs:789; 9 crates/mc-core/src/world/rails.rs:460; 10 crates/mc-core/src/world/vehicles.rs:140; 11 crates/mc-core/src/world/vehicles.rs:338; 12 crates/mc-core/src/world/vehicles.rs:426; 13 crates/mc-core/src/world/vehicles.rs:475; 14 crates/mc-core/src/world/vehicles.rs:573; 15 crates/mc-core/src/world/vehicles.rs:618; 16 crates/mc-core/src/world/vehicles.rs:650; 17 crates/mc-core/src/world/vehicles.rs:705; 18 crates/mc-core/src/world/vehicles.rs:754; 19 crates/mc-core/src/world/vehicles.rs:901; 20 crates/mc-core/src/world/vehicles.rs:933; 21 crates/mc-server/src/handler.rs:172
- **D160_vehicles**: 0 crates/mc-core/src/entity.rs:664; 1 crates/mc-core/src/entity_nbt.rs:1065; 2 crates/mc-core/src/world/boats.rs:5; 3 crates/mc-core/src/world/boats.rs:100; 4 crates/mc-core/src/world/boats.rs:137; 5 crates/mc-core/src/world/boats.rs:194; 6 crates/mc-core/src/world/boats.rs:264; 7 crates/mc-core/src/world/boats.rs:309; 8 crates/mc-core/src/world/boats.rs:375; 10 crates/mc-core/src/world/entities.rs:560; 11 crates/mc-core/src/world/explosion.rs:789; 12 crates/mc-core/src/world/rails.rs:460; 13 crates/mc-core/src/world/vehicles.rs:140; 14 crates/mc-core/src/world/vehicles.rs:205; 15 crates/mc-core/src/world/vehicles.rs:338; 16 crates/mc-core/src/world/vehicles.rs:426; 17 crates/mc-core/src/world/vehicles.rs:475; 19 crates/mc-core/src/world/vehicles.rs:573; 20 crates/mc-core/src/world/vehicles.rs:618; 21 crates/mc-core/src/world/vehicles.rs:650; 22 crates/mc-core/src/world/vehicles.rs:705; 23 crates/mc-core/src/world/vehicles.rs:754; 25 crates/mc-core/src/world/vehicles.rs:901; 26 crates/mc-core/src/world/vehicles.rs:933; 28 crates/mc-server/src/handler.rs:172
- **D162_potions**: 0 crates/mc-core/src/chunk.rs:834; 2 crates/mc-core/src/menu.rs:727; 3 crates/mc-core/src/menu.rs:931; 7 crates/mc-core/src/potion.rs:172; 9 crates/mc-core/src/potion.rs:196; 10 crates/mc-core/src/potion.rs:261; 12 crates/mc-core/src/potion.rs:371; 14 crates/mc-core/src/world/brewing.rs:81; 16 crates/mc-core/src/world/brewing.rs:174; 19 crates/mc-core/src/world/brewing.rs:254
- **D162_survivors**: 0 crates/mc-core/src/chunk.rs:834; 1 crates/mc-core/src/menu.rs:727; 2 crates/mc-core/src/menu.rs:931; 4 crates/mc-core/src/potion.rs:172; 5 crates/mc-core/src/potion.rs:196; 6 crates/mc-core/src/potion.rs:261; 7 crates/mc-core/src/potion.rs:371; 8 crates/mc-core/src/world/brewing.rs:81; 9 crates/mc-core/src/world/brewing.rs:174; 10 crates/mc-core/src/world/brewing.rs:254
- **D164_anvil**: 2 crates/mc-core/src/anvil.rs:101; 4 crates/mc-core/src/anvil.rs:177; 7 crates/mc-core/src/anvil.rs:242; 9 crates/mc-core/src/anvil.rs:272; 10 crates/mc-core/src/anvil.rs:295; 12 crates/mc-core/src/anvil.rs:337; 14 crates/mc-core/src/menu.rs:348; 21 crates/mc-core/src/world/anvil.rs:50; 22 crates/mc-core/src/world/anvil.rs:91; 23 crates/mc-core/src/world/drops.rs:173; 24 crates/mc-core/src/world/entities.rs:640; 25 crates/mc-core/src/world/entities.rs:841; 26 crates/mc-core/src/world/items.rs:379; 28 crates/mc-server/src/menu_net.rs:72
- **D164_anvil_survivors**: 2 crates/mc-core/src/anvil.rs:101; 3 crates/mc-core/src/anvil.rs:177; 4 crates/mc-core/src/anvil.rs:242; 5 crates/mc-core/src/anvil.rs:272; 6 crates/mc-core/src/anvil.rs:295; 7 crates/mc-core/src/anvil.rs:337; 8 crates/mc-core/src/menu.rs:348; 9 crates/mc-core/src/world/anvil.rs:50; 10 crates/mc-core/src/world/anvil.rs:91; 11 crates/mc-core/src/world/drops.rs:173; 12 crates/mc-core/src/world/entities.rs:640; 13 crates/mc-core/src/world/entities.rs:841; 14 crates/mc-core/src/world/items.rs:379; 15 crates/mc-server/src/menu_net.rs:72
- **D164_hanging**: 5 crates/mc-core/src/entity.rs:893; 11 crates/mc-core/src/entity.rs:2783; 17 crates/mc-core/src/world/hanging.rs:36; 18 crates/mc-core/src/world/hanging.rs:42; 24 crates/mc-core/src/world/hanging.rs:171; 26 crates/mc-core/src/world/pistons.rs:416; 28 crates/mc-server/src/tracker.rs:930
- **D164_hanging_survivors**: 0 crates/mc-core/src/entity.rs:893; 2 crates/mc-core/src/entity.rs:2783; 3 crates/mc-core/src/world/hanging.rs:36; 4 crates/mc-core/src/world/hanging.rs:42; 5 crates/mc-core/src/world/hanging.rs:171; 6 crates/mc-core/src/world/pistons.rs:416; 7 crates/mc-server/src/tracker.rs:930
- **D167_horseinv**: 1 crates/mc-core/src/menu.rs:992; 2 crates/mc-core/src/world/horse_inv.rs:14; 3 crates/mc-core/src/world/horse_inv.rs:24; 4 crates/mc-core/src/world/horse_inv.rs:31; 5 crates/mc-core/src/world/horse_inv.rs:77; 7 crates/mc-core/src/world/horse_inv.rs:104; 9 crates/mc-core/src/world/horse_inv.rs:153; 10 crates/mc-core/src/world/horse_inv.rs:180; 11 crates/mc-core/src/world/horse_inv.rs:192; 12 crates/mc-core/src/world/horse_inv.rs:204; 16 crates/mc-core/src/world/horses.rs:374; 17 crates/mc-server/src/menu_net.rs:87
- **D172_mobs**: 0 crates/mc-core/src/block_entity.rs:64; 1 crates/mc-core/src/block_entity.rs:86; 2 crates/mc-core/src/block_entity.rs:458; 5 crates/mc-core/src/world/mob_spawner.rs:92; 8 crates/mc-core/src/world/mob_spawner.rs:135; 10 crates/mc-core/src/world/silverfish.rs:16; 12 crates/mc-core/src/world/silverfish.rs:61; 14 crates/mc-core/src/world/silverfish.rs:79; 15 crates/mc-core/src/world/silverfish.rs:87; 17 crates/mc-core/src/world/silverfish.rs:112; 18 crates/mc-core/src/world/spawn_eggs.rs:74
- **D172_rest**: 0 crates/mc-core/src/block_entity.rs:64; 1 crates/mc-core/src/block_entity.rs:86; 4 crates/mc-core/src/world/spawn_eggs.rs:74
- **D183_pvp**: 1 crates/mc-core/src/world/hazards.rs:118; 8 crates/mc-core/src/world/mining.rs:1863; 9 crates/mc-core/src/world/mining.rs:1864
- **D183_pvp2**: 0 crates/mc-core/src/world/combat.rs:68; 1 crates/mc-core/src/world/combat.rs:68; 9 crates/mc-server/src/lib.rs:589
- **D187**: 0 crates/client/src/mining.rs:171; 1 crates/mc-core/src/world/drops.rs:288; 4 crates/mc-core/src/world/drops.rs:425; 13 crates/mc-core/src/world/mining.rs:75; 14 crates/mc-core/src/world/mining.rs:158; 15 crates/mc-core/src/world/mining.rs:437; 16 crates/mc-core/src/world/mining.rs:465; 17 crates/mc-core/src/world/mining.rs:475
- **D194**: 4 crates/mc-core/src/world/mining.rs:334; 11 crates/mc-core/src/world/boats.rs:363; 12 crates/mc-core/src/world/brewing.rs:189; 13 crates/mc-core/src/world/maps.rs:288; 14 crates/mc-core/src/world/pig_ride.rs:170; 15 crates/mc-core/src/world/potions.rs:39; 16 crates/mc-core/src/world/potions.rs:40; 17 crates/mc-core/src/world/tools.rs:16; 18 crates/mc-core/src/world/tools.rs:16; 19 crates/mc-core/src/world/tools.rs:121; 22 crates/mc-core/src/world/maps.rs:298; 23 crates/mc-core/src/world/tools.rs:15
- **D200**: 11 crates/mc-core/src/world/lightning.rs:113; 12 crates/mc-core/src/world/lightning.rs:129; 16 crates/mc-core/src/world/lightning.rs:163; 24 crates/mc-core/src/world/spawner.rs:60
- **D201**: 5 crates/mc-core/src/world/boats.rs:243; 6 crates/mc-core/src/world/boats.rs:246
- **D203**: 0 crates/mc-core/src/world/fireworks.rs:46; 5 crates/mc-core/src/world/projectiles.rs:741; 14 crates/mc-core/src/world/combat.rs:509; 15 crates/mc-core/src/world/combat.rs:509; 16 crates/mc-core/src/world/combat.rs:558; 17 crates/mc-core/src/world/combat.rs:512; 18 crates/mc-core/src/world/combat.rs:564; 21 crates/mc-core/src/world/lightning.rs:156; 22 crates/mc-core/src/world/lightning.rs:157; 23 crates/mc-core/src/world/lightning.rs:160; 24 crates/mc-core/src/world/lightning.rs:167; 25 crates/mc-core/src/world/lightning.rs:170; 26 crates/mc-core/src/world/lightning.rs:268; 27 crates/mc-core/src/world/lightning.rs:274; 28 crates/mc-core/src/world/lightning.rs:284; 29 crates/mc-core/src/world/lightning.rs:287; 30 crates/mc-core/src/world/lightning.rs:293; 31 crates/mc-core/src/world/lightning.rs:299; 32 crates/mc-core/src/world/lightning.rs:300; 36 crates/mc-core/src/world/projectiles.rs:969; 39 crates/mc-core/src/world/combat.rs:574; 40 crates/mc-core/src/world/lightning.rs:238; 41 crates/mc-core/src/world/lightning.rs:248; 42 crates/mc-core/src/world/lightning.rs:270; 43 crates/mc-core/src/world/lightning.rs:285; 44 crates/mc-core/src/world/lightning.rs:186; 45 crates/mc-core/src/world/nether_mobs.rs:516

SKIP means the mutant's `old` text no longer occurs once in the current source (stale mutant file); COMPILE-ERROR is a mutant that does not build. Neither counts as killed or survived.

### GCP soaks

- `worldsoak` captured on the VM (5,814,708,706 bytes, sha256 48da16a0e844ff2c..., the determinism check reported `deterministic`), 33 min (01:24 to 01:57 UTC).
- `SOAK_TICKS=300000 cargo test --release -p mc-server --test oracle_soak`: FAILS at tick 32720, entity 28507 field 0: 270.50020339556727 (Rust) vs 270.4821451179007 (golden). The Oracle VM (AMD, Linux) fails at the same tick with the same two values. So the first divergence does not depend on the CPU model (AMD vs Intel); it matches across two Linux hosts and is the open platform-golden question (Linux vs Windows). Not yet checked on Windows.
- `oracle_stormsoak`: passes (1 passed, 8.3 s).


### Failing oracle tests on the VM (not mutants)

The same 18 fail in the release and checked profiles (`oracle_adventure`, `oracle_cmds3`, `oracle_death`, `oracle_farmland`, `oracle_furnace`, `oracle_namedkill`, `oracle_naturaljockey`, `oracle_place`, `oracle_protect`, `oracle_skeleton`, `oracle_soak`, `oracle_survival` hazards, `oracle_wolves`, `oracle_math`, `oracle_packets`, `oracle_strict_trig`, `oracle_d172_nbt`, and the client unit test `a_sandbox_throw_follows_the_original`). Not checked on Windows yet (the local `report.json` is stale), so they are not classed as VM-only yet. Two fail with a golden problem: `worldnaturaljockey` is NON-DETERMINISTIC in the capture on this VM (reran alone, still non-deterministic). `oracle_math` differs only in a NaN sign bit (`ffc00000` golden vs `7fc00000` Rust). `oracle_strict_trig` reports 'java.lang.Math facts changed' (the VM JVM's Math results differ from the recorded facts), which points to a Linux JVM difference, not the Rust code.

## Rerun behind the baseline gate (code 091f89c)

Run with `remote.py mutate ... --vm oracle -n 8 -- --recheck` (plus `--allow-baseline-fail` where noted). `mutate.py` now runs the unmutated `--test` list first and refuses on a failure. The tests excluded by `--allow-baseline-fail` are only the allowlisted platform failures. Every set below was rerun with the gate, and **0 FLAKY, 0 INVALID** in all of them. Each report is on the VM under `~/mcwt/reports/<set>-<timestamp>/`. The timestamps are in the table.

| Set | Tests (`mc-server/` unless noted) | Excluded at baseline | Killed | Survived | Skip | Report |
|---|---|---|---|---|---|---|
| D208 | oracle_cmds, oracle_cmds2, oracle_cmds3, oracle_cmds4, oracle_fixes | oracle_cmds3 (1-ulp) | 7 | 21 | 0 | `D208-20261015-031122` |
| D196 | oracle_farmland, oracle_beaconjump, oracle_netherbed, oracle_bedriding, oracle_eggnamed, oracle_eggdisp, oracle_namedkill, oracle_pvp, oracle_chestmulti, oracle_contags | oracle_farmland, oracle_namedkill | 21 | 7 | 5 | `D196-20261015-031548` |
| D197 | oracle_protect, oracle_thornsmob, oracle_thornskill, oracle_mobnamed, oracle_endbed | oracle_protect | 18 | 20 | 0 | `D197-20261015-032019` |
| D193 | oracle_pvp, oracle_creativeplace, oracle_adventure, oracle_namedcont, oracle_armortag | oracle_adventure | 33 | 14 | 1 | `D193-20261015-032521` |
| D195 | creative_slot, riding_login | none | 10 | 17 | 3 | `D195-20261015-033000` |
| D194 | oracle_creativemine, oracle_creativeuse, oracle_mobhelmets, oracle_cartchest | none | 17 | 7 | 0 | `D194-20261015-033207` |
| D204 | oracle_tntcrater, mc-core/tnt_live_craters | none | 6 | 6 | 0 | `D204-20261015-033441` |
| D210 | oracle_placeframe, oracle_throwarc, nether_spawning_live | none | 14 | 5 | 1 | `D210-20261015-033740` |
| D184 | oracle_dyesheep, oracle_lead, oracle_creepermobs | none | 16 | 16 | 1 | `D184-20261015-034004` |

Only the D208, D196, D197 and D193 numbers replace the earlier tainted ones. Earlier D195, D194, D204, D210 and D184 numbers are re-confirmed with the gate; their survivor sets are unchanged.

Notes:
- The D208 kills counted before are void. Of the earlier 28 kills, only 3 were valid. Now there are 7 kills and 21 survivors, all in the commands and vehicle paths the excluded `oracle_cmds3` would otherwise reach.
- D193's 14 survivors include the adventure-only checks (mutants 1-7, 14-15, 47). Those are unverified because `oracle_adventure` is excluded. It fails at baseline (see the Validity section), so those mutants are not covered by a valid test.
- D196 and D197 exclude farmland, namedkill and protect; mutants only those tests reach are unverified.

### Survivors (mutant id: one-line description)

D208 (21): 0 doFireTick default to false (rules); 1 whitelist insert deleted; 2 fall_distance reset to 0.1; 4 `i > 0` to `i > 1` (jv); 5 `seed` command gating inverted; 6 `players` index 2 to 3; 7 `xp` index 2 to 3; 8 invisibility potion id 14 to 15; 10 selector `r` 3 to 4; 11 parse_int_or default dropped; 14 health clamp condition; 16 doFireTick gate; 18 day time +24000 dropped; 19 `time_of_day == 0` branch; 21 minecart start offset; 22 minecart insert dropped; 23 plate collision ids; 24 `m & 8 == 0` branch; 25 fall_distance reset on a; 26 riding_pitch_delta reset dropped; 27 mob-riding condition.

D196 (7): 11 bat custom name intern branch; 14 `set_block_with_metadata` arguments; 16 mob griefing check negated; 17 `id != 60` farmland check; 18 jump boost amplifier; 22 PathMob custom name intern branch; 23 thorns roll `< 0.15` level scaling.

D197 (20): 0 `enchant_random` seed deleted; 3 armour skip flag; 4 `amount > 0` guard; 7 nether star id 399; 9 modify_on_fire_timer 300; 17 `level > 0` guard; 18 protection cap 25; 20 floor of `var3 * 1.25`; 21 fall branch `ty == 2`; 24 protection `p > 20` clamp; 25 fire protection tick reduction; 27 projectile damage classification; 28 explosive classification; 30 FALL flag; 31 FIRE flag; 32 EXPLOSIVE flag on mob; 33 explosion push through modify_explosion_damage; 34 PROJECTILE flag; 36 lava damage amount 4.0; 37 fire protection on_fire_ticks 160.

D193 (14): 1 `may_build` check dropped; 2 and 3 `id > 0` checks; 4 and 47 breakable-in-adventure check; 5, 6, 7 `harvest || speed > 1.0` (adventure mining); 14, 15 mining gate `can_mine` in adventure; 17 `log_tick` set; 33 open inventory packet display name; 38 kept damage metadata; 41 `world_modification_refused` check removed (the wrong-mode placement).

D195 (17): 0 teleport player condition; 7 drop cooldown `> 0`; 9, 10 `pk.slot < 0` throw test; 14 slot nbt copy; 15 Menu creative flag; 17 `open_id == 0`; 18 own_synced true; 19 drop cooldown +20; 20 drain entity events; 21 teleporting set true; 22 teleporting reset false; 25 tracker `has` condition; 26 player/teleporting condition (duplicate of 0); 27 `highest_section_offset` lookup; 28, 29 netio packet-id list (27 kept or dropped).

D194 (7): 4 door `meta & 8` vs `& 9`; 11, 13, 14 `creative_use_item_restore` call deleted (boats, maps, brewing, pig); 16 potion `st.size -= 2`; 18 `max_damage > 0` vs `> 1`; 19 creative restore deleted (tools).

D204 (6): 6, 7 client explosion position `at` shifted; 8 playerVelocity tuple; 9 remote velocity_x sign; 10 remote velocity_y assignment; 11 remote velocity_z uses v.1. These are client-side and need the LWJGL client, so the server oracle cannot catch them.

D210 (5): 11 hook update state meta; 16 sleeping eye offset; 17 shooter y eye offset with 1.62 added; 18 eyes submerged check; 19 in-wall check eyes using `e.y + eye_height`.

D184 (16): 0 painting motive fallback; 1 spawn-egg assert on bat; 7 leash UUID tag fallback; 8 bat base/living split; 11 block class match for cake / unsupported; 12 mob_living_mut return; 13 lay-egg cooldown decrement; 14, 15 chest/fence box shape; 17 `t = 0.1875` plate height; 18 meta stage shift; 19 box for block 151; 25 persistent flag; 27 attacker bypass-armour condition; 28 rider/vehicle attacker check; 32 Zombie/ZombiePigman match.

Skipped mutants are mutate.py's own label (no mapping or compile skip) and are not counted above.

## D227-D240 backlog (Oracle VM, 2026-10-15)

Mutants: `tests/mutants/D2NN_<name>.py` (mutgen, `--max 40`, restricted to the slice's crates; hand-written mutants appended where mutgen found few mutable lines, marked in the file). Goldens missing on the VM were captured first (`remote.py capture`). Kills = `FAILED` only.

| D | Rev | Tests (`--test`) | Killed / total | Report |
|---|---|---|---|---|
| D228 | 47cca27 | mc-server oracle_anvil2, anvilmobs, book, enddragonmobs, endtransfer, nethertransfer3, overopen | 20 / 40 | `D228_crashsweep-20261015-180711` |
| D229 | 9f0989c | mc-core chest_rows, client_world_missing, portal_pending; mc-server end_void_death | 4 / 7 | `D229_playtest2-20261015-181528` |
| D230 | ec97763 | mc-server oracle_cartdet, cartdisp, cartfur, carthop, cartmenu, carttnt, carttnt2, carttnt3 | 26 / 40 | `D230_cartvariants-20261015-182103` |
| D233 | 5e4a5e6 | mc-server oracle_creativeportal, creativevoid, endportalfly, liquidmix, portalobs, tpfar | 1 / 9 | `D233_fidelity-20261015-182702` |
| D234 | c2b070d | mc-core oracle_population; mc-server oracle_slimewater | 0 / 7 | `D234_slimewater-20261015-183241` |
| D238 | dce7827 | mc-server oracle_dragonskull, oracle_endcreative | 24 / 40 | `D238_dragonend-20261015-183523` |
| D239 | 4c21cb4 | mc-core oracle_ticks (existing; the slice added no test) | 12 / 38 (2 did not compile) | `D239_pendingticks-20261015-184328` |
| D240 | aeec7ca | mc-jvm oracle_java_math, oracle_strict_trig | 2 / 25 | `D240_javamath-20261015-184921` |

Not run:
- D227 = D229 (same content; c36db6e is the feature commit). D237 = D239 (4c21cb4, renumbered).
- D238 is the renumbered D236 End-portal slice (dce7827). D236 proper is 642b674 (perf round 6): no test added, not run.
- D231 (bebb061) and D232 (f52101d): client-only, no Rust test added. D235: no commit carries its feature (54425dd is docs; dc2e9c7 merges main into the slice). Not run.

### D228 survivors (20)
- lang_names.rs:173, 177, 189, 194, 199, 204, 209, 218, 223, 228, 233, 238, 243 - id => name table entry shifted by one - name lookup not reached by the scenarios (display names not compared).
- world/anvil.rs:87 - `living_take_damage_from` argument changed - damage path for that mob kind not reached.
- world/anvil.rs:94 - `entity_map.insert(id, Minecart)` deleted - weak: entity state is masked in the golden for this scenario.
- world/dimension.rs:209 - target dimension `if dimension == 1 {0} else {1}` swapped - only one transfer direction is checked. Worrying.
- world/explosion.rs:68 - `_ => hurt = true` to `false` - branch not reached.
- mc-server/dimension.rs:247 - `place_at(..., 0.0)` to `0.1` - weak: placed rotation not compared.
- mc-server/dimension.rs:259 - assert `health > 0.0` to `> 0.1` - assert boundary not reached.
- mc-server/dimension.rs:273 - `old.place_at(100.0, ...)` deleted - weak: old entity position not compared after transfer.

### D229 survivors (3 of 7)
- world.rs (empty_for_missing check) `&&` to `||` - branch not reached: the missing-chunk biome path is client-only and no test enters it.
- world.rs `(id & 0xFF) as u8` to `0x7F` - likely equivalent for the biome ids the source produces (< 128).
- world.rs `let b = biome_from_source(...)` with z replaced by x - client biome path only, not reached.

### D230 survivors (14)
- entity_nbt.rs:698 - MinecartChest id 1 to 2 - name mapping not observed.
- world/hoppers.rs:417 - chest-half ids `54 || 146` to `!=` - double-chest branch not reached by the cart scenarios.
- world/hoppers.rs:429 - matches! filter on carts - equivalent unless two carts share a chest.
- world/lightning.rs:274 - `minecart_take_damage_src` deleted - no lightning strike on a cart in the scenarios.
- world/redstone.rs:1083 - `& 8 > 0` to `>= 0` (always true) - branch with metadata bit 8 clear not reached. Worrying.
- world/vehicles.rs:528 - cart fire/explosion damage 1.0 to 1.1 - damage value not compared on this path.
- world/vehicles.rs:699 - drag threshold `1e-4` to `1e-5` - boundary not sampled.
- world/vehicles.rs:706 - z drag 0.8 to 0.9 - z-axis drag not exercised.
- world/vehicles.rs:858 - threshold 0.01 to 0.02 - boundary not sampled.
- world/vehicles.rs:881 - `&&` to `||` in the push check - branch not reached.
- world/vehicles.rs:887 - else arm `push_z = 0.0` to `0.1` - else arm not reached.
- world/vehicles.rs:946 - `true` to `false` - constant on a path no scenario takes.
- world/vehicles.rs:1022 - `rider_remount` deleted - no remount with an attacker in the scenarios.
- world/vehicles.rs:1090 - `speed >= 0.01` to `> 0.01` - boundary not sampled.

### D233 survivors (8 of 9)
- world/walk.rs:226, 236 - `sync_abilities(p)` call deleted - weak: the ability-sync log is not compared by any oracle.
- world/walk.rs:242 - `len() < 64` to `<= 64` and to `< 65` - cap never reached in the scenarios.
- world/walk.rs:243 and the hand-written push flying to allow_flying - weak: log not compared.
- mc-server/handler.rs:489 - packet 202 `p.flying && allow_flying` to `||` - the case flying true with allow_flying false is not sent by any test. Worrying.

### D234 survivors (7 of 7, 0 killed)
- world/projectiles.rs:633 - crit particle log `&&` to `||`; projectiles.rs:667 - bubble 0.25 to 0.26 - client particle log, off on the server (`log_client_particles` false), never reached.
- world/projectiles.rs (hand-written, crit particle `pos` k/4 to k/2) - same client-only path.
- world/mobs.rs (squid_mob_tick_on `multiplayer` true to false) - the client squid path is never called by a server test. Worrying: no test reaches this slice's client logic.
- world/mobs.rs (velocity_x and velocity_z from target_x / target_z to target_y) - the `multiplayer` branch is client-only; not reached.

### D238 survivors (16)
- entity_nbt.rs:1270 - dragon-kind guard in the NBT load - branch not reached by the two tests.
- entity_nbt.rs:1271, 1272 - `entity_randoms` / `next_network_id` += 7 to 8 - the counters are not observed after the load.
- world/dragon.rs:392, 411 - LEFT_WING / HEAD `dragon_part_tick` deleted - part state not compared (weak).
- world/dragon.rs:445 - hit box `grown(-0.1)` to `-0.2` - no arrow hit on that box in the scenarios.
- world/dragon.rs:447 - void check `>= -64.0` to `> -64.0` and to `>= -64.1` - boundary not hit (no part at or below -64).
- world/dragon.rs:448, 461 - fire tick `> 0` to `> 1` and `< ticks` to `<=` - fire-tick boundaries not reached.
- world/dragon.rs:450 - other-source hit 1.0 to 1.1 - damage value not compared.
- world/nether_mobs.rs:299 - fireball size `0.3125` to `0.3126` (with kind guard) - size not part of the golden (weak).
- world/nether_mobs.rs:447 - dragon-part self-hit guard - branch not reached.
- world/nether_mobs.rs:458 - `in_air_ticks < 25` to `<= 25` - boundary not hit.
- world/wither.rs:435 - attacker fields in the Player damage tuple - weak: attacker not compared.
- world/wither.rs:437 - PathMob damage kind and 8.0 - branch not reached (wither hitting a path mob).

### D239 survivors (26 of 38 valid)
- feature.rs:63 - `dx2 < 1.0` to `<=` - boundary not sampled.
- world/storage.rs:227 - `v.extend(chunk_list(...))` deleted - save / chunk-list path not compared by oracle_ticks. Worrying.
- pending_ticks.rs:343 - per-chunk bucket key `>> 4` to `>> 5` - a wrong bucket key survives: the per-chunk lookup is not checked. Worrying.
- pending_ticks.rs:65, 108, 234, 245, 262, 268 - comparator tie, `len == 1`, the NONE assert, the counter, the partition point, the priority bound - branches not reached by oracle_ticks.
- pending_ticks.rs:311, 351 - `free.push` and `b.remove(&o)` deleted - handle reuse and stale entries not observable in the output (weak or equivalent).
- pending_ticks.rs:370-513 (15 mutants) - inside the file's own `#[cfg(test)]` model test. oracle_ticks does not run them, so they survive by construction; they need the lib unit tests (`--lib pending_ticks`) to be classified.
- Compile errors (not counted): 2.

### D240 survivors (23 of 25)
- mc-core call sites (nether.rs:82, tree.rs:623-624, world/client_mobs.rs:403, world/dragon.rs:276, world/mining.rs:1663, 1665 (x2 each), world/mobs.rs:3650-3651, world/pistons.rs:126, world/the_end.rs:276-277, world/vehicles.rs:101-102) - 17 mutants - the mc-jvm tests never call these; they need an mc-core oracle test (e.g. oracle_ticks, oracle_population) to be caught. Worrying: the whole java_math use-site surface is unverified.
- mc-jvm/src/java_math.rs:31, 50 - `out = 0.0` to `0.1` - likely equivalent (the asm overwrites `out`).
- java_math.rs:72, 83 - `abs() < FRAC_PI_4` to `<=` - boundary x == pi/4 not sampled.
- java_math.rs:126 (frem) and 143 (drem) - NaN bit pattern for a -inf divisor, `==` to `!=` - the NaN payload is not compared. Weak.
- Note: the VM is Linux, so only the x87 branch runs; the Windows fdlibm branch is not covered by this run.

Hand-written mutants in these files (not mutgen): D229 (6), D233 (4), D234 (5).

### Kill pass for the survivors above (D241; mutants `tests/mutants/D241_*.py`, runs on the Oracle VM: the GCP disk was full)
- **D228 `world/dimension.rs:209`** (the mutant that actually survived deletes `e.base_mut().dimension = to`, no direction swap): killed. The assignment is
  unobservable through the oracles (`add_entity_id` overwrites `dimension` when the entity is added), so a unit test now pins it, with both directions
  of the end-portal change (overworld / Nether -> End, End -> overworld) and the Nether one: `world::dimension::tests` (3 tests). `D241_dimension.py`:
  5 / 5 killed (the deletion, the `!=` of both functions and the hand-written direction swaps).
- **D230 `redstone.rs:1083` `& 8 > 0` -> `>= 0`**: killed by the new oracle `cartdet2` (`ScenarioCartdet2`, `oracle_cartdet2`, golden `worldcartdet2`). A chest cart
  stands on a detector rail; the rail is released with `setBlockMetadata` (flags 2: `setBlockWithMetadata` would call `DetectorRailBlock.onAdded`, which presses it
  again at once), and a block beside the comparator changes in the same tick. The comparator then reads 0, schedules its tick, and that tick
  updates the lamp's neighbours: gravel hanging beside the lamp falls. The pending-tick count and the packets differ without the `& 8` test. `D241_cartdet.py`: 2 / 2
  killed (`>= 0` and `& 9`; the `28 => 29` variant is killed by `oracle_cartdet`). New probe helpers in `CartBase` (`metaLate`, `cartPut`) and the records
  `cartmeta` / `cartput` in `tests/stage/carts.rs` (replayed in file order with the other cart records; `putlate` is replayed before them).
- **D239 `pending_ticks.rs:343` `>> 4` -> `>> 5` and `storage.rs:227`**: both were never run against the lib tests. `cargo test -p mc-core --lib -- pending_ticks chunk_tick_tests`
  kills the first (the model test's bucket key); the second is killed by the new `world::storage::chunk_tick_tests` (the bucket path of `chunk_ticks` against the plain filter,
  and the tick index). Of the 38 mutants of `D239_pendingticks.py`: 16 killed, 21 survived, 3 do not compile; the survivors are mostly in the model test's own generator
  (they only change the random schedule it draws) plus, in the structure itself, `len == 1`, the NONE assert, the partition point and `free.push` (left, not classified one by one).
- **D240 mc-core call sites (17)**: all killed, none was unreached: the first run only had the mc-jvm tests. `D241_jvm_core.py` (nether.rs, tree.rs; mc-core oracle_nether, nether49, features,
  population, decorators) 4 / 4; `D241_jvm_server.py` (mining, mobs, pistons note block, the_end eye, dragon, boat rider; mc-server oracle_actions, menu, enddragon, enddragonmobs, endeye,
  boats, zombiedoor, breed, attack, blocks2, mining, walk) 12 / 12; `client_mobs.rs:403` (the client dragon's wing) was a real survivor: new client test
  `a_dragons_wings_follow_its_climb_on_the_client`, `D241_jvm_client.py` 1 / 1. The six mc-jvm `java_math.rs` survivors (lines 31, 50, 72, 83, 126, 143) are left.
- **D234 squid `multiplayer` true -> false**: killed by the existing client tests (`a_squid_swims_on_the_client`, `a_squid_swims_on_the_clients_tick`), which D234's run did not include:
  `cargo test -p client --release --bin mc-client squid` (`D241_squid.py`, 1 / 1).
- **D233 `handler.rs:489` `&&` -> `||`**: killed by `socket_forward` (`player_abilities_flying_reaches_the_handler`): `D241_abilities.py` 1 / 1.
- Harness: `mutate.py --testpar` never passed its baseline (testpar's summary line always contains `failed; build`); fixed (the check now applies to the cargo path only).
- Goldens: the Oracle VM had no goldens for 148 suites (captured now; `worldnight` is not deterministic there, as before) and 9 stale ones (recaptured: naturaljockey,
  farmland, namedkill, adventure, wolves, protect, spawnernbt, skeleton, survival). The client test `game::usage::tests::a_sandbox_throw_follows_the_original` fails on the Linux VM (not looked into).

## B2 mutation campaign (Oracle VM, 2026-10-17)

Mutants: `tests/mutants/B2_<module>.py`, whole-file `mutgen --files --max 50` (flipped comparisons, literals +1, deleted statements, `true`/`false`, swapped `&&`/`||`). Run with
`remote.py mutate FILE --test mc-server/oracle_X ...` on the Oracle VM; both VMs were at 90-95 % disk (other agents' target dirs), so `-n 1 --force-disk`
(first runs `-n 2`). Kills = `FAILED` only; the baseline of each run passed. 33 goldens were missing on the VM (captured and promoted: combatpanics, fireaspect,
walk, wolfkinds, wolfmobs, integrated*, ...; `worldsoak`/`worldstormsoak` are B2 part 1's and were left out).

| Module | Tests | Killed / mutants | Survivors |
|---|---|---|---|
| world/nether_mobs.rs | netherblaze/ghast/magma/wither/fortress, pigmen, witherfight, dragonhits, crystalhits, projhit, projgone, dragonskull, enddragonmobs, firelone | 28 / 50 | 22, below |
| world/wither.rs | netherwither, witherbuild, witherfight, projhit, projgone, dragonskull, dragonhits | 37 / 50 | 13, below |
| world/combat.rs | attack, pvp, combatpanics, fireaspect, thorns*, zombieattack, skeletonkill, namedkill, wolfbite, protect, armed, mobnamed, death, breed, shear, trade, ocelot, eggbaby | run in flight at the end of the session: see `tests/mutants/B2_combat.py`, report `B2_combat-20261017-161313` on the VM | - |
| pets, walk, server tracker / netio, client chunks / entities | (mutant lists generated, not run) | - | - |

New tests that kill survivors: `oracle_fireball2` (`ScenarioFireball2`, suite `worldfireball2`: ghasts in water and lava, fireballs through lava / water rows, small fireballs into the wall in every direction, sprinting
player punching a large and a small fireball at yaw 30, skulls at difficulty easy on a pig and a falling block), `oracle_witherinv` (`ScenarioWitherinv`: blows on every tick around the end of the 220 ticks of invulnerability),
`mc-core/tests/explosion_fire.rs` (the flaming flag of a ghast's explosion; the original draws the fire from an unseeded Random, so no golden can hold it).
Re-run of the nether_mobs survivors with `oracle_fireball2` (22 mutants, first version of the scenario): 7 killed (lava velocity 0.5, splash pitch, fireball in-water flag, lava fire 300,
small-fireball face 2, small-fireball `&&`, sprint reset). Wither re-run (`oracle_fireball2`, `witherinv`): easy-difficulty skull effect and the `invulnerability > 0` edge killed.
Not yet re-run (scenario extended afterwards, `tests/mutants/B2_r2.py`, 5 mutants, tests fireball2 + witherinv + mc-core/explosion_fire): second water entry (splash draws), lava box edge `min_z + 0.1`,
the explosion's fire flag at the call site, the sprint knockback at yaw 30, `damaged` on a falling block hit by a skull.

### nether_mobs.rs survivors, explained
- 114 delete `update_velocity` in water: equivalent. A ghast calls `moveEntityWithHeading(0, 0)`; `updateVelocity` with zero input does nothing.
- 138 walk animation speed `4.0` to `4.1`: equivalent on the server (render-only limb swing, never sent).
- 176 `d2 < 1.0` to `<=`, 493 `>= 180` to `>`, 447 `grown(1.0)` to `1.1`: boundaries (exact equality, or a box 0.1 off) not sampled; left.
- 249 `charge_ticks > 0` to `>= 0`: needs a ghast whose target is 64 to 100 blocks away (targeted, out of range), outside the loaded area of the scenarios; left (next).
- 352 splash particle draw deleted, 388 lava box `+ 0.2`, 530 fire flag, 792 knockback: real gaps, scenario extended (see B2_r2, not yet run).
- 373 `on_fire_timer = 1` in water: equivalent (the next block counts it down to 0 in the same tick).
- 433 in-ground velocity scaling: unreachable without an NBT-loaded `inGround` fireball (vanilla never sets it in flight).
- 474 distance sign: needs two targets one above the other on an inclined shot; left (next).
- 612 `living: false` of a ghost shooter, 698 the shooter's reinsert after a boat hit: need a shooter who left the world / rides the boat; left.

### wither.rs survivors, explained
- 65 `update_neighbors(.., 1)`: the id passed to the neighbours of the cleared blocks; only matters to a neighbour that reads it (repeater-class blocks); left (next).
- 130 `head <= 1`, 196 `>= 0.05`, 214 `nid > 1`, 221 `ty - eye`, 227 side head pitch deleted: the side heads' angles are render-only (the client reads them; no packet carries them): equivalent for the server oracle.
- 350 `bbc >= 0`, 387 `false` in `wither_break_block`: equivalent (a counter at 0 stays non-positive; the else arm is unreachable).
- 500 magic damage to a bat `bypasses_armor`: equivalent (a bat has no armour). 581 `Bat | Player => true`: unreachable (a bat or player attacker has the `player`/living flags the arm before checks).
- 526 `damaged` on a falling block: scenario extended (re-run pending, see above).

### combat.rs (partial: 23 of 50 mutants done when the session ended; the run continues on the VM, report `B2_combat-20261017-161313`)
11 killed, 12 survived so far (no explanation or killer yet; these are the next work):
- 30 `acting_player_names.push` deleted; 43 `on_fire_timer >= 0`; 89 `crit && dmg >= 0.0`; 105 `set_ender_angry(true)` deleted (attack on an enderman); 136 `Horse && rider` to `||`.
- 161 attack knockback `/ 180.0f32` to `180.1f32`: like the fireball punch, the player's yaw is 0 in every attack scenario, so the knockback direction is never tested at another yaw. Same fix: turn the player first.
- 224 a pig's `saddled: true`; 266 `hanging_interact` deleted; 293 villager customer guard `&&` to `||`; 321 `player_drop_item(335)` (a bucket drop, 335 to 336); 332 chicken food id 295 to 296; 338 zombie golden-apple cure guard `==` to `!=`.
