//! Chaos soak of the server tick (playtest hardening): a few survival players in an overworld + Nether + End server do what a
//! crowd of players does - fight every mob kind, place and break blocks, use every item, ride, throw, die and respawn, quit, travel
//! across the world (villages, strongholds, fortresses) - at random, for many ticks. Any panic outside the packet handlers ends the
//! real server, so this finds them. It is a finder; with its default size it is a quick smoke test.
//!
//! CHAOS_SEED0=1 CHAOS_RUNS=4 CHAOS_TICKS=6000 CHAOS_THREADS=4 cargo test --release -p mc-server --test chaos_play -- --nocapture
//! (the defaults are one short run, a smoke test) prints one `CHAOS` line per run (the panic message, its location and the tick, or `ok`).

use mc_core::entity::Entity;
use mc_net::packets_gen::{InventoryMenuConfirm, InventoryMenuClickSlot, ChatMessage, PlayerHandAction, PlayerInteractEntity, PlayerMovePositionAndAngles, SelectSlot};
use mc_net::packets::PlayerUse;
use mc_net::{NetItem, Out, Packet};
use mc_server::Server;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::cell::RefCell;

thread_local! {
    static LAST_PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

fn last_panic() -> String {
    LAST_PANIC.with(|l| l.borrow().clone())
}

fn bytes_of(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("writes");
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    v
}

#[derive(Clone, Copy)]
struct Info {
    dim: i32,
    eid: u64,
    nid: i32,
    x: f64,
    y: f64,
    z: f64,
    dead: bool,
}

fn info(server: &mut Server, idx: usize) -> Option<Info> {
    if idx >= server.net().players.len() {
        return None;
    }
    let (dim, eid) = {
        let p = &server.net().players[idx];
        (p.dim, p.eid)
    };
    server.with_net_in(dim, |_n, w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => Some(Info { dim, eid, nid: p.base.network_id, x: p.base.x, y: p.base.y, z: p.base.z, dead: p.living.health <= 0.0 || p.base.removed }),
        _ => None,
    })
}

const MOB_KINDS: [i32; 33] = [50, 51, 52, 54, 55, 56, 57, 58, 59, 60, 61, 62, 65, 66, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 120, 20, 41, 42, 43, 44, 45, 46];

fn random_stack(rng: &mut StdRng) -> mc_core::item::ItemStack {
    let table = &mc_core::item_table::ITEMS;
    let p = &table[rng.gen_range(0..table.len())];
    let size = rng.gen_range(1..=p.max_stack_size.clamp(1, 64));
    let mut meta = 0;
    if p.max_damage > 0 {
        meta = if rng.gen_bool(0.7) { 0 } else { rng.gen_range(0..p.max_damage) };
    } else if p.has_custom_data {
        meta = match p.id {
            373 => *[0, 8193, 8194, 8196, 8197, 8200, 8201, 8204, 8225, 8226, 8229, 16385, 16386, 16388, 16389, 16392, 16396, 16421, 16449].get(rng.gen_range(0..19)).unwrap(),
            383 => *[50, 51, 52, 54, 55, 57, 58, 59, 60, 61, 62, 65, 66, 90, 91, 92, 93, 94, 95, 96, 98, 100, 120].get(rng.gen_range(0..23)).unwrap(),
            _ => rng.gen_range(0..16),
        };
    }
    let mut s = mc_core::item::ItemStack::new(p.id, size, meta);
    if p.max_damage > 0 && rng.gen_bool(0.3) {
        let ids: [i32; 18] = [0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 32, 33, 34, 35];
        for _ in 0..rng.gen_range(1..3) {
            let id = ids[rng.gen_range(0..ids.len())];
            mc_core::enchant::add_enchantment(&mut s, id, rng.gen_range(1..=3));
        }
    }
    s
}

fn net_item(s: &mc_core::item::ItemStack) -> NetItem {
    NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: None }
}

struct Run {
    host: mc_server::host::Host,
    server_dir: std::path::PathBuf,
    cfg: mc_server::host::HostConfig,
    seed: i64,
    rng: StdRng,
    trace: std::collections::VecDeque<String>,
}

static OPEN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Run {
    fn new(seed: i64) -> Run {
        let dir = std::env::temp_dir().join(format!("mc-chaos-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = mc_server::host::HostConfig {
            clock_seed: None,
            dir: dir.join("world"),
            world_name: "world".into(),
            seed,
            level_type: "default".into(),
            generate_structures: true,
            generator_settings: String::new(),
            game_mode: 0,
            difficulty: 1 + (seed.rem_euclid(3)) as i32,
            monsters: true,
            spawn_animals: true,
            pvp: true,
            view_distance: 6,
            simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
            monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
            mob_caps: mc_core::world::MobCaps::VANILLA,
            server_relight: false,
            modern_trapdoors: false,
            craft_shift_grid: true,
            sort_assist: true,
            backports: mc_backports::Backports::none(),
            enderman_griefing: true,
            tick_limit_to_view: true,
            drop_unloaded_ticks: false,
            snow_golem_damage: 0,
            mob_perf: mc_core::world::MobPerf::OFF,
            deep_rules: mc_core::world::DeepRules::OFF,
            announce_achievements: false,
            world_stamp: false,
            stats_survival_only: false,
            entity_net_smooth: false,
            fix_traveller_position: false,
            dry_nether_end: false,
            announce_sleep: false,
            spectator_mode: false,
            ragdoll_physics: false,
            ragdoll_mob_death_odds: 0,
            modern_commands: false,
            enchanting_rework: None,
            mob_difficulty: None,
            breakable_bedrock: None,
            villagers: None,
            worldgen: None,
            worldgen_bounds: None,
            content_packs: false,
            max_players: 20,
            spawn_protection: 0,
            allow_flight: false,
            spawn_npcs: true,
            allow_nether: true,
            hardcore: false,
            files: dir.clone(),
        };
        let host = Self::open(&cfg, seed, 0);
        let rng = StdRng::seed_from_u64(seed as u64);
        let mut r = Run { host, server_dir: dir, cfg, seed, rng, trace: Default::default() };
        for i in 0..4 {
            r.host.server.login(&format!("p{i}"));
        }
        r
    }

    fn open(cfg: &mc_server::host::HostConfig, seed: i64, round: i64) -> mc_server::host::Host {
        // (the clock seed is read from the environment inside `open`: one run at a time sets it, so the run replays)
        let _g = OPEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("MC_HOST_CLOCK_SEED", (seed * 7919 + 13 + round).to_string());
        let mut host = mc_server::host::Host::open(cfg.clone(), |_net, _level| {}).expect("the host opens");
        host.server.net().arbitrary_attr_hashes = true;
        host
    }

    /// `stop` and start again on the same world folder: every chunk, entity, village and player file the run wrote is read back.
    fn restart(&mut self, round: i64) {
        self.host.shutdown();
        self.host = Self::open(&self.cfg, self.seed, round);
        for i in 0..4 {
            self.host.server.login(&format!("p{i}"));
        }
    }

    fn tick(&mut self) {
        self.host.tick(|_| {});
        // (the sockets would have been read: nobody drains the outboxes here)
        for p in self.host.server.net().players.iter_mut() {
            p.outbox.clear();
        }
    }

    fn t(&mut self) -> i32 {
        self.host.server.net().ticks + 1
    }

    fn send(&mut self, idx: usize, p: &dyn Packet) {
        let t = self.t();
        if idx < self.host.server.net().players.len() {
            self.host.server.queue_incoming(idx, t, bytes_of(p));
        }
    }

    /// One random thing a player does this tick.
    fn act(&mut self, idx: usize) {
        let Some(me) = info(&mut self.host.server, idx) else { return };
        if me.dead {
            let t = self.t();
            self.host.server.queue_incoming(idx, t, vec![205, 1]);
            return;
        }
        let roll = self.rng.gen_range(0..126);
        let tk = self.host.server.net().ticks;
        self.trace.push_back(format!("t{tk} p{idx} roll {roll} dim {} at {:.0},{:.0},{:.0}", me.dim, me.x, me.y, me.z));
        if self.trace.len() > 30 {
            self.trace.pop_front();
        }
        let rng = &mut self.rng;
        match roll {
            // walk a little (position packets as a client sends them)
            0..=29 => {
                let nx = me.x + rng.gen_range(-0.2..0.2);
                let nz = me.z + rng.gen_range(-0.2..0.2);
                let (yaw, pitch) = (rng.gen_range(0.0..360.0f32), rng.gen_range(-90.0..90.0f32));
                self.send(idx, &PlayerMovePositionAndAngles { x: nx, minY: me.y, z: nz, y: me.y + 1.62, yaw, pitch, onGround: true, hasPos: true, hasAngles: true });
            }
            // a big journey: new terrain, structures
            30..=32 => {
                let d = 200.0;
                let (nx, nz) = (me.x + rng.gen_range(-d..d), me.z + rng.gen_range(-d..d));
                let t = self.t();
                let dim = me.dim;
                let y = if dim == 0 { 90.0 } else if dim == -1 { 100.0 } else { 70.0 };
                self.host.server.teleport_player_at(idx, t, nx, y, nz, 0.0, 0.0);
            }
            // hold a random item
            33..=44 => {
                let stack = random_stack(rng);
                let slot = rng.gen_range(0..9usize);
                let eid = me.eid;
                let t = self.t();
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                        p.inventory.items[slot] = Some(stack);
                    }
                });
                self.send(idx, &SelectSlot { slot: slot as i32 });
            }
            // right-click a block near the feet, or the air
            45..=62 => {
                let (bx, by, bz) = (me.x.floor() as i32 + self.rng.gen_range(-3..=3), me.y.floor() as i32 + self.rng.gen_range(-2..=1), me.z.floor() as i32 + self.rng.gen_range(-3..=3));
                let face = self.rng.gen_range(0..6);
                let held = self.held(idx, &me);
                if self.rng.gen_bool(0.3) {
                    self.send(idx, &PlayerUse { x: -1, y: 255, z: -1, face: 255, itemInHand: held, faceX: 0.0, faceY: 0.0, faceZ: 0.0 });
                } else {
                    self.send(idx, &PlayerUse { x: bx, y: by, z: bz, face, itemInHand: held, faceX: 0.5, faceY: 0.5, faceZ: 0.5 });
                }
                if self.rng.gen_bool(0.3) {
                    // release (a bow, a drink)
                    self.send(idx, &PlayerHandAction { x: 0, y: 0, z: 0, face: 255, action: 5 });
                }
            }
            // dig
            63..=70 => {
                let (bx, by, bz) = (me.x.floor() as i32 + rng.gen_range(-3..=3), me.y.floor() as i32 + rng.gen_range(-2..=1), me.z.floor() as i32 + rng.gen_range(-3..=3));
                self.send(idx, &PlayerHandAction { x: bx, y: by, z: bz, face: 1, action: 0 });
                self.send(idx, &PlayerHandAction { x: bx, y: by, z: bz, face: 1, action: 2 });
            }
            // hit or use an entity near
            71..=88 => {
                let dim = me.dim;
                let near = self.host.server.with_net_in(dim, |_n, w| {
                    let mut v: Vec<i32> = Vec::new();
                    for e in w.entity_map.values() {
                        let b = e.base();
                        if b.network_id != me.nid && (b.x - me.x).abs() < 5.0 && (b.z - me.z).abs() < 5.0 && (b.y - me.y).abs() < 5.0 {
                            v.push(b.network_id);
                        }
                    }
                    v.sort_unstable();
                    v
                });
                if let Some(&target) = near.get(self.rng.gen_range(0..near.len().max(1))) {
                    let action = if self.rng.gen_bool(0.6) { 1 } else { 0 };
                    self.send(idx, &PlayerInteractEntity { playerId: me.nid, targetId: target, action });
                }
            }
            // spawn something near (mobs of every kind, vehicles, TNT)
            89..=95 => {
                let kind = MOB_KINDS[self.rng.gen_range(0..MOB_KINDS.len())];
                let (dx, dz) = (self.rng.gen_range(-4.0..4.0), self.rng.gen_range(-4.0..4.0));
                let t = self.t();
                let n = if self.rng.gen_bool(0.2) { 6 } else { 1 };
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    for _ in 0..n {
                        common_add(w, kind, me.x + dx, me.y + 0.5, me.z + dz);
                    }
                });
            }
            // a gamemode flip, time, weather
            96 => {
                let t = self.t();
                let m = self.rng.gen_range(0..2);
                self.host.server.set_game_mode_at(idx, t, m);
            }
            97 => {
                let (night, rain, thunder) = (self.rng.gen_bool(0.5), self.rng.gen_bool(0.4), self.rng.gen_bool(0.3));
                let t = self.t();
                self.host.server.world_edit_at(t, |w| {
                    w.day_time = if night { 14000 + (w.day_time / 24000) * 24000 } else { 1000 + (w.day_time / 24000) * 24000 };
                    w.weather.raining = rain;
                    w.weather.thundering = thunder;
                });
            }
            // quit and come back
            98 => {
                if self.host.server.net().players.len() > 1 {
                    let t = self.t();
                    let name = self.host.server.net().players[idx].name.clone();
                    self.host.server.lost_connection(idx, t);
                    for _ in 0..self.rng.gen_range(1..30) {
                        self.tick();
                    }
                    self.host.server.login(&name);
                }
            }
            // an end portal under the feet (the stronghold's), or a nether portal frame around the player
            100..=102 => {
                let t = self.t();
                let (bx, by, bz) = (me.x.floor() as i32, me.y.floor() as i32, me.z.floor() as i32);
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            w.set_block_with_metadata(bx + dx, by - 1, bz + dz, 119, 0, 3);
                            w.set_block_with_metadata(bx + dx, by, bz + dz, 0, 0, 3);
                        }
                    }
                });
            }
            103..=105 => {
                let t = self.t();
                let (bx, by, bz) = (me.x.floor() as i32, me.y.floor() as i32, me.z.floor() as i32);
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    // a frame in the x plane around (bx, by, bz): obsidian 4 wide, 5 tall, portal blocks inside
                    for dy in -1..=3 {
                        for dx in -1..=2 {
                            let edge = dy == -1 || dy == 3 || dx == -1 || dx == 2;
                            let id = if edge { 49 } else { 90 };
                            w.set_block_with_metadata(bx + dx, by + dy, bz, id, 0, 2);
                        }
                    }
                    for dx in 0..=1 {
                        for dy in 0..=2 {
                            w.set_block_with_metadata(bx + dx, by + dy, bz + 1, 0, 0, 2);
                            w.set_block_with_metadata(bx + dx, by + dy, bz - 1, 0, 0, 2);
                        }
                    }
                });
            }
            // a respawn request of a player that may be leaving the End
            106 => {
                let t = self.t();
                self.host.server.queue_incoming(idx, t, vec![205, 1]);
            }
            // clicks in whatever window is open (ids: the player's own, the last one given), then maybe closing it
            107..=111 => {
                let counter = self.host.server.net().players[idx].menu_counter;
                for _ in 0..self.rng.gen_range(1..5) {
                    let menu_id = if self.rng.gen_bool(0.5) { 0 } else { counter };
                    let slot = self.rng.gen_range(-1..64);
                    let click_data = self.rng.gen_range(0..2);
                    let action = *[0, 0, 0, 1, 2, 3, 4, 5, 6].get(self.rng.gen_range(0..9)).unwrap();
                    self.send(idx, &InventoryMenuClickSlot { menuId: menu_id, slot, clickData: click_data, interactionId: 1, item: None, action });
                    self.send(idx, &InventoryMenuConfirm { menuId: menu_id, interactionId: 1, accepted: true });
                }
                if self.rng.gen_bool(0.3) {
                    let t = self.t();
                    self.host.server.queue_incoming(idx, t, vec![101, counter as u8]);
                }
            }
            // hurt the player: almost dead (the mobs around finish it), or dead of the void
            112..=114 => {
                let eid = me.eid;
                let low = self.rng.gen_range(1..8) as f32;
                let t = self.t();
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                        p.living.health = low;
                    }
                });
            }
            115 => {
                let t = self.t();
                self.host.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
            }
            // a workstation next to the player (enchanting table, anvil, brewing stand, furnace, chests, hoppers, dispensers, beacon, ...),
            // opened, worked with by clicks (shift-clicks move the inventory in), and closed
            120..=124 => {
                const BLOCKS: [i32; 15] = [116, 145, 117, 61, 54, 146, 154, 23, 158, 130, 138, 84, 25, 58, 47];
                let id = BLOCKS[self.rng.gen_range(0..BLOCKS.len())];
                let (bx, by, bz) = (me.x.floor() as i32 + 1, me.y.floor() as i32, me.z.floor() as i32);
                let t = self.t();
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    w.set_block_with_metadata(bx, by, bz, id, 0, 3);
                    w.set_block_with_metadata(bx, by + 1, bz, 0, 0, 3);
                });
                let held = self.held(idx, &me);
                self.send(idx, &PlayerUse { x: bx, y: by, z: bz, face: 1, itemInHand: held, faceX: 0.5, faceY: 1.0, faceZ: 0.5 });
                let window = self.host.server.net().players[idx].menu_counter % 100 + 1;
                for _ in 0..self.rng.gen_range(3..12) {
                    let slot = self.rng.gen_range(0..50);
                    let action = *[0, 0, 1, 1, 1, 2, 4, 5, 6].get(self.rng.gen_range(0..9)).unwrap();
                    let click_data = if action == 2 { self.rng.gen_range(0..9) } else { self.rng.gen_range(0..2) };
                    self.send(idx, &InventoryMenuClickSlot { menuId: window, slot, clickData: click_data, interactionId: 1, item: None, action });
                    self.send(idx, &InventoryMenuConfirm { menuId: window, interactionId: 1, accepted: true });
                }
                if self.rng.gen_bool(0.5) {
                    let t = self.t();
                    self.host.server.queue_incoming(idx, t, vec![101, window as u8]);
                }
            }
            // chat
            _ => {
                let msg = if self.rng.gen_bool(0.5) { "hello" } else { "/list" };
                self.send(idx, &ChatMessage { message: msg.into(), system: false });
            }
        }
    }

    fn held(&mut self, idx: usize, me: &Info) -> Option<NetItem> {
        let (dim, eid) = (me.dim, me.eid);
        let _ = idx;
        self.host.server.with_net_in(dim, |_n, w| match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => p.inventory.items[p.selected_slot as usize].as_ref().map(net_item),
            _ => None,
        })
    }

    /// Blocks of every kind near a random player, as a builder places them (neighbour updates on).
    fn build(&mut self) {
        let n = self.host.server.net().players.len();
        if n == 0 {
            return;
        }
        let idx = self.rng.gen_range(0..n);
        let Some(me) = info(&mut self.host.server, idx) else { return };
        let ids: Vec<i32> = mc_core::block::all().iter().map(|b| b.id).filter(|&i| i != 0 && i != 7 && i != 36 && i != 34 && i != 95).collect();
        let picks: Vec<(i32, i32, i32, i32, i32)> = (0..self.rng.gen_range(1..12))
            .map(|_| {
                (
                    me.x.floor() as i32 + self.rng.gen_range(-6..=6),
                    me.y.floor() as i32 + self.rng.gen_range(-2..=3),
                    me.z.floor() as i32 + self.rng.gen_range(-6..=6),
                    ids[self.rng.gen_range(0..ids.len())],
                    self.rng.gen_range(0..16),
                )
            })
            .collect();
        let t = self.t();
        self.host.server.world_edit_in_at(me.dim, t, |w| {
            for (x, y, z, id, meta) in picks {
                let meta = if id == 154 { [0, 2, 3, 4, 5][(meta as usize + x as usize) % 5] } else if matches!(id, 29 | 33 | 34) { (meta & 8) | (meta % 6) } else { meta % 16 };
                w.set_block_with_metadata(x, y, z, id, meta, 3);
            }
        });
    }
}

fn common_add(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64) {
    use mc_core::entity::{Entity, PrimedTntEntity};
    let e = match kind {
        20 => Entity::PrimedTnt(PrimedTntEntity::new(x, y, z)),
        41 => w.new_boat(x, y, z),
        42 => w.new_minecart(0, x, y, z),
        43..=46 => w.new_minecart(match kind { 43 => 1, 44 => 2, 45 => 3, _ => 5 }, x, y, z),
        65 => {
            let mut b = w.new_bat(x, y, z);
            mc_core::world::World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, 0.0, 0.0);
            Entity::Bat(b)
        }
        _ => {
            use mc_core::entity::MobKind as M;
            let mk = match kind {
                50 => M::Creeper, 51 => M::Skeleton, 52 => M::Spider, 54 => M::Zombie, 55 => M::Slime, 56 => M::Ghast, 57 => M::ZombiePigman,
                58 => M::Enderman, 59 => M::CaveSpider, 60 => M::Silverfish, 61 => M::Blaze, 62 => M::MagmaCube, 66 => M::Witch, 90 => M::Pig,
                91 => M::Sheep, 92 => M::Cow, 93 => M::Chicken, 94 => M::Squid, 95 => M::Wolf, 96 => M::MushroomCow, 97 => M::SnowGolem,
                98 => M::Ocelot, 99 => M::IronGolem, 100 => M::Horse, _ => M::Villager,
            };
            let mut m = if mk == M::Slime { w.new_slime(x, y, z) } else if mk == M::Enderman { w.new_enderman(x, y, z) } else { w.new_animal(mk, x, y, z) };
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
            Entity::PathMob(Box::new(m))
        }
    };
    let _ = w.add_entity(e);
}

fn one_run(seed: i64, ticks: i32) -> Result<(), String> {
    let mut r = catch_unwind(AssertUnwindSafe(|| Run::new(seed))).map_err(|_| format!("setup: {}", last_panic()))?;
    let server_dir = r.server_dir.clone();
    let mut tick = 0;
    let (mut max_entities, mut deaths) = (0usize, 0);
    let mut kinds_seen: std::collections::BTreeSet<String> = Default::default();
    let mut dims_seen: std::collections::BTreeSet<i32> = Default::default();
    let mut player_eids: std::collections::BTreeMap<u64, String> = Default::default();
    let mut dead_now: std::collections::HashSet<u64> = Default::default();
    let res = catch_unwind(AssertUnwindSafe(|| {
        while tick < ticks {
            tick += 1;
            if tick % 7 == 0 {
                r.build();
            }
            let n = r.host.server.net().players.len();
            for idx in 0..n {
                if r.rng.gen_bool(0.35) {
                    r.act(idx);
                }
                // (a quit inside `act` may have shrunk the list)
                if r.host.server.net().players.len() <= idx {
                    break;
                }
            }
            r.tick();
            if tick % (ticks / 3).max(1) == 0 && tick < ticks {
                r.restart(tick as i64);
            }
            for i in 0..r.host.server.net().players.len() {
                let e = r.host.server.net().players[i].eid;
                player_eids.entry(e).or_insert_with(|| format!("{} first seen t{tick} player idx {i}", r.host.server.net().players[i].name));
            }
            if tick % 10 == 0 {
                for dim in [0, -1, 1] {
                    let (n, kinds) = r.host.server.with_net_in(dim, |_n, w| {
                        let mut k: Vec<String> = Vec::new();
                        for e in w.entity_map.values() {
                            k.push(match e {
                                Entity::PathMob(m) => format!("{:?}", m.kind),
                                other => format!("{:?}", std::mem::discriminant(other)),
                            });
                        }
                        (w.entity_map.len(), k)
                    });
                    max_entities = max_entities.max(n);
                    kinds_seen.extend(kinds);
                    if n > 0 {
                        dims_seen.insert(dim);
                    }
                }
                for i in 0..r.host.server.net().players.len() {
                    if let Some(me) = info(&mut r.host.server, i) {
                        if me.dead && dead_now.insert(me.eid) {
                            deaths += 1;
                        }
                        dims_seen.insert(100 + me.dim);
                    }
                }
            }
        }
    }));
    println!("CHAOS seed {seed} stats: entities<={max_entities} kinds={} deaths={deaths} dims={:?}", kinds_seen.len(), dims_seen);
    let _ = std::fs::remove_dir_all(&server_dir);
    let mut where_is = String::new();
    if res.is_err() {
        if let Some(id) = last_panic().rsplit("(thrower ").next().and_then(|t| t.split(':').next()).and_then(|t| t.trim().parse::<u64>().ok()) {
            for dim in [0, -1, 1] {
                let f = r.host.server.with_net_in(dim, |_n, w| w.entity_map.get(&id).map(|e| format!("{:?} removed={}", std::mem::discriminant(e), e.base().removed)));
                where_is.push_str(&format!(" [thrower {id} in dim {dim}: {f:?}]"));
                where_is.push_str(&format!(" [player eid history: {:?}]", player_eids.get(&id)));
            }
        }
    }
    res.map_err(|_| format!("tick {tick}: {}{where_is} || trace: {}", last_panic(), r.trace.iter().rev().take(12).cloned().collect::<Vec<_>>().join(" | ")))
}

#[test]
fn chaos() {
    let seed0: i64 = std::env::var("CHAOS_SEED0").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let runs: i64 = std::env::var("CHAOS_RUNS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let ticks: i32 = std::env::var("CHAOS_TICKS").ok().and_then(|s| s.parse().ok()).unwrap_or(1200);
    let threads: i64 = std::env::var("CHAOS_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let frames: Vec<String> = bt
            .lines()
            .filter(|l| l.trim_start().starts_with(|c: char| c.is_ascii_digit()) && (l.contains("mc_core::") || l.contains("mc_server::")) && !l.contains("chaos_play") && !l.contains("AssertUnwind") && !l.contains("with_hooks") && !l.contains("core::ops") && !l.contains("panicking") && !l.contains("Option<"))
            .map(|l| l.split("::").skip(1).collect::<Vec<_>>().join("::").trim_end_matches(|c: char| c == ':' || c.is_ascii_hexdigit() || c == 'h').to_string())
            .take(24)
            .collect();
        LAST_PANIC.with(|l| *l.borrow_mut() = format!("{msg} @ {loc} [{}]", frames.join(" < ")));
    }));
    let handles: Vec<_> = (0..threads)
        .map(|th| {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || {
                    let mut bad = 0;
                    for seed in (seed0..seed0 + runs).filter(|s| (s - seed0) % threads == th) {
                        match one_run(seed, ticks) {
                            Ok(()) => println!("CHAOS seed {seed} ok"),
                            Err(e) => {
                                bad += 1;
                                println!("CHAOS seed {seed} PANIC {e}");
                            }
                        }
                    }
                    bad
                })
                .unwrap()
        })
        .collect();
    let bad: i32 = handles.into_iter().map(|h| h.join().unwrap()).sum();
    assert_eq!(bad, 0, "{bad} runs panicked");
}
