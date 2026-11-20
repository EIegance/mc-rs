//! The replay driver of the D187 stage scenarios (`oracle/java/server-src/oracle/StageBase.java`): the stage's `put` /
//! `fill` records are set at tick 2, `give` / `food` / `armor` at their ticks, the recorded client packets are queued,
//! and every tick's packets and entity states are compared with the original's (the second player joins at 40).

mod bent;
mod blast;
mod boatfall;
mod carts;
mod combat;
mod cov3;
mod cov3d;
mod edge;
pub mod loadedge;
mod npdmg;
mod nploot;
mod npfall;
mod np8;
mod np11;
mod npmob;
mod npride;
pub mod wither;

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

pub fn player_mut(run: &mut Run) -> &mut mc_core::entity::PlayerEntity {
    player_opt(run).expect("the player")
}

/// The first player's entity, or None while its dead body is out of the world (removed 20 ticks after the death).
#[allow(dead_code)]
pub fn player_opt(run: &mut Run) -> Option<&mut mc_core::entity::PlayerEntity> {
    // (a respawned player has a new entity: the connection's current one)
    let conn = run.conn;
    let eid = run.server.net().players.iter().find(|p| p.conn == conn).map_or(run.eid, |p| p.eid);
    match run.server.world.entity_map.get_mut(&eid) {
        Some(Entity::Player(p)) => Some(p),
        _ => None,
    }
}

fn enchanted(id: i32, count: i32, damage: i32, r: &mc_golden::Record, first: usize, n: usize) -> mc_core::item::ItemStack {
    let mut st = mc_core::item::ItemStack::new(id, count, damage);
    for k in 0..n {
        mc_core::enchant::add_enchantment(&mut st, r.v(first + 2 * k).i(), r.v(first + 2 * k + 1).i());
    }
    st
}

/// The probe's `pstate i:tick ...` record against the first player's state after tick `t` (x, y, z, yaw, pitch, velocity, fall
/// distance, on ground, health, food, saturation, exhaustion), as raw bits. `run_stage` does not compare it by itself.
#[allow(dead_code)]
pub fn compare_pstate(run: &mut Run, t: i32) {
    let s = run.records.at_tick(t).find(|r| r.op == "pstate" && r.v(0).i() == t).cloned().expect("a pstate record");
    let p = player_mut(run).clone();
    let have: Vec<u64> = vec![
        p.base.x.to_bits(),
        p.base.y.to_bits(),
        p.base.z.to_bits(),
        p.base.yaw.to_bits() as u64,
        p.living.pitch.to_bits() as u64,
        p.base.velocity_x.to_bits(),
        p.base.velocity_y.to_bits(),
        p.base.velocity_z.to_bits(),
        p.base.fall_distance.to_bits() as u64,
        p.base.on_ground as u64,
        p.living.health.to_bits() as u64,
        p.food_level as u64,
        p.saturation.to_bits() as u64,
        p.exhaustion.to_bits() as u64,
    ];
    let want: Vec<u64> = vec![
        s.v(1).d_bits(),
        s.v(2).d_bits(),
        s.v(3).d_bits(),
        s.v(4).f_bits() as u64,
        s.v(5).f_bits() as u64,
        s.v(7).d_bits(),
        s.v(8).d_bits(),
        s.v(9).d_bits(),
        s.v(10).f_bits() as u64,
        s.v(11).z() as u64,
        s.v(12).f_bits() as u64,
        s.v(13).i() as u64,
        s.v(14).f_bits() as u64,
        s.v(15).f_bits() as u64,
    ];
    let names = ["x", "y", "z", "yaw", "pitch", "vx", "vy", "vz", "fall", "onGround", "health", "food", "saturation", "exhaustion"];
    for i in 0..have.len() {
        assert_eq!(have[i], want[i], "tick {t}: the player state field {} (f32 / f64 as raw bits)", names[i]);
    }
}

/// D226: the scoreboard's records of the probe's tick `t + 1` (the state after tick `t`): `scoreboard.dat` as the server writes it
/// (`sbnbt`), read back by a plain Scoreboard and written again (`sbnbt2` with the `objhash2` hashes of its objectives), and
/// whether the saved data was marked dirty since the last tick (`sbdirty`; the flag is reset, as the probe does).
#[allow(dead_code)]
pub fn check_scoreboard(run: &mut Run, t: i32) {
    fn bytes(sb: &mc_core::scoreboard::Scoreboard) -> Vec<u8> {
        mc_core::nbt::write_ref(&mc_jvm::JString::new(), &sb.to_nbt()).expect("the scoreboard NBT")
    }
    if let Some(r) = run.records.at_tick(t + 1).find(|r| r.op == "sbdirty" && r.v(0).i() == t + 1) {
        assert_eq!(run.server.world.scoreboard.dirty, r.v(1).z(), "tick {t}: the scoreboard's saved data marked dirty");
        run.server.world.scoreboard.dirty = false;
    }
    let recs: Vec<_> = run.records.at_tick(t + 1).filter(|r| r.op == "sbnbt" && r.v(0).i() == t + 1).cloned().collect();
    for r in recs {
        let want = r.bytes(1).to_vec();
        assert_eq!(bytes(&run.server.world.scoreboard), want, "tick {t}: scoreboard.dat as the server writes it");
        let want2 = run.records.at_tick(t + 1).find(|q| q.op == "sbnbt2" && q.v(0).i() == t + 1).expect("the sbnbt2 record").bytes(1).to_vec();
        let mut sb = mc_core::scoreboard::Scoreboard::new();
        for h in run.records.at_tick(t + 1).filter(|q| q.op == "objhash2" && q.v(0).i() == t + 1) {
            let name = String::from_utf16(h.units(1)).expect("an objective name");
            sb.hash_hints.entry(name).or_default().push_back(h.v(2).i());
        }
        let parsed = mc_core::nbt::read(&want).expect("the recorded NBT");
        sb.read_nbt(&parsed.compound);
        let want_dirty = run.records.at_tick(t + 1).find(|q| q.op == "sbdirty2" && q.v(0).i() == t + 1).expect("the sbdirty2 record").v(1).z();
        assert_eq!(sb.dirty, want_dirty, "tick {t}: a scoreboard that was read is not dirty");
        assert_eq!(bytes(&sb), want2, "tick {t}: scoreboard.dat read back and written again");
    }
}

/// Replays `golden` (`ticks` ticks); `check` runs after each tick with the tick number.
#[allow(dead_code)]
pub fn run_stage(golden: &str, ticks_expected: usize, name: &str, check: impl FnMut(&mut Run, i32)) {
    run_stage_with(golden, ticks_expected, name, |_| {}, check)
}

/// [`run_stage`] with `setup` run on the server right after the login, before the first tick (a server setting the probe's
/// `server.properties` had: `allow-nether`, `spawn-npcs` ...).
pub fn run_stage_with(golden: &str, ticks_expected: usize, name: &str, setup: impl FnOnce(&mut Run), mut check: impl FnMut(&mut Run, i32)) {
    let mut run = start(golden);
    setup(&mut run);
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    if let Some(r) = run.records.iter().find(|r| r.op == "itemrandom") {
        let seed = r.v(0).l();
        run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    }
    // D208: the static Random of `Collections.shuffle(list)` (the selector `@r`) the probe seeded
    if let Some(r) = run.records.iter().find(|r| r.op == "shufflerandom") {
        run.server.net().shuffle_random = Some(mc_jvm::JavaRandom::new(r.v(0).l()));
    }
    // D197: the static EnchantmentHelper.RANDOM the probe re-seeded
    if let Some(r) = run.records.iter().find(|r| r.op == "enchrandom") {
        run.server.world.enchant_random = Some(mc_jvm::JavaRandom::new(r.v(0).l()));
    }
    // D226: the identity hash codes of the scoreboard's objectives (the key of a player's score map), by name, in creation order
    for r in run.records.iter().filter(|r| r.op == "objhash") {
        let name = String::from_utf16(r.units(1)).expect("an objective name");
        run.server.world.scoreboard.hash_hints.entry(name).or_default().push_back(r.v(2).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    // the identity hashes of the jump strength attributes of the horses that appear (D199: generation around a rider)
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    // D208: an entity id the original used for several entities (a respawned player keeps its network id) has several `attrhash`
    // records: the first one counts until the tick its successor is added (`entadd i:tick i:nid ..` right before it)
    let mut later_hashes: Vec<(i32, i32, (i32, i32))> = Vec::new();
    {
        let mut seen = std::collections::HashSet::new();
        let mut added: Option<(i32, i32)> = None;
        for r in run.records.iter() {
            if r.op == "entadd" {
                added = Some((r.v(0).i(), r.v(1).i()));
            } else if r.op == "attrhash" {
                let nid = r.v(0).i();
                let hashes = (r.v(1).i(), r.v(2).i());
                if seen.insert(nid) {
                    run.server.net().attr_hashes.insert(nid, hashes);
                } else if let Some((tick, n)) = added.filter(|a| a.1 == nid) {
                    later_hashes.push((tick, n, hashes));
                }
            }
        }
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_expected);
    let mut second: Option<u64> = None;
    // (the second player's connection: a respawned player has a new entity but keeps its connection's packet log)
    let mut second_conn: Option<u32> = None;
    let mut third: Option<u64> = None;
    // (a scenario can do without the second player: `Scenario.secondPlayer()` false leaves no `sent2` record)
    let has_second = run.records.iter().any(|r| r.op == "sent2");
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        // a third player the scenario logs in (D199: `login3 i:tick`; its connection's packets are `sent3`)
        if run.records.at_tick(t).any(|r| r.op == "login3" && r.v(0).i() == t) {
            let i = run.server.login_at("probe3", t);
            third = Some(run.server.net().players[i].eid);
        }
        // the save file of the second player (D199: `playerdat i:tick <gzip hex>`, written before its login at 40; the
        // scenario's `Riding` compound is read by `PlayerManager.onLogin`)
        for r in run.records.at_tick(t).filter(|r| r.op == "playerdat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let dir = std::env::temp_dir().join(format!("mc-stage-players-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("the players directory");
            std::fs::write(dir.join("probe2.dat"), r.bytes(1)).expect("the save file");
            run.server.net().player_dir = Some(dir);
        }
        // a boat or rideable minecart the scenario adds between ticks, perhaps `teleporting`, in a chunk that is not loaded (D199:
        // `addfar i:tick d:x d:y d:z i:cart i:teleporting i:result`)
        for r in run.records.at_tick(t).filter(|r| r.op == "addfar" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
            let mut e = if r.v(4).i() == 1 { run.server.world.new_minecart(0, x, y, z) } else { run.server.world.new_boat(x, y, z) };
            e.base_mut().teleporting = r.v(5).i() == 1;
            let added = run.server.add_entity_at(e, t);
            assert_eq!(added as i32, r.v(6).i(), "tick {t}: World.addEntity of a vehicle in a chunk that is not loaded");
        }
        // a minecart of a variant the scenario adds between ticks (`addmc i:tick i:variant d:x d:y d:z`; a hopper cart is variant 5)
        for r in run.records.at_tick(t).filter(|r| r.op == "addmc" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let e = run.server.world.new_minecart(r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
            assert!(run.server.add_entity_at(e, t), "tick {t}: a minecart is added");
        }
        for &(_, nid, hashes) in later_hashes.iter().filter(|h| h.0 == t) {
            run.server.net().attr_hashes.insert(nid, hashes);
        }
        if t == 40 && has_second {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
            second_conn = Some(run.server.net().players[i].conn);
            // what the second client sends (D199: `clientpkt2`)
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        if let Some(conn) = second_conn {
            if let Some(p) = run.server.net().players.iter().find(|p| p.conn == conn) {
                second = Some(p.eid);
            }
        }
        if t == 2 {
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    set_block_at(&mut run, t, r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
        }
        // D196: blocks set, mobs dropped in and the mobGriefing rule changed between ticks
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "putlate" | "mobat" | "rule" | "wweather" | "settime" | "health" | "chestset" | "chestname" | "cset" | "csetname" | "skull" | "dpin" | "fall" | "wbolt" | "p2health" | "p2at" | "p2quit" | "p2give") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            match r.op.as_str() {
                // a dispenser's own Random, `new Random()` in vanilla, pinned to a seed: dpin i:tick i:x i:y i:z l:seed
                "dpin" => match run.server.world.get_block_entity(r.v(1).i(), r.v(2).i(), r.v(3).i()) {
                    Some(mc_core::block_entity::BlockEntity::Dispenser(d)) | Some(mc_core::block_entity::BlockEntity::Dropper(d)) => d.random = Some(mc_jvm::JavaRandom::new(r.v(4).l())),
                    other => panic!("not a dispenser: {other:?}"),
                },
                "cset" | "csetname" => {
                    use mc_core::block_entity::BlockEntity as B;
                    let (x, y, z, slot) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i() as usize);
                    let inv: &mut [Option<mc_core::item::ItemStack>] = match run.server.world.get_block_entity(x, y, z) {
                        Some(B::Chest(c)) => &mut c.inventory,
                        Some(B::Furnace(f)) => &mut f.inventory,
                        Some(B::Dispenser(d)) | Some(B::Dropper(d)) => &mut d.inventory,
                        Some(B::Hopper(h)) => &mut h.inventory,
                        Some(B::BrewingStand(b)) => &mut b.inventory,
                        other => panic!("not a container: {other:?}"),
                    };
                    if r.op == "cset" {
                        inv[slot] = Some(enchanted(r.v(5).i(), r.v(6).i(), r.v(7).i(), &r, 9, r.v(8).i() as usize));
                    } else {
                        mc_core::anvil::set_name(inv[slot].as_mut().expect("the stack to name"), &String::from_utf16(r.units(5)).expect("a name"));
                    }
                }
                "skull" => {
                    use mc_core::block_entity::BlockEntity as B;
                    let (x, y, z, ty) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i());
                    let owner = (r.tokens.len() > 5).then(|| String::from_utf16(r.units(5)).expect("a name"));
                    run.server.world_edit_at(t, |w| {
                        w.set_block_with_metadata(x, y, z, 144, 1, 2);
                        match w.get_block_entity(x, y, z) {
                            Some(B::Skull { skull_type, extra_type, .. }) => {
                                *skull_type = ty;
                                if let Some(o) = &owner {
                                    *extra_type = mc_jvm::JString::from(o.as_str());
                                }
                            }
                            other => panic!("not a skull: {other:?}"),
                        }
                    });
                }
                // (a chest whose stacks change tells the comparators beside it, which may break and drop: the packets are tick t's)
                "chestset" => {
                    let (x, y, z, slot, st) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), mc_core::item::ItemStack::new(r.v(5).i(), r.v(6).i(), r.v(7).i()));
                    run.server.world_edit_at(t, |w| w.chest_set_item(x, y, z, slot, st));
                }
                "chestname" => match run.server.world.get_block_entity(r.v(1).i(), r.v(2).i(), r.v(3).i()) {
                    Some(mc_core::block_entity::BlockEntity::Chest(c)) => c.custom_name = Some(mc_jvm::JString::from(String::from_utf16(r.units(4)).expect("a name").as_str())),
                    other => panic!("not a chest: {other:?}"),
                },
                "health" => player_mut(&mut run).living.health = r.v(1).f(),
                // D226: the second player put somewhere (`p2at i:tick d:x d:y d:z f:yaw f:pitch`, as the pvp test does)
                "p2at" => {
                    let eid2 = second.expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                    }
                    run.server.world.sync_player_pos_from_map(eid2);
                }
                // D226: the second player's connection is lost between ticks (`PlayerManager.remove`; `p2quit i:tick`)
                "p2quit" => {
                    let idx = run.server.net().players.iter().position(|p| Some(p.conn) == second_conn).expect("the second player");
                    run.server.lost_connection(idx, t);
                }
                // T2: a stack put in the second player's inventory (`p2give i:tick i:slot i:id i:count i:damage`)
                "p2give" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&second.expect("the second player")) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                // D226: the second player's health (`p2health i:tick f:health`)
                "p2health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&second.expect("the second player")) {
                        p.living.health = r.v(1).f();
                    }
                }
                // D208 (cmds5): the fall distance the probe gives the player; a lightning bolt it adds (wbolt i:tick d:x d:y d:z)
                "fall" => player_mut(&mut run).base.fall_distance = r.v(1).f(),
                "wbolt" => {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    run.server.world_edit_at(t, |w| w.add_lightning_bolt(x, y, z));
                }
                "settime" => run.server.world.day_time = r.v(1).l(),
                // (an optional last token: the flags, 2 by default)
                "putlate" => set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), if r.tokens.len() > 6 { r.v(6).i() } else { 2 }),
                "rule" => run.server.world.mob_griefing = r.v(1).i() != 0,
                // B2 (firefuzz): rain from now on (`wweather i:tick i:raining i:rainTime`)
                "wweather" => {
                    run.server.world.weather.raining = r.v(1).i() != 0;
                    run.server.world.weather.rain_time = r.v(2).i();
                }
                _ => {
                    let kind = match r.v(1).i() {
                        54 => MobKind::Zombie,
                        90 => MobKind::Pig,
                        91 => MobKind::Sheep,
                        92 => MobKind::Cow,
                        93 => MobKind::Chicken,
                        95 => MobKind::Wolf,
                        k => panic!("mob kind {k} is not ported in the stage test"),
                    };
                    let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let mut m = run.server.world.new_animal(kind, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
            }
        }
        // a console line the scenario queues (D199: `console i:tick u:<UTF-16>`; it runs at the end of the tick's worlds)
        for r in run.records.at_tick(t).filter(|r| r.op == "console" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let line = String::from_utf16(r.units(1)).expect("a console line");
            run.server.net().pending_console.push(line);
        }
        // the game mode the scenario sets before the tick (D193: ServerPlayerEntity.setGameMode)
        for r in run.records.at_tick(t).filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "give" | "givenamed" | "food" | "armor") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            match r.op.as_str() {
                "give" => {
                    let st = enchanted(r.v(2).i(), r.v(3).i(), r.v(4).i(), &r, 6, r.v(5).i() as usize);
                    player_mut(&mut run).inventory.items[r.v(1).i() as usize] = Some(st);
                }
                "givenamed" => {
                    let mut st = enchanted(r.v(2).i(), r.v(3).i(), r.v(4).i(), &r, 6, 0);
                    mc_core::anvil::set_name(&mut st, &String::from_utf16(r.units(5)).expect("a name"));
                    player_mut(&mut run).inventory.items[r.v(1).i() as usize] = Some(st);
                }
                "armor" => {
                    let st = enchanted(r.v(2).i(), 1, 0, &r, 4, r.v(3).i() as usize);
                    player_mut(&mut run).inventory.armor[r.v(1).i() as usize] = Some(st);
                }
                _ => player_mut(&mut run).food_level = r.v(1).i(),
            }
        }
        // D208: a primed TNT set on fire (`tntfire i:tick d:x d:y d:z i:seconds`: `setOnFireFor`)
        for r in run.records.at_tick(t).filter(|r| r.op == "tntfire" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let mut e = mc_core::entity::PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
            e.base.on_fire_timer = r.v(4).i() * 20;
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PrimedTnt(e), t));
        }
        // D208 (fixes2): an arrow the scenario shoots (`arrowat i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale`: `dispense`)
        for r in run.records.at_tick(t).filter(|r| r.op == "arrowat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let mut a = mc_core::entity::ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
            a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
            assert!(run.server.add_entity_at(Entity::Arrow(a), t));
        }
        carts::apply(&mut run, t);
        blast::apply(&mut run, t, second);
        combat::apply(&mut run, t);
        boatfall::apply(&mut run, t);
        edge::apply(&mut run, t);
        loadedge::apply(&mut run, t);
        wither::apply(&mut run, t);
        npdmg::apply(&mut run, t);
        nploot::apply(&mut run, t);
        npfall::apply(&mut run, t);
        npride::apply(&mut run, t);
        np8::apply(&mut run, t);
        apply_pse(&mut run, t);
        np11::apply(&mut run, t);
        cov3::apply(&mut run, t);
        npmob::apply(&mut run, t);
        cov3d::apply(&mut run, t);
        bent::apply(&mut run, t);
        bent::apply_leash(&mut run, t);
        // the time of day the scenario sets (`wtime i:tick l:time`) and the mobs it adds with worn pieces (D194: `mobeq i:tick
        // i:kind d:x d:y d:z f:yaw i:n (i:slot i:id i:damage i:ench i:level){n}`, ench -1: none; not initialized)
        for r in run.records.at_tick(t).filter(|r| r.op == "wtime" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.day_time = r.v(1).l();
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "mobeq" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let mk = match kind {
                54 => mc_core::entity::MobKind::Zombie,
                51 => mc_core::entity::MobKind::Skeleton,
                k => panic!("placed entity {k} is not known"),
            };
            let mut m = run.server.world.new_animal(mk, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            for k in 0..r.v(6).i() as usize {
                let o = 7 + 5 * k;
                let mut st = mc_core::item::ItemStack::new(r.v(o + 1).i(), 1, r.v(o + 2).i());
                if r.v(o + 3).i() >= 0 {
                    mc_core::world::World::item_add_enchantment(&mut st, r.v(o + 3).i(), r.v(o + 4).i());
                }
                mc_core::world::World::mob_set_equipment(&mut m, r.v(o).i() as usize, Some(st));
            }
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(Box::new(m)), t));
        }
        // a pig the scenario adds before the tick (D194: `pig i:tick d:x d:y d:z f:yaw`, not initialized)
        for r in run.records.at_tick(t).filter(|r| r.op == "pig" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
            let mut m = run.server.world.new_animal(mc_core::entity::MobKind::Pig, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(Box::new(m)), t));
        }
        set_identities(&mut run, k);
        if t % 100 == 0 {
            eprintln!("stage: tick {t}");
        }
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds and players are saved (after the tick): the stacks' tags are
        // renamed, which the next menu update sends again
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        check(&mut run, t);
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if second.is_some() {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| Some(p.conn) == second_conn).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        if let Some(eid) = third {
            let net = run.server.net();
            let sent3 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the third player").sent.clone();
            compare_sent(&run.records, &sent3, t, "sent3", &[]);
            total += want_for_tag(&run.records, t, "sent3").len();
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("mc-stage-players-{}-{name}", std::process::id())));
    eprintln!("{name}: {total} packets in {ticks} ticks identical");
}
