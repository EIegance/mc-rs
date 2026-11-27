//! The executor against the Rust integrated server (EXT-SORT-3): a real chest in a real world, the client's window clicks over the memory
//! pipe, and the server's own contents compared with the layout at the end. (EXT-SORT-4 repeats this against the original 1.6.4 server.)

use super::executor::{Part, Request, Speed};
use super::trigger::{self, same_option};
use crate::net_client::{Event, LoginInfo, Remote, Settings};
use crate::player::{OpenContainer, SandboxPlayer};
use mc_core::inv_sort::Order;
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use mc_core::world::World;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

pub(crate) fn host_config(dir: &std::path::Path) -> mc_server::host::HostConfig {
    mc_server::host::HostConfig {
        clock_seed: Some(4242),
        dir: dir.join("world"),
        world_name: "local".into(),
        seed: 4242,
        level_type: "default".into(),
        generate_structures: true,
        generator_settings: String::new(),
        game_mode: 0,
        difficulty: 2,
        monsters: false,
        spawn_animals: false,
        pvp: true,
        view_distance: 3,
        simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
        monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
        mob_caps: mc_core::world::MobCaps::VANILLA,
        mob_difficulty: None,
        breakable_bedrock: None,
        villagers: None,
        worldgen: None,
        worldgen_bounds: None,
        content_packs: false,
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
        max_players: 8,
        spawn_protection: 0,
        allow_flight: true,
        spawn_npcs: true,
        allow_nether: true,
        hardcore: false,
        files: dir.to_path_buf(),
    }
}

/// The game as the executor sees it: the integrated server, the connection, the client's world and the player's menus.
struct Live {
    server: IntegratedServer,
    remote: Remote,
    world: World,
    p: SandboxPlayer,
    eye: (f64, f64, f64),
    _tmp: tempfile::TempDir,
}

impl Live {
    fn new() -> Live {
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let settings = Settings { language: "en_US".into(), view_distance: 3, chat_visibility: 0, chat_colors: true, difficulty: 2, show_cape: true, skin: None };
        let mut remote = Remote::local(pipe, "McLocal", settings);
        let mut steps = 0;
        let info: LoginInfo = loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(info)) => break info,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        };
        let world = crate::game::remote::client_world(&info);
        let mut p = SandboxPlayer::new();
        p.net = true;
        p.creative = false;
        p.inv = mc_core::inventory::PlayerInventory::default();
        let mut l = Live { server, remote, world, p, eye: (0.0, 0.0, 0.0), _tmp: tmp };
        for _ in 0..30 {
            l.step();
        }
        l
    }

    /// `Game::tick_remote` as far as windows go: the executor's clicks join the queue and go out, then the packets of the server are read.
    fn step(&mut self) {
        self.server.step();
        self.p.sort_tick();
        for o in std::mem::take(&mut self.p.net_out) {
            self.remote.send_menu_out(o);
        }
        let mut events = self.remote.tick(&mut self.world);
        loop {
            for e in std::mem::take(&mut events) {
                self.event(e);
            }
            if !self.remote.take_world_switch() {
                break;
            }
            events = self.remote.tick(&mut self.world);
        }
        let (x, y, z) = self.eye;
        self.remote.send_movement(x, y - 1.62, y, z, 0.0, 0.0, true, false, false);
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Teleport { x, eye_y, z, yaw, pitch, .. } => {
                self.eye = (x, eye_y, z);
                self.remote.send_teleport_echo(x, eye_y - 1.62, eye_y, z, yaw, pitch);
            }
            Event::Slot { window, slot, item } => self.p.slot_content(window, slot, item),
            Event::Items { window, items } => self.p.net_items(window, items),
            Event::Confirm { window, id, accepted } => {
                if !accepted {
                    eprintln!("[test] transaction {id} of window {window} refused");
                }
                if self.p.net_confirm(window, id, accepted) {
                    self.remote.send_confirm(window, id);
                }
            }
            Event::CloseWindow(_) => self.p.net_window_closed(),
            Event::OpenWindow { id, kind: 0, slots, at, .. } => {
                // `Game::remote_event`: a chest window over an inventory that is empty until the contents arrive
                let size = slots as usize;
                let chest = MenuKind::Chest(mc_core::world::chests::ChestInventory { parts: vec![(0, 0, 0); size.div_ceil(27)], name: if size == 27 { "container.chest" } else { "container.chestDouble" }, size });
                self.p.replaced_by_window();
                let mut o = OpenContainer::new(chest, "container.chest");
                o.network_id = id;
                o.menu.client = true;
                // (`Game::remote_event`: the block the window belongs to, for the remembered layouts)
                let dim = self.world.dimension;
                o.at = super::remember::block_at(at, dim, size, |x, y, z| self.world.get_block(x, y, z));
                self.p.open = Some(o);
            }
            _ => {}
        }
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    /// The cell the player stands in.
    fn feet(&mut self) -> (i32, i32, i32) {
        use mc_core::entity::Entity;
        let eid = self.server.host.server.net().players[0].eid;
        match self.server.host.server.world.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
            _ => panic!("the player is in the overworld"),
        }
    }

    /// A chest two blocks east of the player on a flat stone floor, holding `items` (slot, stack); the window is opened by a right click.
    fn chest_with(&mut self, items: &[(usize, ItemStack)]) -> (i32, i32, i32) {
        let (px, py, pz) = self.feet();
        let (cx, cy, cz) = (px + 2, py, pz);
        let items = items.to_vec();
        let t = self.server.host.server.net().ticks + 1;
        self.server.host.server.world_edit_at(t, |w| {
            for x in px - 3..=px + 4 {
                for z in pz - 3..=pz + 3 {
                    w.set_block_with_metadata(x, py - 1, z, 1, 0, 2);
                    for y in py..=py + 3 {
                        w.set_block_with_metadata(x, y, z, 0, 0, 2);
                    }
                }
            }
            w.set_block_with_metadata(cx, cy, cz, 54, 2, 2);
            for (slot, stack) in items {
                w.chest_set_item(cx, cy, cz, slot as i32, stack);
            }
        });
        self.run(3);
        (cx, cy, cz)
    }

    fn open(&mut self, (cx, cy, cz): (i32, i32, i32)) {
        self.remote.send_use(cx, cy, cz, 1, &None, (0.5, 1.0, 0.5));
        for _ in 0..40 {
            self.step();
            if self.p.open.as_ref().is_some_and(|_| (0..27).any(|i| self.p.open_slot(i).is_some())) {
                return;
            }
        }
        panic!("the chest window did not open: {:?}", self.p.open.as_ref().map(|o| o.network_id));
    }

    fn server_chest(&mut self, (cx, cy, cz): (i32, i32, i32)) -> Vec<Option<ItemStack>> {
        match self.server.host.server.world.get_block_entity(cx, cy, cz) {
            Some(mc_core::block_entity::BlockEntity::Chest(c)) => c.inventory.clone(),
            other => panic!("no chest: {other:?}"),
        }
    }

    fn sort(&mut self, part: Part, order: Order, speed: Speed) {
        self.p.sort.request(Request { part, order, speed, section: None, kept: Vec::new(), remembered: None });
        let mut n = 0;
        while self.p.sort.busy() {
            self.step();
            n += 1;
            assert!(n < 600, "the sort did not end: {:?}", self.p.sort.log);
        }
        self.run(15);
    }
}

fn chest_items() -> Vec<(usize, ItemStack)> {
    let mut v = Vec::new();
    let pool = [(1, 0, 40), (4, 0, 64), (17, 0, 12), (35, 14, 33), (264, 0, 5), (265, 0, 17), (297, 0, 9), (280, 0, 64), (1, 0, 30), (4, 0, 20), (265, 0, 60), (276, 0, 1), (257, 0, 1)];
    for (k, &(id, meta, n)) in pool.iter().enumerate() {
        v.push((k * 2, ItemStack::new(id, n, meta)));
    }
    v
}

fn dump(v: &[Option<ItemStack>]) -> Vec<Option<(i32, i32, i32)>> {
    v.iter().map(|s| s.as_ref().filter(|s| s.size > 0).map(|s| (s.id, s.metadata, s.size))).collect()
}

#[test]
fn a_chest_is_sorted_by_clicks_and_the_servers_contents_are_the_layout() {
    for (order, speed) in [(Order::Rows, Speed::Fast), (Order::Groups, Speed::Normal), (Order::GroupColumns, Speed::Slow)] {
        let mut l = Live::new();
        let chest = l.chest_with(&chest_items());
        l.open(chest);
        let before = dump(&l.server_chest(chest));
        assert_eq!(before, (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>(), "the client has the server's chest");
        let goal = trigger::goal(&l.p, &Request { part: Part::Container, order, speed, section: None, kept: Vec::new(), remembered: None }).unwrap();
        l.sort(Part::Container, order, speed);
        let after = l.server_chest(chest);
        for (i, want) in goal.target.iter().enumerate() {
            assert!(same_option(after[i].as_ref(), want.as_ref()), "{order:?} {speed:?}: slot {i} is {:?}, the layout wants {:?}; log {:?}", dump(&after)[i], dump(&goal.target)[i], l.p.sort.log);
        }
        // the client's window is the server's
        assert_eq!(dump(&after), (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>());
        assert!(l.p.inv.cursor.is_none(), "the cursor is empty");
        assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{order:?} {speed:?}: {:?}", l.p.sort.log);
        // every item is still there
        let sum = |v: &[Option<(i32, i32, i32)>]| {
            let mut m = std::collections::BTreeMap::new();
            for (id, meta, n) in v.iter().flatten() {
                *m.entry((*id, *meta)).or_insert(0) += n;
            }
            m
        };
        assert_eq!(sum(&dump(&after)), sum(&before));
    }
}

#[test]
fn the_players_inventory_is_sorted_through_window_zero() {
    let mut l = Live::new();
    l.server.host.server.net().cheats = true;
    for cmd in ["/give McLocal 264 5", "/give McLocal 4 40", "/give McLocal 1 64", "/give McLocal 4 30", "/give McLocal 263 12", "/give McLocal 17 9", "/give McLocal 264 3"] {
        l.remote.send_chat(cmd);
        l.run(4);
    }
    l.run(10);
    let has: usize = (0..45).filter(|&i| l.p.menu_slot(i).is_some()).count();
    assert!(has >= 4, "the gives arrived: {has} slots");
    let section = trigger::player_section(&l.p.menu);
    let (inv_before, target) = {
        let g = trigger::goal(&l.p, &Request { part: Part::Player, order: Order::Rows, speed: Speed::Fast, section: None, kept: Vec::new(), remembered: None }).unwrap();
        (section.iter().map(|&s| l.p.menu_slot(s).cloned()).collect::<Vec<_>>(), g.target)
    };
    l.sort(Part::Player, Order::Rows, Speed::Fast);
    // the client's window 0, and the server's own inventory
    for (i, &s) in section.iter().enumerate() {
        assert!(same_option(l.p.menu_slot(s), target[i].as_ref()), "client slot {s}; log {:?}", l.p.sort.log);
    }
    use mc_core::entity::Entity;
    let eid = l.server.host.server.net().players[0].eid;
    let Some(Entity::Player(sp)) = l.server.host.server.world.entity_map.get(&eid) else { panic!("player") };
    for (i, &s) in section.iter().enumerate() {
        assert!(same_option(sp.inventory.items[s].as_ref(), target[i].as_ref()), "server slot {s} is {:?}, the layout wants {:?}; log {:?}", dump(&[sp.inventory.items[s].clone()]), dump(&[target[i].clone()]), l.p.sort.log);
    }
    let n_before: i32 = inv_before.iter().flatten().map(|s| s.size).sum();
    let n_after: i32 = section.iter().filter_map(|&s| sp.inventory.items[s].as_ref()).map(|s| s.size).sum();
    assert_eq!(n_before, n_after, "no item lost");
    assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
}

// ---- Deposit (EXT-SORT-9) ----

impl Live {
    fn deposit(&mut self, mode: mc_core::inv_sort::DepositMode, kept: &[bool]) {
        self.p.sort.request(Request { part: Part::Deposit(mode), order: Order::Groups, speed: Speed::Fast, section: None, kept: kept.to_vec(), remembered: None });
        let mut n = 0;
        while self.p.sort.busy() {
            self.step();
            n += 1;
            assert!(n < 600, "the deposit did not end: {:?}", self.p.sort.log);
        }
        self.run(15);
    }

    /// The server's own inventory: `items[i]` with the layout's index (0..9 the hotbar, 9..36 the main inventory).
    fn server_inventory(&mut self) -> Vec<Option<ItemStack>> {
        use mc_core::entity::Entity;
        let eid = self.server.host.server.net().players[0].eid;
        match self.server.host.server.world.entity_map.get(&eid) {
            Some(Entity::Player(sp)) => (0..36).map(|i| sp.inventory.items[i].clone()).collect(),
            _ => panic!("the player"),
        }
    }

    fn give(&mut self, id: i32, n: i32) {
        self.remote.send_chat(&format!("/give McLocal {id} {n}"));
        self.run(4);
    }
}

fn total(v: &[Option<ItemStack>], id: i32) -> i32 {
    v.iter().flatten().filter(|s| s.id == id).map(|s| s.size).sum()
}

/// A chest with stone (3 stacks of different counts), apples and a diamond; the player carries stone, cobblestone, dirt, apples, coal, diamonds
/// and a sword. Returns the live game with the chest open.
fn deposit_game() -> (Live, (i32, i32, i32)) {
    let mut l = Live::new();
    l.server.host.server.net().cheats = true;
    let chest = l.chest_with(&[(0, ItemStack::new(1, 40, 0)), (1, ItemStack::new(1, 64, 0)), (4, ItemStack::new(260, 5, 0)), (9, ItemStack::new(264, 2, 0))]);
    for (id, n) in [(1, 50), (4, 33), (3, 20), (260, 10), (263, 9), (264, 4), (276, 1)] {
        l.give(id, n);
    }
    l.run(10);
    l.open(chest);
    (l, chest)
}

#[test]
fn the_smart_deposit_moves_matching_stacks_into_the_servers_chest() {
    use mc_core::inv_sort::DepositMode;
    let (mut l, chest) = deposit_game();
    let inv_before = l.server_inventory();
    assert_eq!(total(&inv_before, 1), 50, "the gives arrived");
    // the slot with the cobblestone is kept (it matches by group, and stays)
    let first = (0..36).find(|&i| inv_before[i].as_ref().is_some_and(|s| s.id == 4)).unwrap();
    let mut kept = vec![false; 36];
    kept[first] = true;
    let kept_stack = inv_before[first].clone();
    let before_chest = l.server_chest(chest);
    l.deposit(DepositMode::Smart, &kept);
    let chest_after = l.server_chest(chest);
    let inv_after = l.server_inventory();
    assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
    assert!(l.p.inv.cursor.is_none());
    // the kept slot is untouched
    assert!(same_option(inv_after[first].as_ref(), kept_stack.as_ref()), "the kept slot");
    // what matched went in (unless it was the kept stack), what did not stayed
    let kept_id = kept_stack.as_ref().map(|s| s.id);
    let moved = |id: i32| total(&chest_after, id) - total(&before_chest, id);
    for id in [1, 4, 260, 264, 263] {
        let expect = total(&inv_before, id) - if kept_id == Some(id) { kept_stack.as_ref().unwrap().size } else { 0 };
        assert_eq!(moved(id), expect, "item {id}: deposited");
        assert_eq!(total(&inv_after, id), total(&inv_before, id) - expect, "item {id}: left in the inventory");
    }
    assert_eq!(moved(3), 0, "dirt is another group");
    assert_eq!(moved(263), 9, "coal is of the group of the diamond");
    assert_eq!(moved(276), 0, "the sword does not match");
    // the client's window is the server's
    assert_eq!(dump(&chest_after), (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>());
    // stone topped up, in the cells it had, the remaining 26 a new stack
    assert_eq!(chest_after[1].as_ref().map(|s| (s.id, s.size)), Some((1, 64)));
    assert_eq!(chest_after[0].as_ref().map(|s| (s.id, s.size)), Some((1, 64)), "the 40 stone is topped up to 64");
    assert_eq!(chest_after.iter().flatten().filter(|s| s.id == 1 && s.size == 26).count(), 1);
}

#[test]
fn the_deposit_all_puts_everything_that_is_not_kept_into_the_chest_sorted() {
    use mc_core::inv_sort::DepositMode;
    let (mut l, chest) = deposit_game();
    let inv_before = l.server_inventory();
    let first = (0..36).find(|&i| inv_before[i].as_ref().is_some_and(|s| s.id == 4)).unwrap();
    let mut kept = vec![false; 36];
    kept[first] = true;
    let kept_stack = inv_before[first].clone();
    l.deposit(DepositMode::All, &kept);
    let chest_after = l.server_chest(chest);
    let inv_after = l.server_inventory();
    assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
    for (i, s) in inv_after.iter().enumerate() {
        if i == first {
            assert!(same_option(s.as_ref(), kept_stack.as_ref()), "the kept slot");
        } else {
            assert!(s.is_none(), "slot {i} still holds {:?}", s.as_ref().map(|s| (s.id, s.size)));
        }
    }
    for id in [1, 4, 3, 260, 263, 264, 276] {
        let kept_n = if kept_stack.as_ref().map(|s| s.id) == Some(id) { kept_stack.as_ref().unwrap().size } else { 0 };
        let want = match id {
            1 => 40 + 64 + 50,
            4 => 33,
            3 => 20,
            260 => 5 + 10,
            263 => 9,
            264 => 2 + 4,
            _ => 1,
        } - kept_n;
        assert_eq!(total(&chest_after, id), want, "item {id}");
    }
    // the chest is the Groups layout of its contents
    let stacks: Vec<ItemStack> = chest_after.iter().flatten().cloned().collect();
    let merged: Vec<Option<ItemStack>> = mc_core::inv_sort::merged_multiset(&stacks).into_iter().map(Some).collect();
    let want = mc_core::inv_sort::layout(&merged, &mc_core::inv_sort::Grid::chest(3), Order::Groups);
    for (i, w) in want.iter().enumerate() {
        assert!(same_option(chest_after[i].as_ref(), w.as_ref()), "cell {i} is {:?}, the preset wants {:?}", dump(&chest_after)[i], dump(&want)[i]);
    }
    assert_eq!(dump(&chest_after), (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>());
}

#[test]
fn a_full_chest_takes_what_fits_and_the_rest_stays_in_the_inventory() {
    use mc_core::inv_sort::DepositMode;
    let mut l = Live::new();
    l.server.host.server.net().cheats = true;
    // 26 cells hold pickaxes of different wear (they never top up), cell 26 holds 60 stone
    let mut items: Vec<(usize, ItemStack)> = (0..26).map(|i| (i, ItemStack::new(257, 1, i as i32 * 3))).collect();
    items.push((26, ItemStack::new(1, 60, 0)));
    let chest = l.chest_with(&items);
    for (id, n) in [(1, 20), (264, 3), (4, 5)] {
        l.give(id, n);
    }
    l.run(10);
    l.open(chest);
    l.deposit(DepositMode::All, &[false; 36]);
    let chest_after = l.server_chest(chest);
    let inv_after = l.server_inventory();
    assert_eq!(total(&chest_after, 1), 64, "four stone fit in the partial stack");
    assert_eq!(total(&inv_after, 1), 16);
    assert_eq!(total(&inv_after, 264), 3, "no free cell: the diamonds stay");
    assert_eq!(total(&inv_after, 4), 5);
    assert_eq!(chest_after.iter().flatten().count(), 27, "the chest is full");
    assert!(l.p.inv.cursor.is_none());
    assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
}

/// The editor's saved layout is what the sort key produces (EXT-SORT-6): a layout written to `rust-sorting.txt` the way the editor's Done writes it, read
/// back as the key press does (`store::active_layout`), and the server's own inventory at the end is `resolve`'s arrangement of it.
#[test]
fn a_saved_layout_is_what_the_sort_key_produces_on_the_integrated_server() {
    use super::store;
    use mc_core::inv_sort::{Rule, ToolType};
    let mut l = Live::new();
    l.server.host.server.net().cheats = true;
    // a hotbar and a main inventory in the wrong order
    for cmd in ["/give McLocal 4 40", "/give McLocal 297 5", "/give McLocal 50 20", "/give McLocal 276 1", "/give McLocal 278 1", "/give McLocal 3 16", "/give McLocal 264 3"] {
        l.remote.send_chat(cmd);
        l.run(4);
    }
    l.run(10);
    // the layout the editor would save: pickaxe, sword and food in the first three slots, torches last, the third main slot locked
    let dir = tempfile::tempdir().unwrap();
    let mut ed = crate::inv_sort::edit::Editor::open(mc_core::inv_sort::SortingFile::default(), "McLocal", Some("world-live"));
    ed.new_layout("Test").unwrap();
    for (slot, rule) in [(0, Rule::tool(ToolType::Pickaxe)), (1, Rule::tool(ToolType::Sword)), (2, Rule::Food), (8, Rule::Item { id: 50, meta: 0 })] {
        ed.select(slot);
        assert!(ed.set_rule(rule));
    }
    ed.select(11);
    ed.toggle_locked();
    ed.use_here();
    let entry = ed.commit();
    store::save_player(&store::path(dir.path()), &entry).unwrap();
    store::set_scope(Some("world-live"));
    let layout = store::active_layout(dir.path(), "McLocal").expect("the saved layout is found");
    assert!(trigger::has_rules(&layout));
    // what resolve makes of the server's inventory now
    let inv_before: Vec<Option<ItemStack>> = {
        use mc_core::entity::Entity;
        let eid = l.server.host.server.net().players[0].eid;
        let Some(Entity::Player(sp)) = l.server.host.server.world.entity_map.get(&eid) else { panic!("player") };
        sp.inventory.items.to_vec()
    };
    assert_eq!(dump(&inv_before), (0..36).map(|i| l.p.menu_slot(if i < 9 { 36 + i } else { i }).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>(), "the client has the server's inventory");
    let want = mc_core::inv_sort::resolve(&inv_before, &layout, &mc_core::inv_sort::Options { inventory_order: Order::Rows, ..Default::default() }).target;
    assert_eq!(want[0].as_ref().map(|s| s.id), Some(278), "resolve puts the pickaxe first");
    // R
    trigger::press_with(&mut l.p, None, Order::Rows, Speed::Fast, Some(layout));
    let mut n = 0;
    while l.p.sort.busy() {
        l.step();
        n += 1;
        assert!(n < 800, "the sort did not end: {:?}", l.p.sort.log);
    }
    l.run(15);
    use mc_core::entity::Entity;
    let eid = l.server.host.server.net().players[0].eid;
    let Some(Entity::Player(sp)) = l.server.host.server.world.entity_map.get(&eid) else { panic!("player") };
    for i in 0..36 {
        if i == 11 {
            assert!(same_option(sp.inventory.items[i].as_ref(), inv_before[i].as_ref()), "the locked slot is untouched");
            continue;
        }
        assert!(same_option(sp.inventory.items[i].as_ref(), want[i].as_ref()), "server slot {i} is {:?}, the layout wants {:?}; log {:?}", dump(&[sp.inventory.items[i].clone()]), dump(&[want[i].clone()]), l.p.sort.log);
    }
    assert_eq!([0, 1, 2, 8].map(|i| sp.inventory.items[i].as_ref().map(|s| s.id)), [Some(278), Some(276), Some(297), Some(50)]);
    assert!(l.p.inv.cursor.is_none());
    assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
}

// ---- Shift / Ctrl actions, remembered chests (EXT-SORT-7) ----

mod modifiers {
    use super::*;
    use crate::inv_sort::trigger::{do_act, Env, Modifier};

    fn env(dir: &std::path::Path) -> Env<'_> {
        Env { game_dir: dir, player: "McLocal", scope: Some("world-live".into()), chest: Order::Rows, inventory: Order::Rows, speed: Speed::Fast }
    }

    fn press(l: &mut Live, part: Part, m: Modifier, dir: &std::path::Path) {
        assert!(do_act(&mut l.p, part, m, &env(dir)), "the combination does something here");
        let mut n = 0;
        while l.p.sort.busy() {
            l.step();
            n += 1;
            assert!(n < 600, "the sort did not end: {:?}", l.p.sort.log);
        }
        l.run(15);
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mcr-sort7-live-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ctrl_r_remembers_the_servers_chest_and_a_later_sort_follows_it() {
        let d = tmp("remember");
        let mut l = Live::new();
        // cobblestone in cell 0, coal in 5, stone in 9, a diamond in 20: the player's own arrangement
        let chest = l.chest_with(&[(0, ItemStack::new(4, 64, 0)), (5, ItemStack::new(263, 10, 0)), (9, ItemStack::new(1, 20, 0)), (20, ItemStack::new(264, 3, 0))]);
        l.open(chest);
        let at = l.p.open.as_ref().unwrap().at.expect("the window knows its block (the use packet named it)");
        assert_eq!((at.x, at.y, at.z, at.dim, at.ender), (chest.0, chest.1, chest.2, 0, false));
        let arranged = dump(&l.server_chest(chest));
        press(&mut l, Part::Container, Modifier::Ctrl, &d);
        assert_eq!(l.p.overlay_message, "Layout remembered");
        let text = std::fs::read_to_string(crate::inv_sort::store::path(&d)).unwrap();
        assert!(text.contains(&format!("chest world-live 0 {} {} {} 27 = 0:4:0 5:263:0 9:1:0 20:264:0", chest.0, chest.1, chest.2)), "{text}");
        // a plain tidy by rows packs the items to the front (the test's own request carries no remembered layout)
        l.sort(Part::Container, Order::Rows, Speed::Fast);
        let packed = dump(&l.server_chest(chest));
        assert_ne!(packed, arranged, "the sort moved things");
        assert!(packed[..4].iter().all(Option::is_some) && packed[4..].iter().all(Option::is_none));
        // R: the remembered layout brings every kind back to its cell, on the server
        press(&mut l, Part::Container, Modifier::None, &d);
        let after = dump(&l.server_chest(chest));
        assert_eq!(after, arranged, "the chest is as it was remembered; log {:?}", l.p.sort.log);
        assert_eq!(dump(&l.server_chest(chest)), (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>(), "the client has the server's chest");
        assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
        // Ctrl + R again forgets: R then sorts by the chest order alone
        press(&mut l, Part::Container, Modifier::Ctrl, &d);
        assert_eq!(l.p.overlay_message, "Layout forgotten");
        press(&mut l, Part::Container, Modifier::None, &d);
        let plain = dump(&l.server_chest(chest));
        assert!(plain[..4].iter().all(Option::is_some) && plain[4..].iter().all(Option::is_none), "{plain:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A game with the hotbar full of single items, so that what the gives add lands in the main inventory.
    fn full_hotbar_game() -> Live {
        let mut l = Live::new();
        l.server.host.server.net().cheats = true;
        for id in 281..290 {
            l.give(id, 1);
        }
        l
    }

    #[test]
    fn shift_r_over_the_chest_quick_stacks_the_matching_inventory_stacks() {
        let d = tmp("quick");
        let mut l = full_hotbar_game();
        let chest = l.chest_with(&[(3, ItemStack::new(4, 30, 0)), (8, ItemStack::new(263, 10, 0)), (12, ItemStack::new(1, 5, 0))]);
        for (id, n) in [(4, 50), (3, 64), (263, 25)] {
            l.give(id, n);
        }
        l.run(10);
        l.open(chest);
        let inv_before = l.server_inventory();
        assert_eq!((total(&inv_before, 4), total(&inv_before, 3), total(&inv_before, 263)), (50, 64, 25), "the gives arrived");
        assert!((0..9).all(|i| inv_before[i].is_some()), "the hotbar is full");
        press(&mut l, Part::Container, Modifier::Shift, &d);
        let (chest_after, inv_after) = (l.server_chest(chest), l.server_inventory());
        assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
        assert_eq!((total(&chest_after, 4), total(&chest_after, 263), total(&chest_after, 1), total(&chest_after, 3)), (80, 35, 5, 0));
        assert_eq!((total(&inv_after, 4), total(&inv_after, 263), total(&inv_after, 3)), (0, 0, 64), "the dirt stays: the chest has none");
        assert_eq!(dump(&inv_after[..9]), dump(&inv_before[..9]), "the hotbar is never moved");
        // the chest is laid out afresh (Rows): packed from the front
        let n = chest_after.iter().take_while(|s| s.is_some()).count();
        assert!(n >= 3 && chest_after[n..].iter().all(Option::is_none), "{:?}", dump(&chest_after));
        assert_eq!(dump(&chest_after), (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn restock_fills_the_ruled_hotbar_slots_from_the_servers_chest() {
        use mc_core::inv_sort::{Layout, Rule};
        let d = tmp("restock");
        let mut l = Live::new();
        l.server.host.server.net().cheats = true;
        l.give(50, 10); // torches, hotbar slot 0
        let chest = l.chest_with(&[(4, ItemStack::new(50, 50, 0)), (6, ItemStack::new(50, 30, 0)), (10, ItemStack::new(4, 7, 0))]);
        l.run(10);
        l.open(chest);
        let mut lay = Layout::empty();
        lay.set_rules(0, vec![Rule::Item { id: 50, meta: 0 }]).unwrap();
        lay.set_rules(1, vec![Rule::ItemType { id: 4 }]).unwrap(); // an empty slot that takes cobblestone
        l.p.sort.layout = Some(lay);
        l.sort(Part::Restock, Order::Rows, Speed::Fast);
        let (chest_after, inv_after) = (l.server_chest(chest), l.server_inventory());
        assert!(!l.p.sort.log.iter().any(|m| m.contains("refused") || m.contains("giving up")), "{:?}", l.p.sort.log);
        assert_eq!(inv_after[0].as_ref().map(|s| (s.id, s.size)), Some((50, 64)), "h1 is topped up");
        assert_eq!(inv_after[1].as_ref().map(|s| (s.id, s.size)), Some((4, 7)), "h2 takes the cobblestone");
        assert_eq!(total(&chest_after, 50), 80 - 54);
        assert_eq!(total(&chest_after, 4), 0);
        assert_eq!(dump(&chest_after), (0..27).map(|i| l.p.open_slot(i).map(|s| (s.id, s.metadata, s.size))).collect::<Vec<_>>());
        assert!(l.p.inv.cursor.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
