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
