//! EXT-SORT-2: the click planner (design `docs/extensions/inventory-sorting-design.md` 7 and 14.2). Every plan is replayed
//! here, independently of the planner, with `mc_core::menu::Menu::click` on clones of the window.

use std::collections::{BTreeMap, HashMap, VecDeque};

use mc_core::enchant::add_enchantment;
use mc_core::inv_sort::plan::{merge_sequence, MODE_COLLECT, MODE_SWAP};
use mc_core::inv_sort::{layout, max_stack, merged_multiset, plan, section_stacks, Grid, Kind, Order, Plan, PlanError, PlanOpts};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::item_table::ITEMS;
use mc_core::menu::{slot_of, HorseCtx, Menu, MenuKind, PlayerMenu};
use mc_core::world::chests::ChestInventory;
use mc_jvm::JavaRandom;

const ORDERS: [Order; 4] = [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns];

// ---- windows ----

#[derive(Clone, Copy, Debug)]
enum Win {
    Player,
    Chest27,
    Chest54,
    Hopper,
    Dispenser,
    Horse,
}

const WINS: [Win; 6] = [Win::Player, Win::Chest27, Win::Chest54, Win::Hopper, Win::Dispenser, Win::Horse];

fn new_menu(w: Win) -> PlayerMenu {
    PlayerMenu::new(match w {
        Win::Player => MenuKind::Player,
        Win::Chest27 => MenuKind::Chest(ChestInventory { parts: vec![], name: "container.chest", size: 27 }),
        Win::Chest54 => MenuKind::Chest(ChestInventory { parts: vec![], name: "container.chestDouble", size: 54 }),
        Win::Hopper => MenuKind::Hopper(0, 0, 0),
        Win::Dispenser => MenuKind::Dispenser(0, 0, 0),
        Win::Horse => MenuKind::Horse(HorseCtx { horse: 1, armor: false, size: 17, chest: true }),
    })
}

/// The container slots of a window (the sortable part) and the grid of a layout for them.
fn container(w: Win) -> (Vec<usize>, Grid) {
    match w {
        Win::Player => ((9..36).collect(), Grid::new(9, 3)),
        Win::Chest27 => ((0..27).collect(), Grid::chest(3)),
        Win::Chest54 => ((0..54).collect(), Grid::chest(6)),
        Win::Hopper => ((0..5).collect(), Grid::new(5, 1)),
        Win::Dispenser => ((0..9).collect(), Grid::new(3, 3)),
        Win::Horse => ((2..17).collect(), Grid::new(5, 3)),
    }
}

// ---- random stacks ----

struct Gen {
    rnd: JavaRandom,
}

impl Gen {
    fn int(&self, n: i32) -> i32 {
        self.rnd.next_int_bounded(n)
    }

    fn chance(&self, n: i32) -> bool {
        self.int(n) == 0
    }

    /// A few kinds that the case draws from: stackables, tools with damage, enchanted and named stacks.
    fn pool(&self) -> Vec<ItemStack> {
        let k = 1 + self.int(8);
        (0..k)
            .map(|_| {
                let p = &ITEMS[self.int(ITEMS.len() as i32) as usize];
                let meta = if p.max_damage > 0 {
                    if self.chance(2) {
                        0
                    } else {
                        self.int(p.max_damage / 2 + 1)
                    }
                } else if p.has_custom_data {
                    self.int(4)
                } else {
                    0
                };
                let mut s = ItemStack::new(p.id, 1, meta);
                if self.chance(6) {
                    add_enchantment(&mut s, self.int(22), 1 + self.int(5));
                }
                s
            })
            .collect()
    }

    fn stack(&self, pool: &[ItemStack]) -> ItemStack {
        let mut s = pool[self.int(pool.len() as i32) as usize].copy();
        let max = max_stack(s.id);
        s.size = match self.int(10) {
            0..=3 => max,
            4..=6 => 1.min(max),
            _ => 1 + self.int(max),
        };
        s
    }

    /// The window filled at random: the container (density `fill`/10), the player's inventory, armour, the crafting
    /// grid of window 0. Every slot may hold a kind of the pool, so kinds also stand outside the section.
    fn fill(&self, w: Win, pool: &[ItemStack]) -> (PlayerInventory, PlayerMenu) {
        let mut menu = new_menu(w);
        let mut inv = PlayerInventory::default();
        let density = 1 + self.int(10);
        for g in menu.grid.iter_mut() {
            *g = (self.int(10) < density).then(|| self.stack(pool));
        }
        let pd = 1 + self.int(10);
        for i in inv.items.iter_mut() {
            *i = (self.int(10) < pd).then(|| self.stack(pool));
        }
        for a in inv.armor.iter_mut() {
            *a = self.chance(3).then(|| self.stack(pool));
        }
        if matches!(w, Win::Player) {
            menu.result = None;
        }
        (inv, menu)
    }
}

// ---- replay and checks ----

fn eq(a: Option<&ItemStack>, b: Option<&ItemStack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.id == b.id && a.size == b.size && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())
        }
        _ => false,
    }
}

/// `(id, damage, tag bytes)` to the total count of all stacks in the window including the cursor.
fn totals(inv: &PlayerInventory, menu: &PlayerMenu) -> BTreeMap<Kind, i64> {
    let mut t = BTreeMap::new();
    let mut add = |s: Option<&ItemStack>| {
        if let Some(s) = s {
            *t.entry(Kind::of(s)).or_insert(0) += i64::from(s.size);
        }
    };
    for s in 0..menu.slots() {
        add(slot_of(inv, menu, s));
    }
    for a in &inv.armor {
        add(a.as_ref());
    }
    add(inv.cursor.as_ref());
    t
}

/// The click bound of design 7.7 for the plan, from the instance.
fn bound(inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize], p: &Plan) -> usize {
    let mut nk: HashMap<Kind, usize> = HashMap::new();
    let mut count = |s: &ItemStack| {
        if s.size < max_stack(s.id) {
            *nk.entry(Kind::of(s)).or_insert(0) += 1;
        }
    };
    for &s in section {
        slot_of(inv, menu, s).into_iter().for_each(&mut count);
    }
    inv.cursor.iter().for_each(&mut count);
    let merge: usize = nk.values().map(|n| if *n >= 2 { 3 * n } else { 0 }).sum();
    let pre = nk.values().sum::<usize>() + 1;
    pre + merge + p.stats.moving + p.stats.cursor_cycles() + 3 * p.stats.fixed_kinds
}

/// Replay `plan` on clones with the real click code and check everything the design demands.
fn check(inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize], target: &[Option<ItemStack>], p: &Plan, what: &str) {
    let mut i2 = inv.clone();
    let mut m2 = menu.clone();
    let before = totals(inv, menu);
    for (n, st) in p.steps.iter().enumerate() {
        assert!(eq(slot_of(&i2, &m2, st.slot), st.pre_slot.as_ref()), "{what}: step {n} pre slot");
        assert!(eq(i2.cursor.as_ref(), st.pre_cursor.as_ref()), "{what}: step {n} pre cursor");
        assert!(matches!(st.action, 0 | 2 | 6), "{what}: step {n} mode {}", st.action);
        match st.action {
            MODE_SWAP => {
                assert!((0..9).contains(&st.click_data), "{what}: hotbar button");
                // never on a container slot: there vanilla does addItem instead of a swap
                assert!(st.slot >= m2.main_start(), "{what}: X on a container slot {}", st.slot);
            }
            _ => assert_eq!(st.click_data, 0),
        }
        assert!(section.contains(&st.slot), "{what}: step {n} clicks slot {} outside the section", st.slot);
        let mut me = Menu { inv: &mut i2, menu: &mut m2, creative: false, events: Vec::new(), world: None };
        me.click(st.slot as i32, st.click_data, st.action);
        assert!(me.events.iter().all(|e| !matches!(e, mc_core::menu::MenuEvent::Drop(_))), "{what}: a click dropped an item");
    }
    assert!(i2.cursor.is_none(), "{what}: the cursor is not empty");
    for (i, &s) in section.iter().enumerate() {
        assert!(eq(slot_of(&i2, &m2, s), target[i].as_ref()), "{what}: slot {s} is {:?}, wanted {:?}", slot_of(&i2, &m2, s).map(|x| (x.id, x.size, x.metadata)), target[i].as_ref().map(|x| (x.id, x.size, x.metadata)));
    }
    for s in 0..m2.slots() {
        if !section.contains(&s) {
            assert!(eq(slot_of(&i2, &m2, s), slot_of(inv, menu, s)), "{what}: slot {s} outside the section changed");
        }
    }
    for a in 0..4 {
        assert!(eq(i2.armor[a].as_ref(), inv.armor[a].as_ref()), "{what}: armour {a} changed");
    }
    // counts and NBT per kind are conserved: nothing merged across kinds, nothing lost
    assert_eq!(before, totals(&i2, &m2), "{what}: the per-kind totals changed");
    let b = bound(inv, menu, section, p);
    assert!(p.clicks() <= b, "{what}: {} clicks exceed the bound {b}: {:?}", p.clicks(), p.stats);
    assert_eq!(p.stats.pre + p.stats.merge + p.stats.permute + p.stats.fixup, p.clicks(), "{what}: stats");
}

fn target_by(layout_of: impl Fn(&[Option<ItemStack>]) -> Vec<Option<ItemStack>>, inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize]) -> Option<Vec<Option<ItemStack>>> {
    let merged: Vec<Option<ItemStack>> = merged_multiset(&section_stacks(inv, menu, section)).into_iter().map(Some).collect();
    (merged.len() <= section.len()).then(|| layout_of(&merged))
}

fn random_target(g: &Gen, inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize]) -> Option<Vec<Option<ItemStack>>> {
    let merged = merged_multiset(&section_stacks(inv, menu, section));
    if merged.len() > section.len() {
        return None;
    }
    let mut cells: Vec<usize> = (0..section.len()).collect();
    for i in (1..cells.len()).rev() {
        cells.swap(i, g.int(i as i32 + 1) as usize);
    }
    let mut t = vec![None; section.len()];
    for (s, c) in merged.into_iter().zip(cells) {
        t[c] = Some(s);
    }
    Some(t)
}

/// The cursor stack of a full section fits when same-kind stacks have the room for all of it.
fn fits_cursor(inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize]) -> bool {
    let c = inv.cursor.as_ref().unwrap();
    let room: i32 = section.iter().filter_map(|&s| slot_of(inv, menu, s)).filter(|s| Kind::of(s) == Kind::of(c)).map(|s| max_stack(s.id) - s.size).sum();
    room >= c.size
}

fn run_case(g: &Gen, case: usize, stats: &mut Stats) {
    let w = WINS[g.int(WINS.len() as i32) as usize];
    let pool = g.pool();
    let (mut inv, menu) = g.fill(w, &pool);
    if g.chance(4) {
        inv.cursor = Some(g.stack(&pool));
    }
    let (cont, grid) = container(w);
    // what to sort: the container; for window 0 also the hotbar alone and main + hotbar; chest windows also the player
    // part and the whole window (random targets)
    let variant = g.int(10);
    let (section, mut target): (Vec<usize>, Option<Vec<Option<ItemStack>>>) = {
        let order = ORDERS[g.int(4) as usize];
        match (w, variant) {
            (Win::Player, 0..=2) => {
                let sec: Vec<usize> = (9..45).collect();
                let t = target_by(|m| layout(m, &Grid::new(9, 4), order), &inv, &menu, &sec);
                (sec, t)
            }
            (Win::Player, 3) => {
                let sec: Vec<usize> = (36..45).collect();
                let t = target_by(|m| layout(m, &Grid::new(9, 1), order), &inv, &menu, &sec);
                (sec, t)
            }
            (Win::Player, 4..=5) => {
                let sec = cont.clone();
                let t = random_target(g, &inv, &menu, &sec);
                (sec, t)
            }
            (Win::Player, _) => {
                let sec = cont.clone();
                let t = target_by(|m| layout(m, &grid, order), &inv, &menu, &sec);
                (sec, t)
            }
            (_, 0..=1) => {
                let mut sec = cont.clone();
                sec.extend(menu.main_start()..menu.main_start() + 36);
                let t = random_target(g, &inv, &menu, &sec);
                (sec, t)
            }
            (_, 2) => {
                let sec: Vec<usize> = (menu.main_start()..menu.main_start() + 36).collect();
                let t = target_by(|m| layout(m, &Grid::new(9, 4), order), &inv, &menu, &sec);
                (sec, t)
            }
            (_, 3 | 4) => {
                // variant 3: some slots are locked (left out of the section, they must not change)
                let mut sec = cont.clone();
                if variant == 3 {
                    for _ in 0..3 {
                        sec.remove(g.int(sec.len() as i32) as usize);
                    }
                }
                let t = random_target(g, &inv, &menu, &sec);
                (sec, t)
            }
            _ => {
                let sec = cont.clone();
                let t = target_by(|m| layout(m, &grid, order), &inv, &menu, &sec);
                (sec, t)
            }
        }
    };
    let what = format!("case {case} {w:?} variant {variant}");
    let opts = PlanOpts { use_collect: !g.chance(5), use_hotbar_swap: !g.chance(5), ..PlanOpts::default() };
    // a cursor stack that has no room in a full section: the sort does nothing
    let stuck = inv.cursor.is_some() && section.iter().all(|&s| slot_of(&inv, &menu, s).is_some());
    match target.take() {
        None => {
            // more stacks than slots: only a cursor stack that does not fit can cause it
            let r = plan(&inv, &menu, &section, &vec![None; section.len()], &opts);
            assert!(stuck && matches!(r, Err(PlanError::CursorStuck)), "{what}: {r:?}");
            stats.stuck += 1;
        }
        Some(t) if stuck && !fits_cursor(&inv, &menu, &section) => {
            let r = plan(&inv, &menu, &section, &t, &opts);
            assert_eq!(r.unwrap_err(), PlanError::CursorStuck, "{what}");
            stats.stuck += 1;
        }
        Some(t) => {
            let p = plan(&inv, &menu, &section, &t, &opts).unwrap_or_else(|e| {
                let dump: Vec<_> = section.iter().map(|&s| slot_of(&inv, &menu, s).map(|x| (x.id, x.metadata, x.size))).collect();
                panic!("{what}: {e}; section {dump:?}, cursor {:?}", inv.cursor.as_ref().map(|x| (x.id, x.metadata, x.size)))
            });
            check(&inv, &menu, &section, &t, &p, &what);
            if case.is_multiple_of(50) {
                let again = plan(&inv, &menu, &section, &t, &opts).unwrap();
                let key = |p: &Plan| p.steps.iter().map(|s| (s.slot, s.click_data, s.action)).collect::<Vec<_>>();
                assert_eq!(key(&p), key(&again), "{what}: the plan is deterministic");
            }
            let changed = section.iter().enumerate().filter(|&(i, &s)| !eq(slot_of(&inv, &menu, s), t[i].as_ref())).count();
            let key = match (w, variant) {
                (Win::Player, 0..=3) => 0,
                (Win::Chest27, 5..=9) => 1,
                (Win::Chest54, 5..=9) => 2,
                _ => 3,
            };
            stats.add(key, changed, p.clicks());
            stats.hot += p.stats.comps.iter().filter(|c| c.hot).count();
            stats.collects += p.stats.collects;
            stats.fixups += p.stats.fixed_kinds;
        }
    }
}

#[derive(Default)]
struct Stats {
    changed: [usize; 4],
    clicks: [usize; 4],
    cases: [usize; 4],
    hot: usize,
    collects: usize,
    fixups: usize,
    stuck: usize,
}

impl Stats {
    fn add(&mut self, k: usize, changed: usize, clicks: usize) {
        self.changed[k] += changed;
        self.clicks[k] += clicks;
        self.cases[k] += 1;
    }
}

/// 20 000 seeded cases (design 14.2): all windows, all four orders, random targets, kinds with damage, tags, partial
/// and full stacks, empties, a cursor stack at the start.
#[test]
fn property_plans_reach_the_target() {
    let g = Gen { rnd: JavaRandom::new(20261025) };
    let mut stats = Stats::default();
    let n = std::env::var("INV_SORT_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(if cfg!(debug_assertions) { 2000 } else { 20000 });
    for case in 0..n {
        run_case(&g, case, &mut stats);
    }
    let name = ["window 0 main+hotbar", "chest 27", "chest 54", "other"];
    for (k, name) in name.iter().enumerate() {
        println!("{name}: {} cases, {} changed slots, {} clicks ({:.2} clicks per changed slot)", stats.cases[k], stats.changed[k], stats.clicks[k], stats.clicks[k] as f64 / stats.changed[k].max(1) as f64);
    }
    println!("hotbar-swap components {}, collect merges {}, phase C kinds {}, stuck cursors {}", stats.hot, stats.collects, stats.fixups, stats.stuck);
    assert!(stats.hot > 100 && stats.collects > 10 && stats.fixups > 10 && stats.stuck > 0, "every path of the planner was exercised");
}

// ---- exactness and optimality ----

fn full(id: i32, meta: i32) -> ItemStack {
    ItemStack::new(id, max_stack(id), meta)
}

/// Permutation-only instances: every stack full (or unstackable), so no merging and no partial stack. The cost is
/// `|R| + cycles` on a cursor window, exactly the planner's own accounting.
#[test]
fn permutation_cost_is_exact() {
    let g = Gen { rnd: JavaRandom::new(77) };
    let kinds = [full(1, 0), full(1, 1), full(267, 0), full(268, 0), full(276, 0), full(357, 0)];
    for case in 0..4000 {
        let w = [Win::Chest27, Win::Chest54, Win::Player][g.int(3) as usize];
        let (inv0, mut menu) = (PlayerInventory::default(), new_menu(w));
        let mut inv = inv0;
        let (section, _) = container(w);
        let section: Vec<usize> = if matches!(w, Win::Player) { (9..45).collect() } else { section };
        let k = 1 + g.int(5) as usize;
        let density = 2 + g.int(9);
        let pick = |g: &Gen| (g.int(10) < density).then(|| kinds[g.int(k as i32) as usize].copy());
        for &s in &section {
            let cur = pick(&g);
            *mc_core::menu::slot_of_mut(&mut inv, &mut menu, s).unwrap() = cur;
        }
        let stacks = section_stacks(&inv, &menu, &section);
        let mut cells: Vec<usize> = (0..section.len()).collect();
        for i in (1..cells.len()).rev() {
            cells.swap(i, g.int(i as i32 + 1) as usize);
        }
        let mut t = vec![None; section.len()];
        for (s, c) in stacks.into_iter().zip(cells) {
            t[c] = Some(s);
        }
        let what = format!("case {case} {w:?}");
        let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap_or_else(|e| panic!("{what}: {e}"));
        check(&inv, &menu, &section, &t, &p, &what);
        let moving = section.iter().enumerate().filter(|&(i, &s)| slot_of(&inv, &menu, s).map(Kind::of) != t[i].as_ref().map(Kind::of)).count();
        assert_eq!((p.stats.pre, p.stats.merge, p.stats.fixup), (0, 0, 0), "{what}");
        assert_eq!(p.stats.moving, moving, "{what}: |R|");
        let expect: usize = p.stats.comps.iter().map(|c| c.cost()).sum();
        assert_eq!(p.stats.permute, expect, "{what}: Sum over the components");
        assert_eq!(p.stats.comps.iter().map(|c| c.nodes - c.pivots).sum::<usize>(), moving, "{what}: the components cover R");
        if !matches!(w, Win::Player) {
            assert!(p.stats.comps.iter().all(|c| !c.hot));
            assert_eq!(p.clicks(), moving + p.stats.cursor_cycles(), "{what}: |R| + cycles");
        }
    }
}

/// A brute-force search over left clicks and hotbar swaps (slots of one section, 3 kinds): the planner's length is the
/// minimum on permutation-only instances.
#[test]
fn planner_is_optimal_on_small_permutations() {
    let slots = 6;
    let kinds = [full(1, 0), full(1, 1), full(267, 0)];
    // (window, the six slots): a hotbar swap is allowed between the slots of the player's part, never on a chest slot
    let patterns: Vec<(Win, Vec<usize>)> = vec![
        (Win::Player, vec![33, 34, 35, 36, 37, 38]),
        (Win::Player, vec![36, 37, 38, 39, 40, 41]),
        (Win::Player, vec![9, 10, 11, 12, 13, 14]),
        (Win::Player, vec![36, 9, 10, 11, 12, 13]),
        (Win::Player, vec![9, 37, 10, 38, 11, 12]),
        (Win::Chest27, vec![0, 1, 2, 3, 4, 5]),
        (Win::Chest27, vec![0, 1, 2, 54, 55, 56]),
        (Win::Chest27, vec![0, 54, 1, 55, 2, 56]),
        (Win::Chest27, vec![54, 55, 56, 57, 3, 4]),
    ];
    for (w, section) in patterns {
        let m = new_menu(w).main_start();
        let ok: Vec<bool> = section.iter().map(|&s| s >= m).collect();
        let hotbar: Vec<usize> = (0..slots).filter(|&i| section[i] >= m + 27 && section[i] < m + 36).collect();
        let mut total = 0;
        let mut worse = Vec::new();
        // current states with the kinds appearing in order (the kinds are interchangeable)
        let mut states: Vec<Vec<u8>> = vec![vec![]];
        for _ in 0..slots {
            states = states
                .into_iter()
                .flat_map(|s| {
                    let top = s.iter().copied().max().unwrap_or(0);
                    (0..=(top + 1).min(3)).map(move |c| {
                        let mut n = s.clone();
                        n.push(c);
                        n
                    })
                })
                .collect();
        }
        for cur in states {
            let dist = bfs(&cur, &ok, &hotbar);
            let mut targets: Vec<Vec<u8>> = Vec::new();
            permutations(&mut cur.clone(), 0, &mut targets);
            targets.sort();
            targets.dedup();
            let mut inv = PlayerInventory::default();
            let mut menu = new_menu(w);
            for (i, &s) in section.iter().enumerate() {
                *mc_core::menu::slot_of_mut(&mut inv, &mut menu, s).unwrap() = (cur[i] > 0).then(|| kinds[cur[i] as usize - 1].copy());
            }
            for t in targets {
                let tgt: Vec<Option<ItemStack>> = t.iter().map(|&c| (c > 0).then(|| kinds[c as usize - 1].copy())).collect();
                let p = plan(&inv, &menu, &section, &tgt, &PlanOpts::default()).unwrap();
                check(&inv, &menu, &section, &tgt, &p, "bfs case");
                let best = dist[&t];
                total += 1;
                assert!(p.clicks() >= best, "{w:?} {cur:?} -> {t:?}: the planner ({}) beats the search ({best}): the model differs", p.clicks());
                if p.clicks() != best {
                    worse.push((cur.clone(), t.clone(), p.clicks(), best));
                }
            }
        }
        assert!(worse.is_empty(), "{w:?}: {} of {total} instances are not minimal, e.g. {:?}", worse.len(), &worse[..worse.len().min(5)]);
        println!("{w:?} {section:?}: {total} permutation instances of {slots} slots, all minimal");
    }
}

fn permutations(a: &mut Vec<u8>, k: usize, out: &mut Vec<Vec<u8>>) {
    if k == a.len() {
        out.push(a.clone());
        return;
    }
    let mut seen = [false; 4];
    for i in k..a.len() {
        if seen[a[i] as usize] {
            continue;
        }
        seen[a[i] as usize] = true;
        a.swap(k, i);
        permutations(a, k + 1, out);
        a.swap(k, i);
    }
}

/// Shortest click counts from `cur` (cursor empty) to every layout with the cursor empty again. L(s): the cursor takes
/// a stack, swaps with another kind, places on an empty slot (equal kinds are full: nothing happens). X(s, h): a pure
/// swap of two slots of the section, h a hotbar slot of it.
fn bfs(cur: &[u8], ok: &[bool], hotbar: &[usize]) -> HashMap<Vec<u8>, usize> {
    let n = cur.len();
    let start = (cur.to_vec(), 0u8);
    let mut seen: HashMap<(Vec<u8>, u8), usize> = HashMap::new();
    seen.insert(start.clone(), 0);
    let mut q = VecDeque::from([start]);
    let mut out: HashMap<Vec<u8>, usize> = HashMap::new();
    while let Some((s, c)) = q.pop_front() {
        let d = seen[&(s.clone(), c)];
        if c == 0 {
            out.entry(s.clone()).or_insert(d);
        }
        let mut next: Vec<(Vec<u8>, u8)> = Vec::new();
        for i in 0..n {
            let mut t = s.clone();
            let mut cc = c;
            if cc == 0 {
                if t[i] != 0 {
                    cc = t[i];
                    t[i] = 0;
                    next.push((t, cc));
                }
            } else if t[i] != cc {
                std::mem::swap(&mut t[i], &mut cc);
                next.push((t, cc));
            }
            for &h in hotbar {
                if ok[i] && h != i && s[i] != s[h] {
                    let mut t = s.clone();
                    t.swap(i, h);
                    next.push((t, c));
                }
            }
        }
        for st in next {
            if !seen.contains_key(&st) {
                seen.insert(st.clone(), d + 1);
                q.push_back(st);
            }
        }
    }
    out
}

// ---- the design's pieces ----

fn put(inv: &mut PlayerInventory, menu: &mut PlayerMenu, slot: usize, s: Option<ItemStack>) {
    *mc_core::menu::slot_of_mut(inv, menu, slot).unwrap() = s;
}

fn sized(id: i32, meta: i32, n: i32) -> ItemStack {
    ItemStack::new(id, n, meta)
}

fn target_of(inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize], w: usize, h: usize, order: Order) -> Vec<Option<ItemStack>> {
    let merged: Vec<Option<ItemStack>> = merged_multiset(&section_stacks(inv, menu, section)).into_iter().map(Some).collect();
    layout(&merged, &Grid::new(w, h), order)
}

#[test]
fn merge_sequence_is_correct_and_within_the_bound() {
    let g = Gen { rnd: JavaRandom::new(5) };
    for case in 0..5000 {
        let max = [64, 16, 8][g.int(3) as usize];
        let n = 2 + g.int(8) as usize;
        let nf: Vec<(usize, i32)> = (0..n).map(|i| (i * 2 + 1, 1 + g.int(max - 1))).collect();
        let seq = merge_sequence(&nf, max);
        // replay on counts: picking up with an empty cursor, merging or putting back otherwise
        let mut cnt: HashMap<usize, i32> = nf.iter().copied().collect();
        let mut cursor = 0;
        let mut from = 0;
        for &i in &seq {
            if cursor == 0 {
                cursor = cnt[&i];
                cnt.insert(i, 0);
                from = i;
            } else {
                let room = max - cnt[&i];
                let m = cursor.min(room);
                *cnt.get_mut(&i).unwrap() += m;
                cursor -= m;
                let _ = from;
            }
        }
        assert_eq!(cursor, 0, "case {case}");
        let total: i32 = nf.iter().map(|x| x.1).sum();
        assert_eq!(cnt.values().sum::<i32>(), total);
        assert!(cnt.values().filter(|&&c| c > 0 && c < max).count() <= 1, "case {case}: at most one partial stack: {cnt:?}");
        assert!(seq.len() <= 3 * n, "case {case}: {} > 3 * {n}", seq.len());
        // the remaining stacks: ceil(total / max)
        assert_eq!(cnt.values().filter(|&&c| c > 0).count() as i32, (total + max - 1) / max, "case {case}");
    }
}

#[test]
fn collect_variant_is_used_only_when_nothing_outside_is_taken() {
    // four stacks of one kind, total <= 64, in a chest of 27: L, G, L = 3 clicks instead of 6
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    for (i, n) in [3, 5, 7, 9].into_iter().enumerate() {
        put(&mut inv, &mut menu, i * 4, Some(sized(1, 0, n)));
    }
    let section: Vec<usize> = (0..27).collect();
    let t = target_of(&inv, &menu, &section, 9, 3, Order::Rows);
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "collect");
    assert_eq!(p.stats.collects, 1);
    assert_eq!(p.stats.merge, 3);
    assert_eq!(p.steps.iter().filter(|s| s.action == MODE_COLLECT).count(), 1);
    // the same kind in the player part: the collect would take it, so the planner merges with left clicks
    let mut inv2 = inv.clone();
    inv2.items[10] = Some(sized(1, 0, 11));
    let p2 = plan(&inv2, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv2, &menu, &section, &t, &p2, "collect blocked");
    assert_eq!(p2.stats.collects, 0);
    assert!(p2.steps.iter().all(|s| s.action != MODE_COLLECT));
    assert!(p2.stats.merge > 3);
    // switched off
    let p3 = plan(&inv, &menu, &section, &t, &PlanOpts { use_collect: false, ..PlanOpts::default() }).unwrap();
    check(&inv, &menu, &section, &t, &p3, "collect off");
    assert_eq!(p3.stats.collects, 0);
    assert!(p3.stats.merge > 3);
    // window 0: the 2x2 crafting grid is scanned too
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Player);
    for (i, n) in [3, 5, 7, 9].into_iter().enumerate() {
        put(&mut inv, &mut menu, 9 + i * 3, Some(sized(1, 0, n)));
    }
    let section: Vec<usize> = (9..45).collect();
    let t = target_of(&inv, &menu, &section, 9, 4, Order::Rows);
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "collect w0");
    assert_eq!(p.stats.collects, 1);
    menu.grid[1] = Some(sized(1, 0, 2));
    let t = target_of(&inv, &menu, &section, 9, 4, Order::Rows);
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "collect w0 grid");
    assert_eq!(p.stats.collects, 0);
}

#[test]
fn hotbar_swaps_make_a_cycle_k_minus_1() {
    // window 0: a 3-cycle through a hotbar slot costs 2 clicks, all of them X; a cycle in the main part costs 4
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Player);
    let (a, b, c) = (sized(267, 0, 1), sized(268, 0, 1), sized(272, 0, 1));
    for (s, x) in [(10, &a), (11, &b), (36, &c)] {
        put(&mut inv, &mut menu, s, Some(x.copy()));
    }
    let section: Vec<usize> = (9..45).collect();
    let mut t = vec![None; 36];
    t[11 - 9] = Some(a.copy());
    t[36 - 9] = Some(b.copy());
    t[10 - 9] = Some(c.copy());
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "hot cycle");
    assert_eq!(p.clicks(), 2);
    assert!(p.steps.iter().all(|s| s.action == MODE_SWAP && s.click_data == 0));
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Player);
    for (s, x) in [(10, &a), (11, &b), (12, &c)] {
        put(&mut inv, &mut menu, s, Some(x.copy()));
    }
    let mut t = vec![None; 36];
    t[11 - 9] = Some(a.copy());
    t[12 - 9] = Some(b.copy());
    t[10 - 9] = Some(c.copy());
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "cursor cycle");
    assert_eq!(p.clicks(), 4);
    assert!(p.steps.iter().all(|s| s.action == 0));
    // a chest never gets X
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    for (s, x) in [(0, &a), (1, &b), (2, &c)] {
        put(&mut inv, &mut menu, s, Some(x.copy()));
    }
    let section: Vec<usize> = (0..27).collect();
    let mut t = vec![None; 27];
    t[1] = Some(a.copy());
    t[2] = Some(b.copy());
    t[0] = Some(c.copy());
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "chest cycle");
    assert_eq!(p.clicks(), 4);
}

#[test]
fn cursor_components_are_joined() {
    // two cycles that both want kind A join into one: (2+1) + (2+1) = 6 becomes 5
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    let (a, b, c) = (sized(267, 0, 1), sized(268, 0, 1), sized(272, 0, 1));
    // slots 0,1: a b -> b a (cycle); 2,3: a c -> c a (cycle)
    for (s, x) in [(0, &a), (1, &b), (2, &a), (3, &c)] {
        put(&mut inv, &mut menu, s, Some(x.copy()));
    }
    let section: Vec<usize> = (0..27).collect();
    let mut t = vec![None; 27];
    for (s, x) in [(0, &b), (1, &a), (2, &c), (3, &a)] {
        t[s] = Some(x.copy());
    }
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "joined");
    assert_eq!(p.stats.moving, 4);
    assert_eq!(p.stats.comps.len(), 1);
    assert_eq!(p.clicks(), 5);
}

#[test]
fn partial_stack_last_costs_three_and_matching_avoids_it() {
    // kind A: 64 + 20 in slots 0, 1; the target wants the partial first: slots 1, 0 = 20, 64 -> a swap would do (kinds equal):
    // phase C: L(z) L(p) L(z)
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    put(&mut inv, &mut menu, 0, Some(sized(1, 0, 20)));
    put(&mut inv, &mut menu, 1, Some(sized(1, 0, 64)));
    let section: Vec<usize> = (0..27).collect();
    let mut t = vec![None; 27];
    t[0] = Some(sized(1, 0, 64));
    t[1] = Some(sized(1, 0, 20));
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "phase C");
    assert_eq!((p.stats.permute, p.stats.fixup, p.stats.fixed_kinds), (0, 3, 1));
    // the partial stack moves to the partial target: no phase C
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    put(&mut inv, &mut menu, 0, Some(sized(1, 0, 64)));
    put(&mut inv, &mut menu, 1, Some(sized(1, 0, 20)));
    put(&mut inv, &mut menu, 2, Some(sized(267, 0, 1)));
    let mut t = vec![None; 27];
    t[5] = Some(sized(1, 0, 64));
    t[6] = Some(sized(1, 0, 20));
    t[7] = Some(sized(267, 0, 1));
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "matched partial");
    assert_eq!(p.stats.fixup, 0);
    assert_eq!(p.clicks(), 3 + 3);
}

#[test]
fn damaged_enchanted_and_single_items_are_never_merged() {
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    let mut ench = sized(276, 0, 1);
    add_enchantment(&mut ench, 16, 3);
    let mut ench2 = sized(276, 0, 1);
    add_enchantment(&mut ench2, 16, 2);
    let items = [sized(276, 0, 1), sized(276, 5, 1), ench.copy(), ench2.copy(), sized(276, 0, 1), sized(1, 0, 1), sized(1, 0, 1), sized(1, 1, 1), sized(373, 8193, 1)];
    for (i, s) in items.iter().enumerate() {
        put(&mut inv, &mut menu, i * 3, Some(s.copy()));
    }
    let section: Vec<usize> = (0..27).collect();
    for order in ORDERS {
        let t = target_of(&inv, &menu, &section, 9, 3, order);
        let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
        check(&inv, &menu, &section, &t, &p, "never merged");
        // the two plain swords and the stacks of stone are kinds of their own; the stones merge into one
        let stones: i32 = t.iter().flatten().filter(|s| s.id == 1 && s.metadata == 0).map(|s| s.size).sum();
        assert_eq!(stones, 2);
        assert_eq!(t.iter().flatten().filter(|s| s.id == 276).count(), 5);
    }
}

#[test]
fn full_containers_and_empty_ones() {
    for w in [Win::Chest27, Win::Chest54, Win::Hopper, Win::Dispenser, Win::Horse] {
        let (section, grid) = container(w);
        let g = Gen { rnd: JavaRandom::new(3) };
        let (mut inv, mut menu) = (PlayerInventory::default(), new_menu(w));
        // full of different kinds in reverse sort order
        let kinds: Vec<ItemStack> = (0..section.len()).map(|i| sized(1 + (i as i32 % 4), (i as i32) / 4, 1 + g.int(63))).collect();
        for (i, &s) in section.iter().enumerate() {
            put(&mut inv, &mut menu, s, Some(kinds[section.len() - 1 - i].copy()));
        }
        for order in ORDERS {
            let t = target_of(&inv, &menu, &section, grid.w, grid.h, order);
            let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap_or_else(|e| panic!("{w:?} {order:?}: {e}"));
            check(&inv, &menu, &section, &t, &p, &format!("full {w:?} {order:?}"));
        }
        // empty and sorted already: no clicks
        let (inv, menu) = (PlayerInventory::default(), new_menu(w));
        let t = vec![None; section.len()];
        let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
        assert_eq!(p.clicks(), 0);
    }
}

#[test]
fn cursor_stack_is_put_down_first() {
    let section: Vec<usize> = (0..27).collect();
    // into a partial stack of its kind
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    put(&mut inv, &mut menu, 4, Some(sized(1, 0, 30)));
    put(&mut inv, &mut menu, 9, Some(sized(2, 0, 3)));
    inv.cursor = Some(sized(1, 0, 20));
    let t = target_of(&inv, &menu, &section, 9, 3, Order::Rows);
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "cursor merge");
    assert_eq!(p.stats.pre, 1);
    // a cursor stack that does not fit completely continues into the next place
    inv.cursor = Some(sized(1, 0, 50));
    let t = target_of(&inv, &menu, &section, 9, 3, Order::Rows);
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "cursor overflow");
    assert_eq!(p.stats.pre, 2);
    // a different kind: the first empty slot
    inv.cursor = Some(sized(3, 0, 5));
    let t = target_of(&inv, &menu, &section, 9, 3, Order::Rows);
    let p = plan(&inv, &menu, &section, &t, &PlanOpts::default()).unwrap();
    check(&inv, &menu, &section, &t, &p, "cursor place");
    assert_eq!(p.steps[0].slot, 0);
    // a full section and no room: nothing to do
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    for i in 0..27 {
        put(&mut inv, &mut menu, i, Some(sized(1 + i as i32 % 9, 0, 64)));
    }
    inv.cursor = Some(sized(263, 0, 1));
    let r = plan(&inv, &menu, &section, &vec![None; 27], &PlanOpts::default());
    assert_eq!(r.unwrap_err(), PlanError::CursorStuck);
}

#[test]
fn bad_input_is_refused() {
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    put(&mut inv, &mut menu, 0, Some(sized(1, 0, 64)));
    put(&mut inv, &mut menu, 1, Some(sized(1, 0, 3)));
    let section: Vec<usize> = (0..27).collect();
    let o = PlanOpts::default();
    // not the merged contents
    let mut t = vec![None; 27];
    t[0] = Some(sized(1, 0, 64));
    t[1] = Some(sized(1, 0, 3));
    t[2] = Some(sized(2, 0, 1));
    assert_eq!(plan(&inv, &menu, &section, &t, &o).unwrap_err(), PlanError::TargetMismatch);
    // the unmerged stacks are not a target either
    t[2] = None;
    t[1] = Some(sized(1, 0, 2));
    assert_eq!(plan(&inv, &menu, &section, &t, &o).unwrap_err(), PlanError::TargetMismatch);
    // sizes
    assert!(matches!(plan(&inv, &menu, &section, &t[..5], &o), Err(PlanError::BadInput(_))));
    assert!(matches!(plan(&inv, &menu, &[0, 0], &[None, None], &o), Err(PlanError::BadInput(_))));
    assert!(matches!(plan(&inv, &menu, &[99], &[None], &o), Err(PlanError::BadInput(_))));
    // a stack beyond its limit cannot be handled with left clicks
    put(&mut inv, &mut menu, 2, Some(sized(332, 0, 64)));
    assert_eq!(plan(&inv, &menu, &section, &vec![None; 27], &o).unwrap_err(), PlanError::Oversized);
    // too long
    let mut inv = PlayerInventory::default();
    let mut menu = new_menu(Win::Chest27);
    put(&mut inv, &mut menu, 0, Some(sized(267, 0, 1)));
    put(&mut inv, &mut menu, 1, Some(sized(268, 0, 1)));
    let mut t = vec![None; 27];
    t[1] = Some(sized(267, 0, 1));
    t[0] = Some(sized(268, 0, 1));
    assert_eq!(plan(&inv, &menu, &section, &t, &PlanOpts { max_clicks: 2, ..o }).unwrap_err(), PlanError::TooLong(3));
}
