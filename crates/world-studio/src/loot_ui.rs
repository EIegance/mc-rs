//! ST-6: the Loot page. Loot tables in the style of modern Minecraft (pools with rolls, weighted entries, conditions and functions) for the items of
//! 1.6.4 (`mc_content::loot`), kept in the pack's `loot/` section. A table can replace a vanilla table (a chest kind, a mob's drops, fishing); every
//! vanilla table is here as a default to copy ("Copy vanilla table"), and a **simulator** rolls any table many times and shows what comes out.
//!
//! The tables go into the pack when the Pack page exports, applies or publishes; a publish to a running server is live (the next chest, drop or catch
//! uses it).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use mc_content::item_names;
use mc_content::loot::{self as cl, Cmp, Cond, Entry, EntryKind, Func, FuncKind, LootTable, Num, Pool, Stage, STATES, VANILLA};
use mc_core::loot::{vanilla, Context, LootHandle, LootRegistry};
use mc_jvm::JavaRandom;

/// One table of the pack: the file name (without extension) and the table.
pub struct LootItem {
    pub name: String,
    pub table: LootTable,
}

/// What the page needs from the window.
pub struct Env<'a> {
    pub read_only: bool,
    pub world: Option<&'a Path>,
    /// The Studio is connected to a running server (a table can be published live).
    pub connected: bool,
    /// The pack's id (the other tables are `pack_id:name` to a nested `loot_table` entry).
    pub pack_id: String,
}

/// What the page asks the window to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Publish the pack to the connected server (the Pack page's Publish).
    Publish,
}

/// One item of a simulation.
#[derive(Clone, Debug, PartialEq)]
pub struct SimRow {
    pub id: i32,
    pub meta: i32,
    /// Items in all rolls.
    pub total: u64,
    /// Rolls in which it came out at least once.
    pub rolls_with: u64,
    /// The most of it in one roll.
    pub most: i64,
}

/// The result of rolling a table many times.
#[derive(Clone, Debug, PartialEq)]
pub struct SimResult {
    pub label: String,
    pub rolls: u32,
    /// Rolls that gave nothing at all.
    pub empty: u32,
    pub rows: Vec<SimRow>,
    pub chests: bool,
    /// Mob tables with an `experience`: the mean experience per kill.
    pub xp: Option<f64>,
    /// The rolls asked for: more than `rolls` when the simulation ran out of time and stopped early (S5).
    pub requested: u32,
}

/// How long one simulation may hold the window: it runs on the UI thread, and 100 000 rolls of a table with nested tables are minutes.
pub const SIM_BUDGET: std::time::Duration = std::time::Duration::from_millis(300);

/// Rolls `table` `rolls` times (each a fresh chest of 27 slots when `as_chest`, else just the stacks the table makes) with one Random from `seed`
/// and counts what came out. `others` are the pack's other tables (a nested `loot_table` entry finds them by name and by `pack_id:name`).
#[allow(clippy::too_many_arguments)]
pub fn simulate(label: &str, table: &LootTable, others: &[(String, LootTable)], pack_id: &str, ctx: &Context, rolls: u32, seed: i64, as_chest: bool) -> SimResult {
    simulate_within(label, table, others, pack_id, ctx, rolls, seed, as_chest, SIM_BUDGET)
}

/// [`simulate`] that stops after `budget` (at least one roll is made): `SimResult::rolls` says how many were rolled.
#[allow(clippy::too_many_arguments)]
pub fn simulate_within(label: &str, table: &LootTable, others: &[(String, LootTable)], pack_id: &str, ctx: &Context, rolls: u32, seed: i64, as_chest: bool, budget: std::time::Duration) -> SimResult {
    let started = std::time::Instant::now();
    let requested = rolls;
    let mut done = 0u32;
    let mut wl = cl::WorldLoot::default();
    for (name, t) in others {
        wl.tables.insert(name.clone(), t.clone());
        if !pack_id.is_empty() {
            wl.tables.insert(format!("{pack_id}:{name}"), t.clone());
        }
    }
    let (reg, _) = LootRegistry::build(&wl);
    let handle = LootHandle::new(Arc::new(table.clone()), Some(Arc::new(reg)));
    let random = JavaRandom::new(seed);
    let mut rows: BTreeMap<(i32, i32), SimRow> = BTreeMap::new();
    let mut empty = 0;
    // the world's Random (the experience amount) is its own stream
    let world_random = JavaRandom::new(seed ^ 0x5DEECE66D);
    let bonus_slots = ctx.equipment.iter().filter(|q| q.chance <= 1.0).count() as i32;
    let mut xp_total = 0i64;
    let mut has_xp = false;
    for _ in 0..rolls {
        if done > 0 && started.elapsed() >= budget {
            break;
        }
        done += 1;
        let mut this: BTreeMap<(i32, i32), i64> = BTreeMap::new();
        if as_chest {
            let mut inv: Vec<Option<mc_core::item::ItemStack>> = vec![None; 27];
            let prep = handle.prepare(&random, ctx);
            handle.fill(prep, &random, ctx, 27, &mut |slot, s| inv[slot as usize] = Some(s));
            for s in inv.into_iter().flatten() {
                *this.entry((s.id, s.metadata)).or_default() += s.size as i64;
            }
        } else {
            // a mob table: all of its death (the drops, the equipment, the rare drop, the music disc)
            for s in handle.drops(&random, ctx) {
                *this.entry((s.id, s.metadata)).or_default() += s.size as i64;
            }
            if let Some(x) = handle.experience(&world_random, &random, ctx, bonus_slots) {
                has_xp = true;
                xp_total += x as i64;
            }
        }
        if this.is_empty() {
            empty += 1;
        }
        for (k, n) in this {
            let r = rows.entry(k).or_insert(SimRow { id: k.0, meta: k.1, total: 0, rolls_with: 0, most: 0 });
            r.total += n.max(0) as u64;
            r.rolls_with += 1;
            r.most = r.most.max(n);
        }
    }
    let mut rows: Vec<SimRow> = rows.into_values().collect();
    rows.sort_by(|a, b| b.total.cmp(&a.total).then(a.id.cmp(&b.id)));
    let rolls = done;
    SimResult { label: label.to_string(), rolls, empty, rows, chests: as_chest, xp: has_xp.then(|| xp_total as f64 / rolls.max(1) as f64), requested }
}

pub struct LootPage {
    pub items: Vec<LootItem>,
    sel: Option<usize>,
    msg: Option<(bool, String)>,
    new_name: String,
    vanilla_pick: usize,
    rolls: u32,
    looting: i32,
    by_player: bool,
    on_fire: bool,
    /// Fishing: the rod's Luck of the Sea level and whether the hook floats in open water.
    luck: i32,
    open_water: bool,
    as_chest: bool,
    /// Mob tables: the mob wears a sword and a helmet (for the equipment entry), and a skeleton killed it (the creeper's disc).
    equipped: bool,
    by_skeleton: bool,
    seed: i64,
    states: [i32; 6],
    result: Option<SimResult>,
    base_fp: u64,
    /// Loaded from the pack with the Pack page's id: a publish takes the page's tables as the whole loot of the pack.
    pub from_pack: bool,
    /// Tables of the world's pack that the page could not read (a newer format, a broken file): kept as they are and written back, so the section
    /// replace of an apply / publish does not delete them.
    kept: BTreeMap<String, Vec<u8>>,
}

impl Default for LootPage {
    fn default() -> Self {
        LootPage { items: Vec::new(), sel: None, msg: None, new_name: String::new(), vanilla_pick: 0, rolls: 1000, looting: 0, by_player: true, on_fire: false, luck: 0, open_water: true, as_chest: true, equipped: false, by_skeleton: false, seed: 1, states: [1, 1, 0, 0, 0, 0], result: None, base_fp: 0, from_pack: false, kept: BTreeMap::new() }
    }
}

fn unique(taken: impl Fn(&str) -> bool, wanted: &str) -> String {
    if !taken(wanted) {
        return wanted.to_string();
    }
    (2..).map(|n| format!("{wanted}_{n}")).find(|c| !taken(c)).expect("a free name")
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

impl LootPage {
    /// The entries to add to the pack: every table. `Err`: the first thing that is wrong.
    pub fn pack_entries(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut out = self.kept.clone();
        for it in &self.items {
            out.extend(cl::pack_entries(&it.name, &it.table).map_err(|e| format!("loot {}: {e}", it.name))?);
        }
        Ok(out)
    }

    /// What the recovery draft keeps: as [`Self::pack_entries`], but a table that is wrong is left out alone, not the page.
    pub fn draft_entries(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = self.kept.clone();
        for it in &self.items {
            if let Ok(m) = cl::pack_entries(&it.name, &it.table) {
                out.extend(m);
            }
        }
        out
    }

    /// What the page would write into a pack, as one number (0: nothing).
    pub fn fingerprint(&self) -> u64 {
        crate::content_ui::fingerprint(self.pack_entries())
    }

    /// Edits since the page was last saved or loaded from a pack.
    pub fn dirty(&self) -> bool {
        self.fingerprint() != self.base_fp
    }

    pub fn mark_saved(&mut self) {
        self.base_fp = self.fingerprint();
    }

    /// Saved as it was when `fp` ([`Self::fingerprint`]) was taken: edits made since stay modified.
    pub fn mark_saved_at(&mut self, fp: u64) {
        self.base_fp = fp;
    }

    /// A page restored from the recovery draft: what it holds is not in any file, so it stays modified (a page with nothing on it stays clean).
    pub fn mark_unsaved(&mut self) {
        let fp = self.fingerprint();
        if fp != 0 {
            self.base_fp = fp.wrapping_add(1);
        }
    }

    /// Takes back what [`Self::add_imported`] added.
    pub fn remove_imported(&mut self, added: &[(String, LootTable)]) {
        self.items.retain(|i| !added.iter().any(|(n, t)| *n == i.name && *t == i.table));
        self.sel = self.sel.filter(|i| *i < self.items.len()).or(if self.items.is_empty() { None } else { Some(0) });
    }

    /// Parts import (`.mcpart`): add tables that were checked and renamed by the import plan.
    pub fn add_imported(&mut self, list: Vec<(String, LootTable)>) {
        for (name, table) in list {
            self.items.push(LootItem { name, table });
        }
        if self.sel.is_none() && !self.items.is_empty() {
            self.sel = Some(0);
        }
    }

    /// Add what the world's pack `pack_id` holds (the tables the page does not have yet).
    pub fn load_from_world(&mut self, folder: &Path, pack_id: &str) -> Result<String, String> {
        let Some(c) = mc_content::world::open(folder)? else { return Err("This world has no content packs.".into()) };
        crate::content_ui::pack_in(&c, pack_id)?;
        let clean = !self.dirty();
        let mut n = 0;
        let mut unread = 0;
        for lp in c.active().filter(|p| p.pack.manifest.id == pack_id) {
            let (list, _) = cl::read_pack(&lp.pack);
            for (name, table) in list {
                if !self.items.iter().any(|x| x.name == name) {
                    self.items.push(LootItem { name, table });
                    n += 1;
                }
            }
            unread += self.keep_unread(&lp.pack.entries);
        }
        if self.sel.is_none() && !self.items.is_empty() {
            self.sel = Some(0);
        }
        self.from_pack = true;
        if clean {
            self.mark_saved();
        }
        let mut text = format!("Loaded {n} loot table{} from the world's pack.", plural(n));
        if unread > 0 {
            text.push_str(&format!(" {unread} table{} could not be read and stay in the pack as {} {}.", plural(unread), if unread == 1 { "it" } else { "they" }, if unread == 1 { "is" } else { "are" }));
        }
        Ok(text)
    }

    /// Keeps the tables of a loaded pack that the page holds no item for (they did not read): an export writes them back unchanged. How many are new.
    fn keep_unread(&mut self, entries: &BTreeMap<String, Vec<u8>>) -> usize {
        let mut n = 0;
        for (path, data) in entries {
            let Some(name) = path.strip_prefix("loot/").and_then(|r| r.strip_suffix(".json")) else { continue };
            if !self.items.iter().any(|i| i.name == name) && self.kept.insert(path.clone(), data.clone()).is_none() {
                n += 1;
            }
        }
        n
    }

    /// A new table that replaces vanilla table `which` ([`VANILLA`]) and starts as a copy of it.
    pub fn copy_vanilla(&mut self, which: usize) -> Result<(), String> {
        let (id, label, _) = VANILLA[which];
        let mut table = vanilla::build(id).ok_or_else(|| format!("no vanilla table {id}"))?;
        table.replaces = vec![id.to_string()];
        let stem = cl::name_from(id.rsplit('/').next().unwrap_or("table"));
        let name = unique(|n| self.items.iter().any(|i| i.name == n), &stem);
        self.items.push(LootItem { name, table });
        self.sel = Some(self.items.len() - 1);
        self.msg = Some((true, format!("Copied {label}: it replaces the vanilla table, and rolls the same until you change it.")));
        Ok(())
    }

    fn context(&self) -> Context {
        let mut states = Vec::new();
        for (i, (key, _)) in STATES.iter().enumerate() {
            states.push((*key, self.states[i]));
        }
        let mut equipment = Vec::new();
        if self.equipped {
            // an iron sword in the hand and an iron helmet, with the 8.5 % chance a spawned mob has
            equipment.push(mc_core::loot::EquipSlot { slot: 0, stack: mc_core::item::ItemStack::new(267, 1, 0), chance: 0.085 });
            equipment.push(mc_core::loot::EquipSlot { slot: 4, stack: mc_core::item::ItemStack::new(306, 1, 0), chance: 0.085 });
        }
        Context { looting: self.looting, by_player: self.by_player, on_fire: self.on_fire, states, luck: self.luck as f32, open_water: self.open_water, equipment, killed_by_skeleton: self.by_skeleton }
    }

    fn others(&self, skip: Option<usize>) -> Vec<(String, LootTable)> {
        self.items.iter().enumerate().filter(|(i, _)| Some(*i) != skip).map(|(_, x)| (x.name.clone(), x.table.clone())).collect()
    }

    // ------------------------------------------------------------------------------------------------------------------------ page

    pub fn show(&mut self, ui: &mut egui::Ui, env: &Env) -> Option<Action> {
        let mut action = None;
        crate::theme::heading(ui, "Loot");
        ui.label("Loot tables as modern Minecraft writes them - pools with rolls, weighted entries, conditions and functions - for the items of 1.6.4. A table can replace a vanilla one (a chest kind, a mob's drops, fishing); the vanilla tables are the defaults and roll exactly like 1.6.4 until you change them. They go into the pack when the Pack page exports, applies or publishes; on a running server a publish is live.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!env.read_only, |ui| {
                ui.label("New table").on_hover_text("An empty table with one pool. Name it, then add entries");
                ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("name, for example smith chest").desired_width(180.0).char_limit(48));
                if ui.button("Add").on_hover_text("Make an empty table; use it from a structure or an entity variant by its name, or let it replace a vanilla table").clicked() {
                    if self.new_name.trim().is_empty() {
                        self.msg = Some((false, "Give the table a name first.".into()));
                    } else {
                        let name = unique(|n| self.items.iter().any(|i| i.name == n), &cl::name_from(&self.new_name));
                        self.items.push(LootItem { name: name.clone(), table: LootTable { pools: vec![Pool::default()], ..LootTable::default() } });
                        self.sel = Some(self.items.len() - 1);
                        self.new_name.clear();
                        self.msg = Some((true, format!("Added {name}.")));
                    }
                }
                ui.separator();
                ui.label("Vanilla table").on_hover_text("Every table 1.6.4 rolls, as it is: copy one to change it (the copy replaces the vanilla table), or simulate it");
                egui::ComboBox::from_id_salt("loot-vanilla").selected_text(VANILLA[self.vanilla_pick].1).width(220.0).show_ui(ui, |ui| {
                    for (i, v) in VANILLA.iter().enumerate() {
                        ui.selectable_value(&mut self.vanilla_pick, i, v.1);
                    }
                });
                if ui.button("Copy vanilla table").on_hover_text("A new table with the vanilla table's pools, replacing it in the world").clicked() {
                    let pick = self.vanilla_pick;
                    if let Err(e) = self.copy_vanilla(pick) {
                        self.msg = Some((false, e));
                    }
                }
            });
            if ui.button("Simulate vanilla table").on_hover_text("Roll the vanilla table chosen on the left").clicked() {
                let (id, label, kind) = VANILLA[self.vanilla_pick];
                if let Some(t) = vanilla::build(id) {
                    let chest = matches!(kind, cl::Kind::Chest | cl::Kind::Dispenser) && self.as_chest;
                    self.result = Some(simulate(label, &t, &self.others(None), &env.pack_id, &self.context(), self.rolls, self.seed, chest));
                }
            }
            if let Some(folder) = env.world {
                if ui.button("Load from this world's packs").on_hover_text("Add the tables of the world's pack with this pack's id (the Pack page), to change them").clicked() {
                    self.msg = Some(match self.load_from_world(folder, &env.pack_id) {
                        Ok(t) => (true, t),
                        Err(e) => (false, e),
                    });
                }
            }
            if env.connected && ui.button("Publish to the server").on_hover_text("Publish this page's content to the server's pack with this pack's id (the world gen is not touched): the loot applies at once, to the next chest, drop or catch").clicked() {
                action = Some(Action::Publish);
            }
        });
        if let Some((ok, text)) = &self.msg {
            let color = if *ok { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
            ui.colored_label(color, text);
        }
        ui.separator();
        self.simulator(ui);
        ui.separator();
        if self.items.is_empty() {
            ui.weak("No table yet. Add an empty one, or copy a vanilla table to change it.");
            return action;
        }
        for (i, it) in self.items.iter().enumerate() {
            let what = match it.table.replaces.len() {
                0 => String::new(),
                1 => format!("   replaces {}", label_of(&it.table.replaces[0])),
                n => format!("   replaces {n} vanilla tables"),
            };
            if ui.selectable_label(self.sel == Some(i), format!("{}{what}", it.name)).clicked() {
                self.sel = Some(i);
            }
        }
        let Some(sel) = self.sel.filter(|&i| i < self.items.len()) else {
            self.sel = None;
            return action;
        };
        ui.separator();
        let mut remove = false;
        let mut simulate_it = false;
        {
            let it = &mut self.items[sel];
            crate::theme::heading(ui, &it.name.clone());
            ui.add_enabled_ui(!env.read_only, |ui| edit_table(ui, it, &mut simulate_it, &mut remove));
            if let Err(e) = it.table.validate() {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        if simulate_it {
            let it = &self.items[sel];
            let chest = it.table.kind == "minecraft:chest" && self.as_chest;
            self.result = Some(simulate(&it.name, &it.table, &self.others(Some(sel)), &env.pack_id, &self.context(), self.rolls, self.seed, chest));
        }
        if remove {
            let gone = self.items.remove(sel);
            self.sel = if self.items.is_empty() { None } else { Some(sel.min(self.items.len() - 1)) };
            self.msg = Some((true, format!("Removed {}. What it replaced is vanilla again; chests it filled keep their items.", gone.name)));
        }
        action
    }

    fn simulator(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Simulator", |ui| {
            ui.label("Rolls a table many times and shows what comes out: how often each item appears and how many of it per roll.");
            ui.horizontal_wrapped(|ui| {
                ui.label("Rolls").on_hover_text("How many chests or kills to roll");
                ui.add(egui::DragValue::new(&mut self.rolls).range(1..=100_000));
                ui.label("Looting").on_hover_text("The killer's Looting level (mob tables)");
                ui.add(egui::DragValue::new(&mut self.looting).range(0..=3));
                ui.checkbox(&mut self.by_player, "killed by a player").on_hover_text("Some drops need a player kill");
                ui.checkbox(&mut self.on_fire, "burning").on_hover_text("A burning pig drops cooked meat");
                ui.checkbox(&mut self.equipped, "wears a sword and helmet").on_hover_text("Mob tables: gives the mob an iron sword and an iron helmet (8.5 % drop chance each) for the equipment entry, and for the experience bonus");
                ui.checkbox(&mut self.by_skeleton, "killed by a skeleton").on_hover_text("Mob tables: the creeper's music disc needs it");
                ui.label("Luck").on_hover_text("Fishing: the rod's Luck of the Sea level. An entry's weight becomes its weight plus its quality times the luck");
                ui.add(egui::DragValue::new(&mut self.luck).range(0..=10));
                ui.checkbox(&mut self.open_water, "open water").on_hover_text("Fishing: the hook floats in open water, which the treasure needs");
                ui.checkbox(&mut self.as_chest, "as chests").on_hover_text("Chest tables: the stacks go to random slots of a chest and can replace each other, as in the game. Off: every stack counts");
                ui.label("Seed").on_hover_text("The same seed gives the same rolls");
                ui.add(egui::DragValue::new(&mut self.seed));
            });
            ui.collapsing("Mob state", |ui| {
                ui.weak("For tables that ask about the mob (a slime's size, a horse's type ...).");
                for (i, (key, tip)) in STATES.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut self.states[i]).range(0..=16)).on_hover_text(*tip);
                        ui.label(*key);
                    });
                }
            });
            if let Some(r) = &self.result {
                ui.separator();
                ui.label(format!("{}: {} {}{}", r.label, r.rolls, if r.chests { "chests" } else { "rolls" }, if r.empty > 0 { format!(", {} gave nothing", r.empty) } else { String::new() }));
                if r.rolls < r.requested {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Stopped after {} of {} rolls: this table is slow to roll. Ask for fewer rolls to finish.", r.rolls, r.requested));
                }
                if let Some(xp) = r.xp {
                    ui.label(format!("Experience per kill: {xp:.2} on average (only when a player hit the mob)"));
                }
                if r.rows.is_empty() {
                    ui.weak("Nothing came out.");
                } else {
                    egui::Grid::new("loot-sim").striped(true).show(ui, |ui| {
                        ui.strong("Item");
                        ui.strong("in % of rolls").on_hover_text("The share of rolls that gave at least one");
                        ui.strong("per roll").on_hover_text("The mean number of this item per roll");
                        ui.strong("most").on_hover_text("The most in one roll");
                        ui.strong("total");
                        ui.end_row();
                        for row in &r.rows {
                            ui.label(mc_core::item_display_names::display_name(row.id, row.meta));
                            ui.label(format!("{:.1}", row.rolls_with as f64 * 100.0 / r.rolls as f64));
                            ui.label(format!("{:.2}", row.total as f64 / r.rolls as f64));
                            ui.label(row.most.to_string());
                            ui.label(row.total.to_string());
                            ui.end_row();
                        }
                    });
                }
            }
        });
    }
}

fn label_of(id: &str) -> String {
    VANILLA.iter().find(|v| v.0 == id).map_or_else(|| id.to_string(), |v| v.1.to_string())
}

// -------------------------------------------------------------------------------------------------------------------------- editing

fn num_ui(ui: &mut egui::Ui, salt: &str, n: &mut Num, lo: f64, hi: f64, decimals: usize, tip: &str) {
    let mut uniform = matches!(n, Num::Uniform(..));
    let (mut a, mut b) = (n.lo(), n.hi());
    egui::ComboBox::from_id_salt(("num", salt)).width(76.0).selected_text(if uniform { "between" } else { "exactly" }).show_ui(ui, |ui| {
        ui.selectable_value(&mut uniform, false, "exactly").on_hover_text("A fixed number: no random draw");
        ui.selectable_value(&mut uniform, true, "between").on_hover_text("A random whole number from the first to the second, both included (1.6.4 draws one random number even when they are equal)");
    })
    .response
    .on_hover_text(tip);
    ui.add(egui::DragValue::new(&mut a).range(lo..=hi).max_decimals(decimals)).on_hover_text(tip);
    if uniform {
        ui.label("and");
        ui.add(egui::DragValue::new(&mut b).range(lo..=hi).max_decimals(decimals)).on_hover_text(tip);
    }
    if b < a || !uniform {
        b = a;
    }
    *n = if uniform { Num::Uniform(a, b) } else { Num::Const(a) };
}

fn int_drag(ui: &mut egui::Ui, v: &mut i32, lo: i32, hi: i32, tip: &str) {
    ui.add(egui::DragValue::new(v).range(lo..=hi)).on_hover_text(tip);
}

fn new_cond(kind: usize) -> Cond {
    match kind {
        0 => Cond::KilledByPlayer,
        1 => Cond::OnFire(true),
        2 => Cond::RandomChance(0.5),
        3 => Cond::RandomChanceLooting { chance: 0.1, per_level: 0.02 },
        4 => Cond::State { state: STATES[0].0.into(), min: 1, max: 1 },
        5 => Cond::RandomInt { bound: 2, looting_bound: 0, test: Cmp::Eq, value: 0 },
        6 => Cond::AnyOf(Vec::new()),
        7 => Cond::AllOf(Vec::new()),
        9 => Cond::OpenWater(true),
        10 => Cond::RareDrop { bound: 200, threshold: 5 },
        11 => Cond::KilledBySkeleton,
        _ => Cond::Inverted(Box::new(Cond::KilledByPlayer)),
    }
}

const COND_NAMES: [&str; 12] = ["Killed by a player", "Mob is burning", "Random chance", "Random chance with Looting", "Mob state", "1.6.4 random draw", "Any of", "All of", "Not", "Hook in open water", "Rare drop gate (1.6.4)", "Killed by a skeleton"];

fn new_func(kind: usize) -> Func {
    Func::new(match kind {
        0 => FuncKind::SetCount { count: Num::Const(1.0), add: false, max_per_looting: 0 },
        1 => FuncKind::SetData { data: Num::Const(0.0), state: String::new() },
        2 => FuncKind::SetDamage { damage: Num::Uniform(0.2, 0.8) },
        3 => FuncKind::EnchantRandomly { enchantments: Vec::new() },
        4 => FuncKind::EnchantWithLevels { levels: Num::Uniform(5.0, 20.0) },
        5 => FuncKind::LootingEnchant { count: None, always_draw: false, limit: 0 },
        _ => FuncKind::FurnaceSmelt,
    })
}

const FUNC_NAMES: [&str; 7] = ["Set the count", "Set the data value", "Set the damage", "Enchant randomly", "Enchant like a table", "Looting bonus", "Smelt"];

/// A list of conditions with an "add" menu.
fn conds_ui(ui: &mut egui::Ui, salt: &str, conds: &mut Vec<Cond>, depth: usize) {
    let mut del = None;
    for (i, c) in conds.iter_mut().enumerate() {
        if cond_ui(ui, &format!("{salt}-{i}"), c, depth) {
            del = Some(i);
        }
    }
    if let Some(i) = del {
        conds.remove(i);
    }
    if conds.len() < cl::MAX_CONDITIONS {
        egui::ComboBox::from_id_salt(("addcond", salt)).selected_text("Add a condition ...").show_ui(ui, |ui| {
            for (k, name) in COND_NAMES.iter().enumerate() {
                if depth >= cl::MAX_NESTING && (6..=8).contains(&k) {
                    continue;
                }
                if ui.selectable_label(false, *name).clicked() {
                    conds.push(new_cond(k));
                }
            }
        });
    }
}

/// One condition; true when it is to be removed.
fn cond_ui(ui: &mut egui::Ui, salt: &str, c: &mut Cond, depth: usize) -> bool {
    let mut remove = false;
    ui.horizontal_wrapped(|ui| {
        match c {
            Cond::KilledByPlayer => {
                ui.label("killed by a player").on_hover_text("The mob was last hit by a player");
            }
            Cond::OnFire(b) => {
                egui::ComboBox::from_id_salt(("fire", salt)).selected_text(if *b { "mob is burning" } else { "mob is not burning" }).show_ui(ui, |ui| {
                    ui.selectable_value(b, true, "mob is burning");
                    ui.selectable_value(b, false, "mob is not burning");
                });
            }
            Cond::OpenWater(b) => {
                egui::ComboBox::from_id_salt(("water", salt)).selected_text(if *b { "hook in open water" } else { "hook not in open water" }).show_ui(ui, |ui| {
                    ui.selectable_value(b, true, "hook in open water");
                    ui.selectable_value(b, false, "hook not in open water");
                })
                .response
                .on_hover_text("Fishing: the bobber floats in water with nothing but air above it, over a 5 by 5 area (the treasure needs it)");
            }
            Cond::RandomChance(p) => {
                ui.label("random chance").on_hover_text("Draws one random number; holds when it is below the chance");
                let mut pct = *p * 100.0;
                if ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).suffix("%").max_decimals(1)).changed() {
                    *p = pct / 100.0;
                }
            }
            Cond::RandomChanceLooting { chance, per_level } => {
                ui.label("random chance").on_hover_text("Holds when a random number is below the chance plus the bonus per Looting level");
                let (mut a, mut b) = (*chance * 100.0, *per_level * 100.0);
                if ui.add(egui::DragValue::new(&mut a).range(0.0..=100.0).suffix("%").max_decimals(1)).changed() {
                    *chance = a / 100.0;
                }
                ui.label("+");
                if ui.add(egui::DragValue::new(&mut b).range(0.0..=100.0).suffix("% per Looting level").max_decimals(1)).changed() {
                    *per_level = b / 100.0;
                }
            }
            Cond::State { state, min, max } => {
                ui.label("mob state").on_hover_text("A number the mob has: what the table asks about it");
                egui::ComboBox::from_id_salt(("state", salt)).selected_text(state.as_str()).show_ui(ui, |ui| {
                    for (key, tip) in STATES {
                        ui.selectable_value(state, key.to_string(), key).on_hover_text(tip);
                    }
                });
                ui.label("from");
                let (mut lo, mut hi) = ((*min).max(0), (*max).min(255));
                int_drag(ui, &mut lo, 0, 255, "At least this");
                ui.label("to");
                int_drag(ui, &mut hi, 0, 255, "At most this");
                if hi < lo {
                    hi = lo;
                }
                if lo != (*min).max(0) {
                    *min = lo;
                }
                if hi != (*max).min(255) {
                    *max = hi;
                }
            }
            Cond::RandomInt { bound, looting_bound, test, value } => {
                ui.label("1.6.4 draw").on_hover_text("Draws a whole number from 0 up to below the bound (plus the bonus per Looting level) and compares it: how 1.6.4 decides a spider's eye");
                int_drag(ui, bound, 1, 100_000, "The draw is from 0 up to below this");
                ui.label("+");
                int_drag(ui, looting_bound, 0, 100, "Added to the bound per Looting level");
                ui.label("per level; holds when it is");
                egui::ComboBox::from_id_salt(("cmp", salt)).width(52.0).selected_text(test.key()).show_ui(ui, |ui| {
                    for t in Cmp::ALL {
                        ui.selectable_value(test, t, t.key());
                    }
                })
                .response
                .on_hover_text("eq equal, ne not equal, lt less, le less or equal, gt greater, ge greater or equal");
                int_drag(ui, value, -1000, 100_000, "The number it is compared with");
            }
            Cond::RareDrop { bound, threshold } => {
                ui.label("rare drop").on_hover_text("1.6.4's rare drop: draws a whole number from 0 up to below the bound, takes the killer's Looting level off it and holds when the result is below the threshold (a zombie's iron: 200 and 5)");
                int_drag(ui, bound, 1, 100_000, "The draw is from 0 up to below this");
                ui.label("minus Looting is below");
                int_drag(ui, threshold, -1000, 100_000, "Holds when the draw minus the Looting level is below this");
            }
            Cond::KilledBySkeleton => {
                ui.label("killed by a skeleton").on_hover_text("A skeleton (of either kind) killed the mob: how a creeper drops a music disc");
            }
            Cond::AnyOf(_) => {
                ui.label("any of").on_hover_text("Holds when one of these holds (the first that does ends the check: the others draw nothing)");
            }
            Cond::AllOf(_) => {
                ui.label("all of").on_hover_text("Holds when all of these hold");
            }
            Cond::Inverted(_) => {
                ui.label("not").on_hover_text("Holds when the condition below does not");
            }
        }
        if ui.small_button("x").on_hover_text("Remove this condition").clicked() {
            remove = true;
        }
    });
    match c {
        Cond::AnyOf(t) | Cond::AllOf(t) => {
            ui.indent(("terms", salt), |ui| conds_ui(ui, salt, t, depth + 1));
        }
        Cond::Inverted(t) => {
            ui.indent(("term", salt), |ui| {
                let mut gone = false;
                if cond_ui(ui, &format!("{salt}-in"), t, depth + 1) {
                    gone = true;
                }
                if gone {
                    **t = Cond::KilledByPlayer;
                }
            });
        }
        _ => {}
    }
    remove
}

/// A list of functions with an "add" menu. `pool`: only `set_count` is allowed (it runs before the pick).
fn funcs_ui(ui: &mut egui::Ui, salt: &str, funcs: &mut Vec<Func>, pool: bool) {
    let mut del = None;
    let mut up = None;
    for (i, f) in funcs.iter_mut().enumerate() {
        ui.group(|ui| {
            let s = format!("{salt}-{i}");
            ui.horizontal_wrapped(|ui| {
                func_ui(ui, &s, f);
                if !pool {
                    ui.checkbox(&mut f.once, "once").on_hover_text("Run once when the table starts, and every pick of this entry gives that result: how 1.6.4's enchanted book gets its enchantment (the same book each time it is picked in one chest)");
                }
                if i > 0 && ui.small_button("up").on_hover_text("Run this function earlier").clicked() {
                    up = Some(i);
                }
                if ui.small_button("x").on_hover_text("Remove this function").clicked() {
                    del = Some(i);
                }
            });
            ui.collapsing(format!("only if ({})", f.conditions.len()), |ui| {
                ui.weak("The function runs only when these hold.");
                conds_ui(ui, &format!("{s}-c"), &mut f.conditions, 1);
            });
        });
    }
    if let Some(i) = up {
        funcs.swap(i, i - 1);
    }
    if let Some(i) = del {
        funcs.remove(i);
    }
    if funcs.len() < cl::MAX_FUNCTIONS {
        egui::ComboBox::from_id_salt(("addfunc", salt)).selected_text("Add a function ...").show_ui(ui, |ui| {
            for (k, name) in FUNC_NAMES.iter().enumerate() {
                if pool && k != 0 {
                    continue;
                }
                if ui.selectable_label(false, *name).clicked() {
                    funcs.push(new_func(k));
                }
            }
        });
    }
}

fn func_ui(ui: &mut egui::Ui, salt: &str, f: &mut Func) {
    match &mut f.kind {
        FuncKind::SetCount { count, add, max_per_looting } => {
            ui.label(if *add { "add to the count" } else { "count" }).on_hover_text("How many of the item");
            num_ui(ui, salt, count, -64.0, 640.0, 0, "The count (a negative count drops nothing)");
            ui.checkbox(add, "add").on_hover_text("Add to the count so far instead of setting it");
            ui.label("+").on_hover_text("1.6.4 widens the top of the random range with Looting");
            int_drag(ui, max_per_looting, 0, 64, "The top of the range grows by this per Looting level (in the same draw)");
            ui.label("per Looting level");
        }
        FuncKind::SetData { data, state } => {
            ui.label("data value").on_hover_text("The damage / data value of the item (dye colour, wood type, ...)");
            let use_state = !state.is_empty();
            egui::ComboBox::from_id_salt(("datastate", salt)).width(110.0).selected_text(if use_state { state.as_str() } else { "a number" }).show_ui(ui, |ui| {
                if ui.selectable_label(!use_state, "a number").clicked() {
                    state.clear();
                }
                for (key, tip) in STATES {
                    if ui.selectable_label(state == key, key).on_hover_text(tip).clicked() {
                        *state = key.to_string();
                    }
                }
            });
            if state.is_empty() {
                num_ui(ui, salt, data, 0.0, 32767.0, 0, "The data value");
            }
        }
        FuncKind::SetDamage { damage } => {
            ui.label("durability left").on_hover_text("0 is nearly broken, 1 is new (a fraction of the item's durability)");
            num_ui(ui, salt, damage, 0.0, 1.0, 2, "The fraction of durability that is left");
        }
        FuncKind::EnchantRandomly { enchantments } => {
            ui.label("enchant randomly").on_hover_text("One random enchantment at a random level of its range; a book gets it stored. Empty list: any enchantment of 1.6.4");
            let mut text = enchantments.join(", ");
            if ui.add(egui::TextEdit::singleline(&mut text).hint_text("any, or: sharpness, looting").desired_width(180.0)).on_hover_text("Names (sharpness, looting, fortune ...) or ids, separated by commas").changed() {
                *enchantments = text.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            }
        }
        FuncKind::EnchantWithLevels { levels } => {
            ui.label("enchant like a table at level").on_hover_text("As an enchanting table with this many experience levels");
            num_ui(ui, salt, levels, 1.0, 100.0, 0, "The enchanting level");
        }
        FuncKind::LootingEnchant { count, always_draw, limit } => {
            ui.label("Looting bonus").on_hover_text("Without a number: adds a random 0 up to the Looting level (1.6.4's way). With one: adds that many per level (modern)");
            let mut modern = count.is_some();
            if ui.checkbox(&mut modern, "per level").on_hover_text("Add a fixed number per Looting level instead of 1.6.4's random one").changed() {
                *count = if modern { Some(Num::Const(1.0)) } else { None };
            }
            if let Some(c) = count {
                num_ui(ui, salt, c, 0.0, 64.0, 2, "Items added per Looting level");
            } else {
                ui.checkbox(always_draw, "draw at Looting 0 too").on_hover_text("Chickens, cows, pigs and ghasts draw their Looting number even without Looting (it changes the random numbers after it); other mobs draw only with Looting");
            }
            ui.label("at most");
            int_drag(ui, limit, 0, 640, "0 is no limit");
        }
        FuncKind::FurnaceSmelt => {
            ui.label("smelt").on_hover_text("Turns the item into what a furnace makes of it (raw meat into cooked) when there is a recipe; usually with an \"only if the mob is burning\" condition");
        }
    }
}

fn kind_label(k: &EntryKind) -> &'static str {
    match k {
        EntryKind::Item { .. } => "Item",
        EntryKind::Empty => "Nothing",
        EntryKind::Table(_) => "Another table",
        EntryKind::Equipment => "Mob's equipment",
    }
}

fn entry_ui(ui: &mut egui::Ui, salt: &str, e: &mut Entry) {
    ui.horizontal_wrapped(|ui| {
        let current = kind_label(&e.kind);
        egui::ComboBox::from_id_salt(("ekind", salt)).width(110.0).selected_text(current).show_ui(ui, |ui| {
            if ui.selectable_label(matches!(e.kind, EntryKind::Item { .. }), "Item").clicked() && !matches!(e.kind, EntryKind::Item { .. }) {
                e.kind = Entry::item("stick", 1).kind;
            }
            if ui.selectable_label(matches!(e.kind, EntryKind::Empty), "Nothing").on_hover_text("Nothing drops when this is picked: it only takes weight").clicked() {
                e.kind = EntryKind::Empty;
            }
            if ui.selectable_label(matches!(e.kind, EntryKind::Table(_)), "Another table").on_hover_text("Rolls another table in its place").clicked() && !matches!(e.kind, EntryKind::Table(_)) {
                e.kind = EntryKind::Table(String::new());
            }
            if ui.selectable_label(matches!(e.kind, EntryKind::Equipment), "Mob's equipment").on_hover_text("Mob tables: drops what the mob wears or holds, each piece with the drop chance the mob has for its slot (1.6.4's dropEquipment)").clicked() {
                e.kind = EntryKind::Equipment;
            }
        });
        match &mut e.kind {
            EntryKind::Item { name, id, meta } => {
                let mut text = name.clone();
                if ui.add(egui::TextEdit::singleline(&mut text).desired_width(150.0)).on_hover_text("The item's name, for example iron_ingot, golden_apple, cocoa_beans (lower case, underscores; item_<id> for any id)").changed() {
                    *name = text.trim().strip_prefix("minecraft:").unwrap_or(text.trim()).to_string();
                    if let Some((i, m)) = item_names::by_name(name) {
                        *id = i;
                        *meta = m;
                    }
                }
                match item_names::by_name(name) {
                    Some((i, m)) => {
                        ui.weak(mc_core::item_display_names::display_name(i, m));
                    }
                    None => {
                        ui.colored_label(ui.visuals().error_fg_color, "not an item");
                        let hits: Vec<&str> = item_names::ITEM_NAMES.iter().filter(|x| !name.is_empty() && x.0.contains(name.as_str())).map(|x| x.0).take(6).collect();
                        for h in hits {
                            if ui.small_button(h).clicked() {
                                *name = h.to_string();
                                if let Some((i, m)) = item_names::by_name(h) {
                                    *id = i;
                                    *meta = m;
                                }
                            }
                        }
                    }
                }
            }
            EntryKind::Empty => {
                ui.weak("nothing drops");
            }
            EntryKind::Equipment => {
                ui.weak("what the mob wears: each piece by its own chance, 8.5 % by default, more with Looting; worn down; needs a pool with only this entry");
            }
            EntryKind::Table(name) => {
                ui.add(egui::TextEdit::singleline(name).hint_text("pack_id:name, or a vanilla id").desired_width(220.0)).on_hover_text("The table to roll: another table of the pack (pack_id:name or just name), or a vanilla one such as minecraft:chests/simple_dungeon");
            }
        }
        ui.label("weight").on_hover_text("Its share of the pool: an entry of weight 10 is picked twice as often as one of weight 5");
        int_drag(ui, &mut e.weight, 1, cl::MAX_WEIGHT, "The weight");
        ui.label("quality").on_hover_text("Fishing: how luck changes the weight. Luck of the Sea level 2 turns weight 10 and quality -2 into 6, and weight 5 and quality 2 into 9");
        int_drag(ui, &mut e.quality, -1000, 1000, "Added to the weight once per level of luck");
    });
}

/// A mob table's experience: the amount (or a mob state such as a slime's size) and the equipment bonus.
fn experience_ui(ui: &mut egui::Ui, t: &mut LootTable) {
    let mut set = t.experience.is_some();
    ui.horizontal_wrapped(|ui| {
        if ui.checkbox(&mut set, "sets the experience").on_hover_text("Off: the mob keeps its own experience (5 for a monster, 1 to 3 for an animal ...). On: this table says how much a kill gives, when a player hit the mob").changed() {
            t.experience = set.then(|| cl::Experience { amount: Num::Const(5.0), state: String::new(), equipment_bonus: true });
        }
        if let Some(x) = &mut t.experience {
            let mut by_state = !x.state.is_empty();
            egui::ComboBox::from_id_salt("xp-source").width(110.0).selected_text(if by_state { "from the mob" } else { "a number" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut by_state, false, "a number");
                ui.selectable_value(&mut by_state, true, "from the mob");
            });
            if by_state {
                if x.state.is_empty() {
                    x.state = STATES[0].0.to_string();
                }
                egui::ComboBox::from_id_salt("xp-state").selected_text(x.state.clone()).show_ui(ui, |ui| {
                    for (key, tip) in STATES {
                        ui.selectable_value(&mut x.state, key.to_string(), key).on_hover_text(tip);
                    }
                });
            } else {
                x.state.clear();
                num_ui(ui, "xp", &mut x.amount, 0.0, 100_000.0, 0, "The experience of a kill (a number between two draws from the world's Random, as animals do)");
            }
            ui.checkbox(&mut x.equipment_bonus, "plus 1 to 3 per piece of equipment").on_hover_text("1.6.4: every piece of equipment that is not a sure drop adds 1 to 3 (monsters do; animals do not)");
        }
    });
}

fn edit_table(ui: &mut egui::Ui, it: &mut LootItem, simulate_it: &mut bool, remove: &mut bool) {
    ui.horizontal(|ui| {
        ui.label("File name").on_hover_text("The name in the pack (lower case letters, digits, _ and -). The table is called pack_id:name in the world; a structure or an entity variant names it");
        ui.add(egui::TextEdit::singleline(&mut it.name).desired_width(200.0).char_limit(64));
        if !mc_content::pack::valid_item_name(&it.name) {
            ui.colored_label(ui.visuals().error_fg_color, "use a-z 0-9 _ -");
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Kind").on_hover_text("What the table is for. Only information: the place that rolls it decides");
        egui::ComboBox::from_id_salt("loot-kind").selected_text(it.table.kind.strip_prefix("minecraft:").unwrap_or(&it.table.kind)).show_ui(ui, |ui| {
            for k in ["chest", "entity", "fishing", "generic"] {
                ui.selectable_value(&mut it.table.kind, format!("minecraft:{k}"), k);
            }
        });
        ui.checkbox(&mut it.table.drop_singly, "drop items one at a time").on_hover_text("Mob tables: every item of a stack is dropped on its own, as 1.6.4 mobs do. Off: a stack drops as one");
    });
    ui.label("Replaces").on_hover_text("The vanilla tables this table takes the place of in the world. None: the table is only used when something names it (a structure's chest, an entity variant, another table)");
    let mut del = None;
    for (i, r) in it.table.replaces.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(label_of(r)).on_hover_text(r.as_str());
            if ui.small_button("x").on_hover_text("Stop replacing this table").clicked() {
                del = Some(i);
            }
        });
    }
    if let Some(i) = del {
        it.table.replaces.remove(i);
    }
    egui::ComboBox::from_id_salt("loot-replace-add").selected_text("Replace a vanilla table ...").width(240.0).show_ui(ui, |ui| {
        for (id, label, _) in VANILLA {
            if !it.table.replaces.iter().any(|r| r == id) && ui.selectable_label(false, label).on_hover_text(id).clicked() {
                it.table.replaces.push(id.to_string());
            }
        }
    });
    ui.add_space(4.0);
    let it_is_mob = it.table.kind == "minecraft:entity";
    if it_is_mob {
        experience_ui(ui, &mut it.table);
    }
    let mut del_pool = None;
    for (pi, p) in it.table.pools.iter_mut().enumerate() {
        let stage = match p.stage {
            Stage::Drops => "",
            Stage::Extras => " - after the drops",
            Stage::Final => " - at the end",
        };
        egui::CollapsingHeader::new(format!("Pool {} - {} entr{}{stage}", pi + 1, p.entries.len(), if p.entries.len() == 1 { "y" } else { "ies" })).id_salt(("pool", pi)).default_open(true).show(ui, |ui| {
            if it_is_mob {
                ui.horizontal_wrapped(|ui| {
                    ui.label("When").on_hover_text("Mob tables: where in the death the pool is rolled. Drops: the main drops. After the drops: the equipment and the rare drop, after an entity variant's drops. At the end: after the death status and a horse's inventory (the creeper's music disc). The order of the draws is what makes the vanilla tables exact");
                    egui::ComboBox::from_id_salt(("stage", pi)).selected_text(p.stage.key()).show_ui(ui, |ui| {
                        for s in Stage::ALL {
                            ui.selectable_value(&mut p.stage, s, s.key());
                        }
                    });
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Rolls").on_hover_text("How many times the pool picks an entry");
                num_ui(ui, &format!("rolls{pi}"), &mut p.rolls, 0.0, cl::MAX_ROLLS, 0, "The number of picks");
                ui.checkbox(&mut p.draw_single, "draw even with one entry").on_hover_text("1.6.4 draws a random number to pick even when only one entry is left; modern Minecraft does not. Only matters for exact 1.6.4 random numbers");
                if ui.small_button("Remove pool").on_hover_text("Delete this pool").clicked() {
                    del_pool = Some(pi);
                }
            });
            ui.collapsing(format!("Pool conditions ({})", p.conditions.len()), |ui| {
                ui.weak("The pool rolls only when these hold.");
                conds_ui(ui, &format!("pool{pi}"), &mut p.conditions, 1);
            });
            ui.collapsing(format!("Before each pick ({})", p.functions.len()), |ui| {
                ui.weak("A count drawn before the entry is picked, then given to it (1.6.4's witch does this).");
                funcs_ui(ui, &format!("poolf{pi}"), &mut p.functions, true);
            });
            let mut del_entry = None;
            let mut swap = None;
            let n = p.entries.len();
            for (ei, e) in p.entries.iter_mut().enumerate() {
                ui.group(|ui| {
                    let salt = format!("e{pi}-{ei}");
                    entry_ui(ui, &salt, e);
                    ui.horizontal_wrapped(|ui| {
                        if ei > 0 && ui.small_button("up").on_hover_text("Move up").clicked() {
                            swap = Some(ei);
                        }
                        if ei + 1 < n && ui.small_button("down").on_hover_text("Move down").clicked() {
                            swap = Some(ei + 1);
                        }
                        if ui.small_button("Remove entry").clicked() {
                            del_entry = Some(ei);
                        }
                    });
                    if !matches!(e.kind, EntryKind::Empty | EntryKind::Equipment) {
                        ui.collapsing(format!("Functions ({})", e.functions.len()), |ui| funcs_ui(ui, &format!("{salt}f"), &mut e.functions, false));
                    }
                    ui.collapsing(format!("Conditions ({})", e.conditions.len()), |ui| {
                        ui.weak("The entry is a choice only when these hold.");
                        conds_ui(ui, &format!("{salt}c"), &mut e.conditions, 1);
                    });
                });
            }
            if let Some(i) = swap {
                p.entries.swap(i, i - 1);
            }
            if let Some(i) = del_entry {
                p.entries.remove(i);
            }
            if ui.add_enabled(p.entries.len() < cl::MAX_ENTRIES, egui::Button::new("Add an entry")).clicked() {
                p.entries.push(Entry::item("stick", 1));
            }
        });
    }
    if let Some(i) = del_pool {
        it.table.pools.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(it.table.pools.len() < cl::MAX_POOLS, egui::Button::new("Add a pool")).clicked() {
            it.table.pools.push(Pool::default());
        }
        if ui.button("Simulate this table").on_hover_text("Roll it many times (see the Simulator above)").clicked() {
            *simulate_it = true;
        }
        crate::parts_ui::export_button(ui, crate::parts::Kind::Loot, &it.name);
        if ui.button("Remove table").on_hover_text("Delete this table from the pack").clicked() {
            *remove = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_with_vanilla(id: usize) -> LootPage {
        let mut p = LootPage::default();
        p.copy_vanilla(id).unwrap();
        p
    }

    #[test]
    fn a_copied_vanilla_table_replaces_it_and_goes_into_the_pack() {
        let p = page_with_vanilla(0);
        assert_eq!(p.items[0].name, "simple_dungeon");
        assert_eq!(p.items[0].table.replaces, ["minecraft:chests/simple_dungeon"]);
        let entries = p.pack_entries().unwrap();
        let json = String::from_utf8(entries["loot/simple_dungeon.json"].clone()).unwrap();
        let back = LootTable::parse(json.as_bytes()).unwrap();
        assert_eq!(back, p.items[0].table);
    }

    #[test]
    fn every_vanilla_table_copies_and_exports() {
        for (i, v) in VANILLA.iter().enumerate() {
            let mut p = LootPage::default();
            p.copy_vanilla(i).unwrap();
            p.pack_entries().unwrap_or_else(|e| panic!("{}: {e}", v.0));
        }
    }

    #[test]
    fn copying_twice_makes_a_second_name() {
        let mut p = page_with_vanilla(3);
        p.copy_vanilla(3).unwrap();
        assert_eq!((p.items[0].name.as_str(), p.items[1].name.as_str()), ("jungle_temple_dispenser", "jungle_temple_dispenser_2"));
    }

    #[test]
    fn the_simulator_shows_the_odds_of_a_table() {
        // two entries 3 : 1, one roll per chest, rolled 3000 times as plain rolls
        let t = LootTable { pools: vec![Pool { entries: vec![Entry::item("iron_ingot", 3), Entry::item("gold_ingot", 1)], ..Pool::default() }], ..LootTable::default() };
        let r = simulate("t", &t, &[], "", &Context::default(), 3000, 5, false);
        let iron = r.rows.iter().find(|x| x.id == 265).unwrap();
        let gold = r.rows.iter().find(|x| x.id == 266).unwrap();
        assert_eq!(iron.total + gold.total, 3000);
        assert!((2100..2400).contains(&iron.total), "iron {}", iron.total);
        assert_eq!(r.empty, 0);
        // the same seed rolls the same
        assert_eq!(r, simulate("t", &t, &[], "", &Context::default(), 3000, 5, false));
    }

    /// S5: a simulation that would hold the window for long stops at its budget and says how far it got.
    #[test]
    fn a_long_simulation_stops_at_its_budget() {
        let t = vanilla::build("minecraft:chests/simple_dungeon").expect("a vanilla table");
        let r = simulate_within("d", &t, &[], "", &Context::default(), 100_000, 1, true, std::time::Duration::ZERO);
        assert_eq!((r.rolls, r.requested), (1, 100_000), "one roll is always made, then the budget ends it");
        let r = simulate_within("d", &t, &[], "", &Context::default(), 50, 1, true, std::time::Duration::from_secs(60));
        assert_eq!((r.rolls, r.requested), (50, 50), "within the budget it is the same as simulate");
        assert_eq!(r, simulate("d", &t, &[], "", &Context::default(), 50, 1, true));
    }

    #[test]
    fn a_vanilla_chest_simulates_as_chests_and_a_mob_as_drops() {
        let dungeon = vanilla::build("minecraft:chests/simple_dungeon").unwrap();
        let r = simulate("d", &dungeon, &[], "", &Context::default(), 200, 1, true);
        assert!(r.chests && r.rows.len() > 10, "{} kinds", r.rows.len());
        // 8 stacks in 27 slots: a chest holds at most 8 stacks (some may replace each other)
        let zombie = vanilla::build("minecraft:entities/zombie").unwrap();
        let ctx = Context { looting: 3, by_player: true, ..Context::default() };
        let r = simulate("z", &zombie, &[], "", &ctx, 2000, 1, false);
        // the flesh, and now and then the rare drop (the table holds the whole death)
        assert_eq!(r.rows[0].id, 367);
        assert!(r.rows[1..].iter().all(|x| matches!(x.id, 265 | 391 | 392)), "{:?}", r.rows);
        // nextInt(3) + nextInt(looting + 1): 1 + 1.5 per roll
        let mean = r.rows[0].total as f64 / 2000.0;
        assert!((2.3..2.7).contains(&mean), "{mean}");
    }

    #[test]
    fn a_table_nested_in_another_is_found_by_name_and_by_pack_id() {
        let inner = LootTable { pools: vec![Pool { entries: vec![Entry::item("diamond", 1)], ..Pool::default() }], ..LootTable::default() };
        let outer = LootTable { pools: vec![Pool { entries: vec![Entry { kind: EntryKind::Table("mine:inner".into()), weight: 1, quality: 0, conditions: vec![], functions: vec![] }], ..Pool::default() }], ..LootTable::default() };
        let others = vec![("inner".to_string(), inner)];
        let r = simulate("o", &outer, &others, "mine", &Context::default(), 10, 1, false);
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows[0].id, 264);
        // without the pack id the name has no table
        let r = simulate("o", &outer, &others, "", &Context::default(), 10, 1, false);
        assert!(r.rows.is_empty() && r.empty == 10);
    }

    #[test]
    fn a_table_that_does_not_validate_is_not_exported() {
        let mut p = LootPage::default();
        p.items.push(LootItem { name: "bad".into(), table: LootTable { pools: vec![Pool { rolls: Num::Uniform(5.0, 1.0), ..Pool::default() }], ..LootTable::default() } });
        assert!(p.pack_entries().unwrap_err().contains("rolls"));
        p.items[0].name = "Not a name".into();
        p.items[0].table.pools.clear();
        assert!(p.pack_entries().is_err());
    }

    #[test]
    fn the_simulator_includes_the_rare_drop_the_equipment_and_the_experience() {
        let zombie = vanilla::default("minecraft:entities/zombie").unwrap();
        let p = LootPage { equipped: true, ..LootPage::default() };
        let ctx = p.context();
        let r = simulate("zombie", &zombie, &[], "", &ctx, 4000, 3, false);
        let have = |id: i32| r.rows.iter().filter(|x| x.id == id).map(|x| x.total).sum::<u64>();
        // the iron, carrot and potato together are 2.5 % of the kills, the sword 8.5 %
        assert!((50..160).contains(&(have(265) + have(391) + have(392))), "rare {}", have(265) + have(391) + have(392));
        assert!((200..500).contains(&have(267)), "sword {}", have(267));
        assert!(have(367) > 3000);
        // 5 and 1 to 3 more for the two pieces that are not sure drops
        let xp = r.xp.expect("a mob table has experience");
        assert!((8.5..11.5).contains(&xp), "xp {xp}");
        // a creeper's disc needs the skeleton, and a table without experience shows none
        let creeper = vanilla::default("minecraft:entities/creeper").unwrap();
        let disc = |skeleton: bool| {
            let mut c = ctx.clone();
            c.killed_by_skeleton = skeleton;
            simulate("creeper", &creeper, &[], "", &c, 200, 1, false).rows.iter().filter(|x| (2256..=2267).contains(&x.id)).map(|x| x.total).sum::<u64>()
        };
        assert_eq!((disc(false), disc(true)), (0, 200));
        let chest = vanilla::default("minecraft:chests/simple_dungeon").unwrap();
        assert!(simulate("c", &chest, &[], "", &ctx, 10, 1, true).xp.is_none());
    }

    #[test]
    fn load_from_world_with_no_packs_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let mut p = LootPage::default();
        assert!(p.load_from_world(tmp.path(), "x").is_err());
        assert!(!p.dirty());
        p.items.push(LootItem { name: "t".into(), table: LootTable::default() });
        assert!(p.dirty());
        p.mark_saved();
        assert!(!p.dirty());
    }

    #[test]
    fn a_table_that_does_not_read_is_kept_and_written_back_unchanged() {
        let p = page_with_vanilla(0);
        let mut entries = p.pack_entries().unwrap();
        let broken = br#"{"format": 99, "pools": "?"}"#.to_vec();
        entries.insert("loot/broken.json".into(), broken.clone());
        let pack = mc_content::ContentPack::build(&mc_content::Meta { name: "Deep Mobs".into(), ..Default::default() }, "test", None, entries).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(mc_content::world::packs_dir(&world)).unwrap();
        mc_content::pack::write_file(&mc_content::world::packs_dir(&world).join("10-deep.mcsp"), &pack).unwrap();
        let mut q = LootPage::default();
        let text = q.load_from_world(&world, "deep_mobs").unwrap();
        assert!(text.contains("Loaded 1 loot table") && text.contains("1 table could not be read"), "{text}");
        assert!(!q.dirty());
        let out = q.pack_entries().unwrap();
        assert_eq!(out.get("loot/broken.json"), Some(&broken));
        assert!(out.contains_key("loot/simple_dungeon.json"));
        assert!(q.draft_entries().contains_key("loot/broken.json"));
        // an item of the same name wins over the kept entry
        let mut r = LootPage::default();
        r.kept.insert("loot/simple_dungeon.json".into(), b"old".to_vec());
        r.copy_vanilla(0).unwrap();
        assert_ne!(r.pack_entries().unwrap().get("loot/simple_dungeon.json").map(Vec::as_slice), Some(&b"old"[..]));
    }
}
