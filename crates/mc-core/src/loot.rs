//! Loot tables (ST-6, `docs/extensions/studio/PLAN.md` section 2.5): the roll of a modern-style table (`mc_content::loot`) with the game's
//! `JavaRandom`, the registry a world gets from its content packs, and the vanilla tables ([`vanilla`]) that encode 1.6.4's own loot exactly.
//!
//! **Exactness.** The evaluator draws in an order that makes the vanilla tables roll like 1.6.4's `WeightedRandomChestContent` generation and
//! the mobs' `dropFewItems`: first the `once` functions (the enchanted book's enchantment), then the number of rolls of the first pool, then per
//! roll the pool functions (a witch's count), the weighted pick (`nextInt(total)`, also for a single entry with `draw_single`), the entry's
//! functions (the count `min + nextInt(max - min + 1)`), and, for a chest, the slot `nextInt(size)` the stack goes to. A chest site calls
//! [`LootHandle::prepare`] where 1.6.4 evaluates the arguments of `placeChestWithLoot` (the draws happen even when the chest is not placed) and
//! [`LootHandle::fill`] where it fills the chest. With no table replaced, no code of this module runs (the sites keep their 1.6.4 path), except
//! under the test switch [`force_vanilla`], which sends them through the vanilla tables so the oracle tests prove the encoding.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use mc_content::loot::{self as cl, Cmp, Cond, Entry, EntryKind, Func, FuncKind, LootTable, Num, Pool, Stage};
use mc_jvm::JavaRandom;

use crate::item::{self, ItemStack};

pub mod vanilla;

/// What a roll may ask about: the Looting level of the killer, a player kill, a burning mob, and the mob's numbers ([`cl::STATES`]).
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub looting: i32,
    pub by_player: bool,
    pub on_fire: bool,
    pub states: Vec<(&'static str, i32)>,
    /// Luck (a fishing rod's Luck of the Sea level): an entry's weight is `max(floor(weight + quality * luck), 0)`; 0 leaves every weight as written.
    pub luck: f32,
    /// A fishing hook floats in open water (`Cond::OpenWater`).
    pub open_water: bool,
    /// The equipment the mob wears, for the `equipment` entry: (slot, stack, the chance to drop it) in slot order.
    pub equipment: Vec<EquipSlot>,
    /// A skeleton killed the mob (`Cond::KilledBySkeleton`).
    pub killed_by_skeleton: bool,
}

/// One piece of a mob's equipment as the `equipment` entry sees it.
#[derive(Clone, Debug)]
pub struct EquipSlot {
    pub slot: usize,
    pub stack: ItemStack,
    pub chance: f32,
}

/// What a mob's roll gave besides the stacks: the equipment that was worn down by its drop, (slot, new damage).
pub type Worn = Vec<(usize, i32)>;

impl Context {
    pub fn state(&self, key: &str) -> Option<i32> {
        self.states.iter().find(|s| s.0 == key).map(|s| s.1)
    }
}

static FORCED: AtomicBool = AtomicBool::new(false);

/// The test switch: `MC_LOOT_FORCE_TABLES=1` (or [`force_vanilla_tables`]) sends every vanilla loot site through its vanilla table, so the oracle
/// tests prove the tables roll like 1.6.4 (the draws must not change). Off in the game.
pub fn force_vanilla() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    FORCED.load(Ordering::Relaxed) || *ENV.get_or_init(|| std::env::var("MC_LOOT_FORCE_TABLES").is_ok_and(|v| v == "1"))
}

/// Turns the test switch on or off for this process.
pub fn force_vanilla_tables(on: bool) {
    FORCED.store(on, Ordering::Relaxed);
}

/// The tables of a world's content packs, and which vanilla tables they replace.
#[derive(Debug, Default)]
pub struct LootRegistry {
    tables: BTreeMap<String, Arc<LootTable>>,
    overrides: BTreeMap<String, String>,
}

impl LootRegistry {
    /// Builds the registry of the packs' loot; the problems (an item this game has no item for, a table that does not exist) are reported and that
    /// part is left out when it rolls.
    pub fn build(w: &cl::WorldLoot) -> (LootRegistry, Vec<String>) {
        // (the pack read already left the cycles out; a WorldLoot built another way is checked here too, so no table can nest into itself)
        let mut w = w.clone();
        w.reject_cycles();
        let w = &w;
        let mut problems: Vec<String> = w.problems.clone();
        let mut r = LootRegistry::default();
        for (id, t) in &w.tables {
            for p in &t.pools {
                for e in &p.entries {
                    match &e.kind {
                        EntryKind::Item { name, id: item_id, .. } if item::registered(*item_id).is_none() => problems.push(format!("loot {id}: \"{name}\" is a block with no item; it is never dropped")),
                        EntryKind::Table(n) if !w.tables.contains_key(n) && cl::vanilla_kind(&cl::full_id(n)).is_none() && !w.tables.keys().any(|k| k.ends_with(&format!(":{n}"))) => {
                            problems.push(format!("loot {id}: it points at the table {n}, which no pack defines"));
                        }
                        _ => {}
                    }
                    for f in &e.functions {
                        if let FuncKind::EnchantRandomly { enchantments } = &f.kind {
                            for n in enchantments {
                                if enchantment_id(n).is_none() {
                                    problems.push(format!("loot {id}: \"{n}\" is not an enchantment of 1.6.4"));
                                }
                            }
                        }
                    }
                }
            }
            r.tables.insert(id.clone(), Arc::new(t.clone()));
        }
        for (vanilla_id, table_id) in &w.replaces {
            if r.tables.contains_key(table_id) {
                r.overrides.insert(vanilla_id.clone(), table_id.clone());
            }
        }
        (r, problems)
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tables.len()
    }

    /// The pack table that replaces the vanilla table `vanilla_id`, if any.
    pub fn override_for(&self, vanilla_id: &str) -> Option<Arc<LootTable>> {
        self.overrides.get(vanilla_id).and_then(|t| self.tables.get(t)).cloned()
    }

    /// A table by name: a pack table's id (`pack:name`, or just `name` when exactly one pack table has it), or a vanilla id (the pack's replacement,
    /// else the vanilla default).
    pub fn lookup(&self, name: &str) -> Option<Arc<LootTable>> {
        if let Some(t) = self.tables.get(name) {
            return Some(t.clone());
        }
        let full = cl::full_id(name);
        if cl::vanilla_kind(&full).is_some() {
            return self.override_for(&full).or_else(|| vanilla::default(&full));
        }
        if !name.contains(':') {
            let suffix = format!(":{name}");
            let mut found = self.tables.iter().filter(|(k, _)| k.ends_with(&suffix));
            if let (Some((_, t)), None) = (found.next(), found.next()) {
                return Some(t.clone());
            }
        }
        None
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.tables.keys().map(String::as_str)
    }
}

/// A table ready to roll, with the registry its nested tables are looked up in.
#[derive(Clone)]
pub struct LootHandle {
    table: Arc<LootTable>,
    reg: Option<Arc<LootRegistry>>,
}

/// What a roll draws before it picks anything (see the module text): kept so a chest that is not placed still consumes its draws.
pub struct Prepared {
    templates: Vec<Vec<Option<ItemStack>>>,
    head: Option<Option<i32>>,
}

impl LootHandle {
    pub fn new(table: Arc<LootTable>, reg: Option<Arc<LootRegistry>>) -> LootHandle {
        LootHandle { table, reg }
    }

    pub fn table(&self) -> &LootTable {
        &self.table
    }

    fn with_engine<R>(&self, random: &JavaRandom, ctx: &Context, f: impl FnOnce(&Engine) -> R) -> R {
        self.with_engine_ex(random, ctx, false, &RefCell::new(Vec::new()), f)
    }

    fn with_engine_ex<R>(&self, random: &JavaRandom, ctx: &Context, singly: bool, worn: &RefCell<Worn>, f: impl FnOnce(&Engine) -> R) -> R {
        let reg = self.reg.clone();
        let resolve = move |n: &str| match &reg {
            Some(r) => r.lookup(n),
            None => {
                let full = cl::full_id(n);
                vanilla::default(&full)
            }
        };
        let budget = Cell::new(MAX_WORK);
        f(&Engine { random, ctx, resolve: &resolve, depth: 0, singly, worn, budget: &budget })
    }

    /// The draws that come first: the `once` functions of the entries, then the rolls of the first pool.
    pub fn prepare(&self, random: &JavaRandom, ctx: &Context) -> Prepared {
        self.with_engine(random, ctx, |e| e.prepare(&self.table, None))
    }

    /// The rest of the roll; every stack goes to `emit`.
    pub fn run(&self, prep: Prepared, random: &JavaRandom, ctx: &Context, emit: &mut dyn FnMut(ItemStack)) {
        self.with_engine(random, ctx, |e| e.run(&self.table, None, prep, emit));
    }

    pub fn roll(&self, random: &JavaRandom, ctx: &Context, emit: &mut dyn FnMut(ItemStack)) {
        let prep = self.prepare(random, ctx);
        self.run(prep, random, ctx, emit);
    }

    /// A chest's way: each stack goes to the random slot `nextInt(slots)` and replaces what is there; a stack above its item's stack limit is
    /// put down one item at a time, each in a slot of its own (1.6.4's `addLoot`).
    pub fn fill(&self, prep: Prepared, random: &JavaRandom, ctx: &Context, slots: i32, set: &mut dyn FnMut(i32, ItemStack)) {
        self.run(prep, random, ctx, &mut |stack| {
            if stack.max_size() >= stack.size {
                let slot = random.next_int_bounded(slots);
                set(slot, stack);
            } else {
                for _ in 0..stack.size {
                    let mut one = stack.copy();
                    one.size = 1;
                    let slot = random.next_int_bounded(slots);
                    set(slot, one);
                }
            }
        });
    }

    /// A mob's drops: the stacks in order, split into single items when the table says `drop_singly`.
    pub fn drops(&self, random: &JavaRandom, ctx: &Context) -> Vec<ItemStack> {
        self.mob_roll(None, random, ctx).0
    }

    /// The pools of one death stage (`None`: all of them), rolled like a whole table: the stacks in order (split into single items when the
    /// table says `drop_singly`; equipment is dropped whole) and the equipment that was worn down.
    pub fn mob_roll(&self, stage: Option<Stage>, random: &JavaRandom, ctx: &Context) -> (Vec<ItemStack>, Worn) {
        let mut out = Vec::new();
        let worn = RefCell::new(Vec::new());
        self.with_engine_ex(random, ctx, self.table.drop_singly, &worn, |e| {
            let prep = e.prepare(&self.table, stage);
            e.run(&self.table, stage, prep, &mut |s| out.push(s));
        });
        (out, worn.into_inner())
    }

    /// Whether the table has a pool in `stage`.
    pub fn has_stage(&self, stage: Stage) -> bool {
        self.table.pools.iter().any(|p| p.stage == stage)
    }

    /// The mob's experience from the table's `experience` (None: the table says nothing, the mob's own value stands). The amount is drawn from
    /// the world's Random, the equipment bonus (for each of `bonus_slots` pieces of equipment that is not a sure drop) from the mob's.
    pub fn experience(&self, world: &JavaRandom, mob: &JavaRandom, ctx: &Context, bonus_slots: i32) -> Option<i32> {
        let x = self.table.experience.as_ref()?;
        let mut v = if x.state.is_empty() {
            self.with_engine(world, ctx, |e| e.count(x.amount, 0))
        } else {
            ctx.state(&x.state).unwrap_or(0)
        };
        if v > 0 && x.equipment_bonus {
            for _ in 0..bonus_slots {
                v += 1 + mob.next_int_bounded(3);
            }
        }
        Some(v)
    }
}

/// The loot of one chest site as it is drawn: 1.6.4's own entries and amount (no table is replaced), or a table prepared where 1.6.4 evaluates the
/// arguments of `placeChestWithLoot` (so a chest that is not placed still uses its draws).
pub enum SiteLoot {
    Legacy { entries: Vec<item::LootEntry>, amount: i32 },
    Table { handle: LootHandle, prep: Prepared },
}

impl SiteLoot {
    /// Draws what 1.6.4 draws before the chest is placed: `legacy` is the site's own code (the enchanted book, the amount), run only when no
    /// table stands for `id`.
    pub fn draw(world: &crate::world::World, id: &str, random: &JavaRandom, legacy: impl FnOnce(&JavaRandom) -> (Vec<item::LootEntry>, i32)) -> SiteLoot {
        match world.loot_table(id) {
            Some(handle) => {
                let prep = handle.prepare(random, &Context::default());
                SiteLoot::Table { handle, prep }
            }
            None => {
                let (entries, amount) = legacy(random);
                SiteLoot::Legacy { entries, amount }
            }
        }
    }

    /// The stacks in the order they are put down: (slot, stack); the caller sets them one by one.
    pub fn fill(self, random: &JavaRandom, slots: i32) -> Vec<(i32, ItemStack)> {
        let mut out = Vec::new();
        match self {
            SiteLoot::Legacy { entries, amount } => item::add_loot(random, &entries, slots, amount, |slot, s| out.push((slot, s))),
            SiteLoot::Table { handle, prep } => handle.fill(prep, random, &Context::default(), slots, &mut |slot, s| out.push((slot, s))),
        }
        out
    }
}

struct Engine<'a> {
    random: &'a JavaRandom,
    ctx: &'a Context,
    resolve: &'a dyn Fn(&str) -> Option<Arc<LootTable>>,
    depth: usize,
    /// Every item of a stack drops on its own (a mob table's `drop_singly`).
    singly: bool,
    worn: &'a RefCell<Worn>,
    /// What is left of this roll's work (picks, plus the single items of a `drop_singly` table, shared by the nested tables): a pack from a server must not be able to hang
    /// the server with a table that rolls 1000 times and points at itself.
    budget: &'a Cell<u32>,
}

const MAX_DEPTH: usize = 8;
/// Picks (plus single items of a `drop_singly` table) one top-level roll may make (a chest holds 27 stacks; no vanilla table comes near this).
pub const MAX_WORK: u32 = 4096;

/// The id of an enchantment named by its config name (`sharpness`) or number.
pub fn enchantment_id(name: &str) -> Option<i32> {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Some(id) = crate::bp_ext::fishing::id_by_name(n) {
        return Some(id);
    }
    if let Ok(id) = n.parse::<i32>() {
        return item::enchantments_all().iter().any(|e| e.id == id).then_some(id);
    }
    crate::ench_ext::config::ENCHANTMENTS.iter().find(|e| e.1 == n).map(|e| e.0)
}

impl Engine<'_> {
    fn count(&self, n: Num, extra_max: i32) -> i32 {
        match n {
            Num::Const(v) => v.floor() as i32,
            Num::Uniform(a, b) => {
                let (lo, hi) = (a.floor() as i32, b.floor() as i32);
                let bound = hi.wrapping_sub(lo).wrapping_add(1).wrapping_add(extra_max);
                if bound <= 0 {
                    lo
                } else {
                    lo.wrapping_add(self.random.next_int_bounded(bound))
                }
            }
        }
    }

    fn conds_ok(&self, conds: &[Cond]) -> bool {
        conds.iter().all(|c| self.cond(c))
    }

    fn cond(&self, c: &Cond) -> bool {
        match c {
            Cond::RandomChance(p) => self.random.next_float() < *p as f32,
            Cond::RandomChanceLooting { chance, per_level } => self.random.next_float() < (*chance + self.ctx.looting as f64 * *per_level) as f32,
            Cond::KilledByPlayer => self.ctx.by_player,
            Cond::KilledBySkeleton => self.ctx.killed_by_skeleton,
            Cond::RareDrop { bound, threshold } => self.random.next_int_bounded((*bound).max(1)) - self.ctx.looting < *threshold,
            Cond::OnFire(b) => self.ctx.on_fire == *b,
            Cond::OpenWater(b) => self.ctx.open_water == *b,
            Cond::State { state, min, max } => self.ctx.state(state).is_some_and(|v| v >= *min && v <= *max),
            Cond::RandomInt { bound, looting_bound, test, value } => {
                let b = bound.saturating_add(looting_bound.saturating_mul(self.ctx.looting));
                let v = if b > 0 { self.random.next_int_bounded(b) } else { 0 };
                Cmp::test(*test, v, *value)
            }
            Cond::AnyOf(terms) => terms.iter().any(|t| self.cond(t)),
            Cond::AllOf(terms) => terms.iter().all(|t| self.cond(t)),
            Cond::Inverted(t) => !self.cond(t),
        }
    }

    fn apply(&self, f: &Func, st: &mut ItemStack) {
        if !self.conds_ok(&f.conditions) {
            return;
        }
        match &f.kind {
            FuncKind::SetCount { count, add, max_per_looting } => {
                let v = self.count(*count, max_per_looting.saturating_mul(self.ctx.looting));
                st.size = if *add { st.size.saturating_add(v) } else { v };
            }
            FuncKind::SetData { data, state } => {
                let v = if state.is_empty() { self.count(*data, 0) } else { self.ctx.state(state).unwrap_or(0) };
                st.metadata = v.max(0);
            }
            FuncKind::SetDamage { damage } => {
                let fraction = match damage {
                    Num::Const(v) => *v,
                    Num::Uniform(a, b) => *a + self.random.next_float() as f64 * (*b - *a),
                };
                let max = st.max_damage();
                if max > 0 {
                    st.metadata = (((1.0 - fraction) * max as f64).floor() as i32).clamp(0, max);
                }
            }
            FuncKind::EnchantRandomly { enchantments } => self.enchant_randomly(st, enchantments),
            FuncKind::EnchantWithLevels { levels } => {
                let l = self.count(*levels, 0);
                crate::enchant::add_random_enchantment(self.random, st, l);
            }
            FuncKind::LootingEnchant { count, always_draw, limit } => {
                let looting = self.ctx.looting;
                let extra = match count {
                    Some(c) => {
                        if looting > 0 {
                            self.count(*c, 0).saturating_mul(looting)
                        } else {
                            0
                        }
                    }
                    None => {
                        if looting > 0 || *always_draw {
                            self.random.next_int_bounded(looting.max(0) + 1)
                        } else {
                            0
                        }
                    }
                };
                st.size = st.size.saturating_add(extra);
                if *limit > 0 && st.size > *limit {
                    st.size = *limit;
                }
            }
            FuncKind::FurnaceSmelt => {
                if let Some(r) = crate::world::World::smelting_result_of(st.id) {
                    st.id = r.id;
                    st.metadata = r.metadata;
                }
            }
        }
    }

    /// `EnchantedBookItem.createLoot` for the whole list, or for the listed enchantments: one of them at a random level of its range.
    fn enchant_randomly(&self, st: &mut ItemStack, names: &[String]) {
        let all = item::enchantments_all();
        let ids: Vec<i32> = names.iter().filter_map(|n| enchantment_id(n)).collect();
        let cands: Vec<&crate::item_table::EnchantmentProps> = if names.is_empty() { all.iter().collect() } else { all.iter().filter(|e| ids.contains(&e.id)).collect() };
        if cands.is_empty() {
            return;
        }
        let e = cands[self.random.next_int_bounded(cands.len() as i32) as usize];
        let level = crate::math_helper::next_int(self.random, e.min_level, e.max_level);
        if st.id == item::ENCHANTED_BOOK {
            item::enchanted_book_add(st, e.id, level);
        } else if st.id == 340 {
            st.id = item::ENCHANTED_BOOK;
            item::enchanted_book_add(st, e.id, level);
        } else {
            crate::enchant::add_enchantment(st, e.id, level);
        }
    }

    fn template(e: &Entry) -> Option<ItemStack> {
        match &e.kind {
            EntryKind::Item { id, meta, .. } if item::registered(*id).is_some() => Some(ItemStack::new(*id, 1, *meta)),
            _ => None,
        }
    }

    fn pools_of(table: &LootTable, stage: Option<Stage>) -> Vec<&Pool> {
        table.pools.iter().filter(|p| stage.is_none_or(|s| p.stage == s)).collect()
    }

    fn prepare(&self, table: &LootTable, stage: Option<Stage>) -> Prepared {
        let pools = Self::pools_of(table, stage);
        let mut templates = Vec::with_capacity(pools.len());
        for pool in &pools {
            let mut row = Vec::with_capacity(pool.entries.len());
            for e in &pool.entries {
                let mut t = Self::template(e);
                if let Some(st) = t.as_mut() {
                    for f in e.functions.iter().filter(|f| f.once) {
                        self.apply(f, st);
                    }
                }
                row.push(t);
            }
            templates.push(row);
        }
        let head = pools.first().map(|p| if self.conds_ok(&p.conditions) { Some(self.count(p.rolls, 0)) } else { None });
        Prepared { templates, head }
    }

    fn run(&self, table: &LootTable, stage: Option<Stage>, prep: Prepared, emit: &mut dyn FnMut(ItemStack)) {
        let Prepared { templates, head } = prep;
        for (pi, (pool, row)) in Self::pools_of(table, stage).into_iter().zip(&templates).enumerate() {
            let rolls = match (pi, head) {
                (0, Some(h)) => h,
                _ => {
                    if self.conds_ok(&pool.conditions) {
                        Some(self.count(pool.rolls, 0))
                    } else {
                        None
                    }
                }
            };
            for _ in 0..rolls.unwrap_or(0) {
                if self.budget.get() == 0 {
                    return;
                }
                self.one_roll(pool, row, emit);
            }
        }
    }

    fn one_roll(&self, pool: &Pool, row: &[Option<ItemStack>], emit: &mut dyn FnMut(ItemStack)) {
        if self.budget.get() == 0 {
            return;
        }
        self.budget.set(self.budget.get() - 1);
        // the pool's functions draw before the pick (a witch's count)
        let mut pending: Vec<(i32, bool)> = Vec::new();
        for f in &pool.functions {
            if let FuncKind::SetCount { count, add, max_per_looting } = &f.kind {
                if self.conds_ok(&f.conditions) {
                    pending.push((self.count(*count, max_per_looting.saturating_mul(self.ctx.looting)), *add));
                }
            }
        }
        let avail: Vec<usize> = (0..pool.entries.len()).filter(|&i| self.conds_ok(&pool.entries[i].conditions)).collect();
        // (modern `getWeight(luck)`: `max(floor(weight + quality * luck), 0)`; with no luck the weight as written, so the 1.6.4 tables are untouched)
        let weight_of = |i: usize| -> i32 {
            let e = &pool.entries[i];
            if self.ctx.luck == 0.0 {
                e.weight
            } else {
                ((e.weight as f32 + e.quality as f32 * self.ctx.luck).floor() as i32).max(0)
            }
        };
        let total: i64 = avail.iter().map(|&i| weight_of(i) as i64).sum();
        if avail.is_empty() || total <= 0 {
            return;
        }
        let chosen = if avail.len() == 1 && !pool.draw_single {
            avail[0]
        } else {
            let mut r = self.random.next_int_bounded(total.min(i32::MAX as i64) as i32);
            let mut pick = avail[avail.len() - 1];
            for &i in &avail {
                r -= weight_of(i);
                if r < 0 {
                    pick = i;
                    break;
                }
            }
            pick
        };
        let entry = &pool.entries[chosen];
        match &entry.kind {
            EntryKind::Empty => {}
            EntryKind::Table(name) => {
                if self.depth < MAX_DEPTH {
                    if let Some(t) = (self.resolve)(name) {
                        let inner = Engine { random: self.random, ctx: self.ctx, resolve: self.resolve, depth: self.depth + 1, singly: self.singly, worn: self.worn, budget: self.budget };
                        let prep = inner.prepare(&t, None);
                        inner.run(&t, None, prep, emit);
                    }
                }
            }
            EntryKind::Item { .. } => {
                let Some(mut st) = row[chosen].as_ref().map(ItemStack::copy) else { return };
                for (v, add) in pending {
                    st.size = if add { st.size.saturating_add(v) } else { v };
                }
                for f in entry.functions.iter().filter(|f| !f.once) {
                    self.apply(f, &mut st);
                }
                if st.size > 0 {
                    if self.singly {
                        let n = (st.size as u32).min(self.budget.get());
                        self.budget.set(self.budget.get() - n);
                        for _ in 0..n {
                            let mut one = st.copy();
                            one.size = 1;
                            emit(one);
                        }
                    } else {
                        emit(st);
                    }
                }
            }
            EntryKind::Equipment => {
                // `MobEntity.dropEquipment`: a piece is dropped when a player hit the mob (or its chance is above 1, a sure drop) and
                // `nextFloat() - looting * 0.01 < chance`; a tool or armor piece is worn down first
                for q in &self.ctx.equipment {
                    let mut st = q.stack.copy();
                    let fixed = q.chance > 1.0f32;
                    if (self.ctx.by_player || fixed) && self.random.next_float() - self.ctx.looting as f32 * 0.01f32 < q.chance {
                        if !fixed && st.max_damage() > 0 {
                            let hi = (st.max_damage() - 25).max(1);
                            let mut d = st.max_damage() - self.random.next_int_bounded(self.random.next_int_bounded(hi) + 1);
                            if d > hi {
                                d = hi;
                            }
                            if d < 1 {
                                d = 1;
                            }
                            st.metadata = d;
                            self.worn.borrow_mut().push((q.slot, d));
                        }
                        emit(st);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll_all(t: LootTable, seed: i64, ctx: &Context) -> Vec<ItemStack> {
        let h = LootHandle::new(Arc::new(t), None);
        let r = JavaRandom::new(seed);
        let mut v = Vec::new();
        h.roll(&r, ctx, &mut |s| v.push(s));
        v
    }

    fn one_pool(rolls: Num, entries: Vec<Entry>) -> LootTable {
        LootTable { pools: vec![Pool { rolls, entries, ..Pool::default() }], ..LootTable::default() }
    }

    #[test]
    fn a_custom_table_rolls_by_its_weights() {
        let t = one_pool(Num::Const(4000.0), vec![Entry::item("iron_ingot", 3), Entry::item("gold_ingot", 1)]);
        let (mut iron, mut gold) = (0, 0);
        for s in roll_all(t, 12345, &Context::default()) {
            match s.id {
                265 => iron += 1,
                266 => gold += 1,
                other => panic!("item {other}"),
            }
        }
        assert_eq!(iron + gold, 4000);
        assert!((2800..3200).contains(&iron), "iron {iron}");
    }

    #[test]
    fn counts_conditions_and_functions_work() {
        let mut e = Entry::item("bone", 1);
        e.functions.push(Func::new(FuncKind::SetCount { count: Num::Uniform(2.0, 4.0), add: false, max_per_looting: 0 }));
        let mut gated = Entry::item("string", 1);
        gated.conditions.push(Cond::KilledByPlayer);
        let t = one_pool(Num::Const(2.0), vec![e]);
        for seed in 0..50 {
            let v = roll_all(t.clone(), seed, &Context::default());
            assert_eq!(v.len(), 2);
            assert!(v.iter().all(|s| s.id == 352 && (2..=4).contains(&s.size)));
        }
        // an entry whose condition fails is not offered at all: the pool then has nothing
        let t = one_pool(Num::Const(1.0), vec![gated]);
        assert!(roll_all(t.clone(), 1, &Context::default()).is_empty());
        assert_eq!(roll_all(t, 1, &Context { by_player: true, ..Context::default() }).len(), 1);
    }

    #[test]
    fn an_empty_entry_and_a_nested_table_roll() {
        let mut inner = Entry::item("apple", 1);
        inner.functions.push(Func::new(FuncKind::SetCount { count: Num::Const(3.0), add: false, max_per_looting: 0 }));
        let mut r = LootRegistry::default();
        r.tables.insert("p:inner".into(), Arc::new(one_pool(Num::Const(1.0), vec![inner])));
        let reg = Arc::new(r);
        let outer = one_pool(Num::Const(1.0), vec![Entry { kind: EntryKind::Table("p:inner".into()), weight: 1, quality: 0, conditions: vec![], functions: vec![] }]);
        let h = LootHandle::new(Arc::new(outer), Some(reg));
        let mut v = Vec::new();
        h.roll(&JavaRandom::new(5), &Context::default(), &mut |s| v.push(s));
        assert_eq!((v[0].id, v[0].size), (260, 3));
        // an empty entry drops nothing
        let e = one_pool(Num::Const(5.0), vec![Entry { kind: EntryKind::Empty, weight: 1, quality: 0, conditions: vec![], functions: vec![] }]);
        assert!(roll_all(e, 1, &Context::default()).is_empty());
    }

    #[test]
    fn a_table_that_points_at_itself_stops() {
        let mut r = LootRegistry::default();
        let me = Entry { kind: EntryKind::Table("p:me".into()), weight: 1, quality: 0, conditions: vec![], functions: vec![] };
        r.tables.insert("p:me".into(), Arc::new(one_pool(Num::Const(1.0), vec![me.clone(), Entry::item("stick", 1)])));
        let h = LootHandle::new(r.tables["p:me"].clone(), Some(Arc::new(r)));
        for seed in 0..20 {
            h.roll(&JavaRandom::new(seed), &Context::default(), &mut |_| {});
        }
    }

    #[test]
    fn looting_and_smelting_functions() {
        let mut e = Entry::item("raw_porkchop", 1);
        e.functions.push(Func::new(FuncKind::SetCount { count: Num::Const(2.0), add: false, max_per_looting: 0 }));
        e.functions.push(Func::new(FuncKind::LootingEnchant { count: Some(Num::Const(1.0)), always_draw: false, limit: 0 }));
        let mut smelt = Func::new(FuncKind::FurnaceSmelt);
        smelt.conditions.push(Cond::OnFire(true));
        e.functions.push(smelt);
        let t = one_pool(Num::Const(1.0), vec![e]);
        let v = roll_all(t.clone(), 1, &Context { looting: 3, on_fire: true, ..Context::default() });
        assert_eq!((v[0].id, v[0].size), (320, 5));
        let v = roll_all(t, 1, &Context::default());
        assert_eq!((v[0].id, v[0].size), (319, 2));
    }

    #[test]
    fn enchant_functions_make_an_enchanted_book() {
        let mut e = Entry::item("enchanted_book", 1);
        e.functions.push(Func::new(FuncKind::EnchantRandomly { enchantments: vec!["sharpness".into()] }));
        let v = roll_all(one_pool(Num::Const(1.0), vec![e]), 3, &Context::default());
        let tag = v[0].nbt.as_ref().expect("a tag");
        assert!(tag.contains("StoredEnchantments"));
    }

    fn table_entry(name: &str) -> Entry {
        Entry { kind: EntryKind::Table(name.into()), weight: 1, quality: 0, conditions: vec![], functions: vec![] }
    }

    #[test]
    fn a_registry_leaves_a_cycle_out_and_names_it() {
        let mut w = cl::WorldLoot::default();
        w.tables.insert("p:a".into(), one_pool(Num::Const(1000.0), vec![table_entry("p:b")]));
        w.tables.insert("p:b".into(), one_pool(Num::Const(1000.0), vec![table_entry("p:a")]));
        w.tables.insert("p:self".into(), one_pool(Num::Const(1000.0), vec![table_entry("self")]));
        w.tables.insert("p:ok".into(), one_pool(Num::Const(1.0), vec![Entry::item("stick", 1)]));
        let (reg, problems) = LootRegistry::build(&w);
        assert_eq!(reg.len(), 1, "{problems:?}");
        assert!(reg.lookup("p:ok").is_some() && reg.lookup("p:a").is_none());
        assert!(problems.iter().any(|p| p.contains("p:a") && p.contains("itself")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("p:self")), "{problems:?}");
    }

    #[test]
    fn huge_rolls_and_a_chain_of_tables_end_fast() {
        // 8 nested tables of 1000 rolls each would be 1000^8 picks without the budget; a chain with no cycle at all
        let mut r = LootRegistry::default();
        for i in 0..8 {
            let next = if i == 7 { Entry::item("stick", 1) } else { table_entry(&format!("p:t{}", i + 1)) };
            r.tables.insert(format!("p:t{i}"), Arc::new(one_pool(Num::Const(1000.0), vec![next])));
        }
        let h = LootHandle::new(r.tables["p:t0"].clone(), Some(Arc::new(r)));
        let mut n = 0u32;
        h.roll(&JavaRandom::new(1), &Context::default(), &mut |_| n += 1);
        assert!(n <= MAX_WORK, "{n}");
        // a mob table that drops 640 items singly, 1000 times, is cut off at the budget too
        let mut e = Entry::item("stick", 1);
        e.functions.push(Func::new(FuncKind::SetCount { count: Num::Const(640.0), add: false, max_per_looting: 0 }));
        let mut t = one_pool(Num::Const(1000.0), vec![e]);
        t.drop_singly = true;
        let h = LootHandle::new(Arc::new(t), None);
        let d = h.drops(&JavaRandom::new(1), &Context::default());
        assert!(d.len() as u32 <= MAX_WORK && d.len() > 1000, "{}", d.len());
    }
}
