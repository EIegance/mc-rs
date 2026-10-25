//! `AnvilScreen` (anvil.png) over `AnvilMenu`'s slots: the two inputs at (27, 47) and (76, 47), the result at (134, 47), the
//! rename text field at (62, 24) (a `TextFieldWidget` without border, white, 40 characters), the "Enchantment Cost" text in
//! green, red when the player cannot pay, or "Too Expensive!" from 40 levels on (not in creative mode), the arrow's cross
//! while there are inputs and no result. The screen is the menu's listener: a new stack in the first slot puts its name in
//! the field and sends the rename (`MC|ItemName`: [`SandboxPlayer::anvil_item_name`]).

use crate::container::ContainerState;
use crate::item_render;
use crate::lang::Lang;
use crate::player::SharedPlayer;
use crate::widgets::TextField;
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/container/anvil.png";

/// The inputs (27, 47) and (76, 47), the result (134, 47), then the player's inventory (3-29) and hotbar (30-38).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (27, 47),
        1 => (76, 47),
        2 => (134, 47),
        _ => super::player_part(i, 3, 84, 142),
    }
}

/// The screen's own state: the rename field and what the listener saw of the first slot.
pub struct State {
    pub field: TextField,
    /// The first slot's stack as the listener last saw it (`trackedStacks`: `ItemStack.matches`).
    seen: String,
}

fn stack_key(s: &Option<ItemStack>) -> String {
    format!("{s:?}")
}

impl State {
    /// `init()`: the field at (x + 62, y + 24), 103 x 12, white in both states, no border, 40 characters; then the menu's
    /// `addListener`, which reports the first slot (`onMenuChanged`).
    pub fn new(ctx: &Ctx, st: &ContainerState, player: &SharedPlayer) -> Self {
        let mut field = TextField::new(st.x + 62, st.y + 24, 103, 12);
        field.editable_color = -1;
        field.uneditable_color = -1;
        field.has_border = false;
        field.set_max_length(40);
        let mut s = Self { field, seen: String::new() };
        s.slot_changed(ctx, player);
        s
    }

    /// `onSlotChanged(menu, 0, item)`: the field shows the item's name and is editable if there is an item, whose rename is
    /// sent at once.
    fn slot_changed(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        let item = player.borrow().open_slot(0);
        self.seen = stack_key(&item);
        self.field.set_text(&ctx.font, &item.as_ref().map_or(String::new(), |i| item_render::hover_name(i, &ctx.lang)));
        self.field.set_editable(item.is_some());
        if item.is_some() {
            self.send_rename(ctx, player);
        }
    }

    /// The menu's listener: called each frame, it reports a first slot that differs from what it saw.
    pub fn poll(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        if stack_key(&player.borrow().open_slot(0)) != self.seen {
            self.slot_changed(ctx, player);
        }
    }

    /// `sendRenameUpdates()`: the text (the empty string while it is the item's own name) goes to the menu and the server.
    pub fn send_rename(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        let mut name = self.field.text();
        if let Some(item) = player.borrow().open_slot(0) {
            if !mc_core::anvil::has_custom_hover_name(&item) && name == item_render::hover_name(&item, &ctx.lang) {
                name.clear();
            }
        }
        player.borrow_mut().anvil_item_name(&name);
    }
}

/// `AnvilMenu.repairCost` (window property 0: the cost the menu worked out).
pub fn repair_cost(player: &SharedPlayer) -> i32 {
    player.borrow().open.as_ref().map_or(0, |o| o.menu.anvil.repair_cost)
}

/// `renderMenuBackground`: the panel, the field's backdrop (lit while the first slot holds an item) and the arrow's cross.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind(TEXTURE);
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    let (s0, s1, s2) = {
        let p = player.borrow();
        (p.open_slot(0).is_some(), p.open_slot(1).is_some(), p.open_slot(2).is_some())
    };
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 59, y + 20, 0, st.background_height + if s0 { 0 } else { 16 }, 110, 16);
    if (s0 || s1) && !s2 {
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 99, y + 45, st.background_width, 0, 28, 21);
    }
}

/// What the cost line says: the text, its colour, and whether it is drawn at all (`renderLabels`).
pub fn cost_line(lang: &Lang, cost: i32, creative: bool, xp_level: i32, has_result: bool) -> Option<(String, i32)> {
    if cost <= 0 {
        return None;
    }
    let mut color = 8453920;
    let mut text = lang.translate_format("container.repair.cost", &[&cost.to_string()]);
    if cost >= 40 && !creative {
        text = lang.translate("container.repair.expensive");
        color = 16736352;
    } else if !has_result {
        return None;
    } else if !(creative || xp_level >= cost) {
        // (`slot.canPickUp(player)`: the levels, a cost, an item)
        color = 16736352;
    }
    Some((text, color))
}

/// `renderLabels`: "Repair & Name" at (60, 6) and the cost line at the right edge, y 67 (with its shadow, as the font without
/// the unicode flag draws it: three copies, one pixel off).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer) {
    unsafe { gl::Disable(gl::LIGHTING) };
    let title = ctx.lang.translate("container.repair");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &title, 60, 6, 4210752, false);
    let (cost, creative, xp, has_result) = {
        let p = player.borrow();
        (repair_cost(player), p.creative, p.xp_level, p.open_slot(2).is_some())
    };
    // the rework (ENCH-6): the quote panel of the server's Config instead of the vanilla line ("Too Expensive!" is never shown)
    if let Some(panel) = open_panel(ctx, player) {
        // (debug only: the client's quote against the server's window property 0; the server stays authoritative either way)
        // (a difference that lasts: the server's property is in flight for a moment after every click)
        thread_local! { static FRAMES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
        if panel.outcome.result.is_some() && panel.outcome.levels != cost {
            if FRAMES.with(|f| f.replace(f.get() + 1)) == 90 && std::env::var_os("MC_ENCH_DEBUG").is_some() {
                eprintln!("[ench] the anvil quote {} levels differs from the server's {cost} ({:?})", panel.outcome.levels, panel.op.kind);
            }
        } else {
            FRAMES.with(|f| f.set(0));
        }
        let n = panel.lines.len();
        for (i, (text, color)) in panel.lines.iter().enumerate() {
            let shadow = 0xFF000000u32 as i32 | (color & 16579836) >> 2 | color & 0xFF000000u32 as i32;
            let x = st.background_width - 8 - ctx.font.width(text);
            let y = line_y(n, i);
            for (dx, dy) in [(0, 1), (1, 0), (1, 1)] {
                ctx.font.draw(&mut ctx.res, &mut ctx.tess, text, x + dx, y + dy, shadow, false);
            }
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, text, x, y, *color, false);
        }
        unsafe { gl::Enable(gl::LIGHTING) };
        return;
    }
    if let Some((text, color)) = cost_line(&ctx.lang, cost, creative, xp, has_result) {
        let shadow = 0xFF000000u32 as i32 | (color & 16579836) >> 2 | color & 0xFF000000u32 as i32;
        let x = st.background_width - 8 - ctx.font.width(&text);
        let y = 67;
        for (dx, dy) in [(0, 1), (1, 0), (1, 1)] {
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x + dx, y + dy, shadow, false);
        }
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x, y, color, false);
    }
    unsafe { gl::Enable(gl::LIGHTING) };
}

/// The green and red of the cost line (`renderLabels`).
const GREEN: i32 = 8453920;
const RED: i32 = 16736352;

/// The rework's quote panel (design 6.1, spec 7): the lines of the band between the inputs and the inventory, and the grey lines the
/// result's tooltip gets. Everything comes from `ench_ext::anvil::update` on the slots (the server's own function with the server's Config).
pub struct Panel {
    /// Text and colour of each line, from the top; one line sits at the vanilla y (67), two at 65 and 74.
    pub lines: Vec<(String, i32)>,
    /// What the result's tooltip adds (grey).
    pub tooltip: Vec<String>,
    pub op: mc_core::ench_ext::anvil::AnvilOp,
    pub outcome: mc_core::ench_ext::anvil::AnvilOutcome,
}

/// "N level(s)".
fn levels_word(n: i64) -> String {
    format!("{n} level{}", if n == 1 { "" } else { "s" })
}

/// The name of `n` units of a repair material (diamonds and ingots count; leather, cobblestone and planks are mass nouns).
fn material_name(lang: &Lang, id: i32, n: i64) -> String {
    let name = item_render::hover_name(&ItemStack::new(id, 1, 0), lang);
    if n != 1 && matches!(id, 264..=266) {
        format!("{name}s")
    } else {
        name
    }
}

/// Greedy word wrap into at most `max_lines` lines of at most `max` pixels (a longer word stays whole; what does not fit is dropped).
pub fn wrap(text: &str, max: i32, width: &dyn Fn(&str) -> i32, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let try_line = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if cur.is_empty() || width(&try_line) <= max {
            cur = try_line;
        } else {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines.truncate(max_lines);
    lines
}

/// The panel for the inputs as the screen sees them. `width` measures a text in pixels (the band is 160 wide).
#[allow(clippy::too_many_arguments)]
pub fn panel(cfg: &mc_core::ench_ext::EnchConfig, lang: &Lang, left: &ItemStack, right: Option<&ItemStack>, name: &Option<String>, creative: bool, level: i32, width: &dyn Fn(&str) -> i32) -> Panel {
    use mc_core::ench_ext::anvil::{full_repair, pct, update, NameChange, OpKind};
    let (op, out) = update(cfg, left, right, name, creative, level);
    let colour = |ok: bool| if ok { GREEN } else { RED };
    let d = mc_core::anvil::max_damage(left.id).max(1);
    let mut lines: Vec<(String, i32)> = Vec::new();
    let mut tooltip: Vec<String> = Vec::new();
    // "XP cost: N levels, +P %" (P only for a repair)
    let xp_line = |levels: i64, restored: i32, ok: bool| {
        let pc = if restored > 0 { format!(", +{} %", pct(restored, d)) } else { String::new() };
        (format!("XP cost: {}{pc}", levels_word(levels)), colour(ok))
    };
    let costs = format!("Costs {} (you have {level})", levels_word(i64::from(out.levels)));
    match op.kind {
        // the line with the real cost (a rename: the flat anvil.rename-cost, 1 level)
        OpKind::Rename | OpKind::BookToItem | OpKind::BookToBook if out.result.is_some() && out.levels > 0 => {
            lines.push((lang.translate_format("container.repair.cost", &[&out.levels.to_string()]), colour(out.affordable)));
            if !matches!(op.kind, OpKind::Rename) {
                tooltip.push(if creative { "No levels taken in creative mode".to_string() } else { costs });
            }
        }
        OpKind::MaterialRepair if out.result.is_some() => {
            let right = right.expect("the material");
            let units = i64::from(out.material_units);
            lines.push((format!("Repair material: {units} {}", material_name(lang, right.id, units)), GREEN));
            lines.push(xp_line(i64::from(out.levels), out.restored, out.affordable));
            tooltip.push(format!("Restores {} / {d} durability ({} %)", out.restored, pct(out.restored, d)));
            let full = full_repair(cfg, left).map_or(String::new(), |f| format!(" (full repair: {})", f.units));
            tooltip.push(format!("Uses {units} of {} {}{full}", right.size, material_name(lang, right.id, i64::from(right.size))));
            tooltip.push(if creative { "No levels taken in creative mode".to_string() } else { costs });
        }
        OpKind::ItemRepair { .. } if out.result.is_some() => {
            let right = right.expect("the donor");
            lines.push((format!("Repair item: {}", item_render::hover_name(right, lang)), GREEN));
            lines.push(xp_line(i64::from(out.levels), out.restored, out.affordable));
            tooltip.push(format!("Restores {} / {d} durability ({} %)", out.restored, pct(out.restored, d)));
            tooltip.push(if creative { "No levels taken in creative mode".to_string() } else { costs });
        }
        OpKind::ItemMerge if out.result.is_some() => {
            lines.push(("Enchantment merge".to_string(), GREEN));
            lines.push(xp_line(i64::from(out.levels), out.restored, out.affordable));
            if out.restored > 0 {
                tooltip.push(format!("Restores {} / {d} durability ({} %)", out.restored, pct(out.restored, d)));
            }
            tooltip.push("Enchantment merge: future repairs cost more".to_string());
            tooltip.push(if creative { "No levels taken in creative mode".to_string() } else { costs });
        }
        // the item alone: what repairing all its damage would take (spec 7: shown when an item is placed)
        OpKind::None if right.is_none() && op.rename == NameChange::Keep => {
            if let Some(f) = full_repair(cfg, left) {
                lines.push((format!("Repair material: {} {}", f.units, material_name(lang, f.material, f.units)), GREEN));
                lines.push(xp_line(f.levels, f.restored, creative || i64::from(level) >= f.levels));
            }
        }
        _ => {}
    }
    // a refusal (or a note on a result): the reason, in red where the cost goes
    if let Some(m) = &out.message {
        if out.result.is_none() {
            lines = wrap(&m.text, 160, width, 2).into_iter().map(|t| (t, RED)).collect();
        } else {
            tooltip.push(m.text.clone());
        }
    }
    Panel { lines, tooltip, op, outcome: out }
}

impl Panel {
    /// The panel with `enchanting_hints` off: only what vanilla shows. A result with a cost has the vanilla "Enchantment Cost: N" line (the
    /// real cost, green when the player can pay and red when not, never "Too Expensive!"); no quote, no refusal text, no tooltip lines.
    pub fn without_hints(mut self, lang: &Lang) -> Panel {
        self.lines.clear();
        self.tooltip.clear();
        if self.outcome.result.is_some() && self.outcome.levels > 0 {
            let color = if self.outcome.affordable { GREEN } else { RED };
            self.lines.push((lang.translate_format("container.repair.cost", &[&self.outcome.levels.to_string()]), color));
        }
        self
    }
}

/// The y of the panel's lines: one at the vanilla cost line's 67, two at 65 and 74 (the band between the inputs and the inventory).
pub fn line_y(n: usize, i: usize) -> i32 {
    if n == 1 {
        67
    } else {
        65 + 9 * i as i32
    }
}

/// The rework's panel of the open anvil, from the synced slots; `None` for a vanilla anvil (no Config) or an empty first slot.
pub fn open_panel(ctx: &Ctx, player: &SharedPlayer) -> Option<Panel> {
    let p = player.borrow();
    let o = p.open.as_ref()?;
    let cfg = o.menu.ench_ext.as_ref()?.cfg.clone();
    let left = p.open_slot(0)?;
    let right = p.open_slot(1);
    let panel = panel(&cfg, &ctx.lang, &left, right.as_ref(), &o.menu.anvil.item_name, p.creative, p.xp_level, &|t| ctx.font.width(t));
    Some(if crate::ext_options::enchanting_hints() { panel } else { panel.without_hints(&ctx.lang) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{OpenContainer, SandboxPlayer};
    use mc_core::menu::MenuKind;

    /// `AnvilMenu`'s constructor: inputs (27, 47) and (76, 47), the result (134, 47), the player's slots at 84 and 142.
    #[test]
    fn slot_layout() {
        assert_eq!((slot_pos(0), slot_pos(1), slot_pos(2)), ((27, 47), (76, 47), (134, 47)));
        assert_eq!(slot_pos(3), (8, 84));
        assert_eq!(slot_pos(3 + 26), (8 + 8 * 18, 84 + 2 * 18));
        assert_eq!(slot_pos(30), (8, 142));
    }

    /// `renderLabels`' cost line: green, red when the levels do not suffice, "Too Expensive!" from 40 (survival), nothing
    /// without a result (below 40) or a cost.
    #[test]
    fn the_cost_line() {
        let lang = Lang::load(b"container.repair.cost=Enchantment Cost: %1$d\ncontainer.repair.expensive=Too Expensive!\n");
        assert_eq!(cost_line(&lang, 0, false, 30, true), None);
        assert_eq!(cost_line(&lang, 2, false, 30, true), Some(("Enchantment Cost: 2".to_string(), 8453920)));
        assert_eq!(cost_line(&lang, 2, false, 1, true), Some(("Enchantment Cost: 2".to_string(), 16736352)));
        assert_eq!(cost_line(&lang, 2, true, 0, true), Some(("Enchantment Cost: 2".to_string(), 8453920)));
        assert_eq!(cost_line(&lang, 3, false, 30, false), None);
        assert_eq!(cost_line(&lang, 40, false, 99, false), Some(("Too Expensive!".to_string(), 16736352)));
        assert_eq!(cost_line(&lang, 40, true, 99, true), Some(("Enchantment Cost: 40".to_string(), 8453920)));
        assert_eq!(cost_line(&lang, 40, true, 99, false), None);
    }

    // ---- the rework's quote panel (ENCH-6): its text is `ench_ext::anvil::update`'s numbers, nothing else

    fn lang_en() -> Lang {
        Lang::load(b"item.diamond.name=Diamond\nitem.ingotIron.name=Iron Ingot\nitem.pickaxeDiamond.name=Diamond Pickaxe\ncontainer.repair.cost=Enchantment Cost: %1$d\ncontainer.repair.expensive=Too Expensive!\n")
    }

    fn five(t: &str) -> i32 {
        5 * t.chars().count() as i32
    }

    fn ench_pick(damage: i32, ench: &[(i32, i32)]) -> ItemStack {
        let mut s = ItemStack::new(278, 1, damage);
        for &(id, lvl) in ench {
            mc_core::enchant::add_enchantment(&mut s, id, lvl);
        }
        s
    }

    /// A material repair: line 1 and 2 carry the units, levels and the percentage `evaluate` gives (the same call the server makes), in the
    /// colours of the vanilla cost line; a player short of the levels sees the XP line red; the tooltip lists the figures of the quote.
    #[test]
    fn the_panel_shows_the_numbers_of_evaluate() {
        let cfg = mc_core::ench_ext::EnchConfig::default();
        let lang = lang_en();
        let (pick, mats) = (ench_pick(900, &[(32, 3)]), ItemStack::new(264, 8, 0));
        let (_op, out) = mc_core::ench_ext::anvil::update(&cfg, &pick, Some(&mats), &None, false, 100);
        let pct = mc_core::ench_ext::anvil::pct(out.restored, 1561);
        let p = panel(&cfg, &lang, &pick, Some(&mats), &None, false, 100, &five);
        assert_eq!(p.lines.len(), 2);
        let (units, levels) = (out.material_units, out.levels);
        assert_eq!(p.lines[0], (format!("Repair material: {units} Diamond{}", if units == 1 { "" } else { "s" }), GREEN));
        assert_eq!(p.lines[1], (format!("XP cost: {levels} level{}, +{pct} %", if levels == 1 { "" } else { "s" }), GREEN));
        assert!(!p.lines.iter().any(|(t, _)| t.contains("Too Expensive")));
        assert_eq!(p.tooltip[0], format!("Restores {} / 1561 durability ({pct} %)", out.restored));
        assert!(p.tooltip[1].starts_with(&format!("Uses {units} of 8 Diamond")) && p.tooltip[1].contains("(full repair: "), "{:?}", p.tooltip);
        assert_eq!(p.tooltip[2], format!("Costs {levels} level{} (you have 100)", if levels == 1 { "" } else { "s" }));
        // too few levels: the XP line is red, the numbers are the same
        let poor = panel(&cfg, &lang, &pick, Some(&mats), &None, false, 0, &five);
        assert_eq!((poor.lines[0].0.clone(), poor.lines[1].0.clone()), (p.lines[0].0.clone(), p.lines[1].0.clone()));
        assert_eq!((poor.lines[0].1, poor.lines[1].1), (GREEN, RED));
        // a creative player is never short
        assert_eq!(panel(&cfg, &lang, &pick, Some(&mats), &None, true, 0, &five).lines[1].1, GREEN);
        // one line of the table at the vanilla y, two in the band
        assert_eq!((line_y(1, 0), line_y(2, 0), line_y(2, 1)), (67, 65, 74));
    }

    /// With only the item in the anvil the panel quotes the full repair (spec 7); rename-only is one line at the flat rename cost (1
    /// level, whatever the item) and a cost of 40 levels or more never says "Too Expensive!".
    #[test]
    fn the_preview_the_rename_and_no_too_expensive() {
        let cfg = mc_core::ench_ext::EnchConfig::default();
        let lang = lang_en();
        let pick = ench_pick(900, &[]);
        let full = mc_core::ench_ext::anvil::full_repair(&cfg, &pick).unwrap();
        let p = panel(&cfg, &lang, &pick, None, &None, false, 100, &five);
        assert_eq!(p.lines[0].0, format!("Repair material: {} Diamond{}", full.units, if full.units == 1 { "" } else { "s" }));
        assert!(p.lines[1].0.starts_with(&format!("XP cost: {} level", full.levels)), "{:?}", p.lines);
        assert!(panel(&cfg, &lang, &ench_pick(0, &[]), None, &None, false, 100, &five).lines.is_empty(), "undamaged: nothing to quote");
        // rename only: one level, and the panel's quote is the server's (the same pure function on the same slots)
        let sword = ItemStack::new(276, 1, 0);
        let name = Some("Excalibur".to_string());
        let r = panel(&cfg, &lang, &sword, None, &name, false, 30, &five);
        assert_eq!(r.outcome.levels, 1);
        assert_eq!(r.outcome.levels, mc_core::ench_ext::anvil::update(&cfg, &sword, None, &name, false, 30).1.levels);
        assert_eq!(r.lines, vec![cost_line(&lang, r.outcome.levels, false, 30, true).unwrap()]);
        assert_eq!(r.tooltip, Vec::<String>::new());
        // a book on an item with a high prior work: 40 levels or more is offered and quoted, no refusal text
        let mut worn = ench_pick(0, &[]);
        mc_core::anvil::set_repair_cost(&mut worn, 63);
        let mut book = ItemStack::new(403, 1, 0);
        mc_core::enchant::add_stored_enchantment(&mut book, 35, 3);
        let b = panel(&cfg, &lang, &worn, Some(&book), &None, false, 100, &five);
        assert!(b.outcome.levels >= 40, "{}", b.outcome.levels);
        assert_eq!(b.lines.len(), 1);
        assert_eq!(b.lines[0], (format!("Enchantment Cost: {}", b.outcome.levels), GREEN));
        let poor = panel(&cfg, &lang, &worn, Some(&book), &None, false, 5, &five);
        assert_eq!(poor.lines[0].1, RED);
    }

    /// A refusal is the server's text in red, wrapped into the two lines of the band.
    #[test]
    fn a_refusal_is_wrapped_in_red() {
        let cfg = mc_core::ench_ext::EnchConfig::default();
        let lang = lang_en();
        let exceptional = ench_pick(0, &[(32, 7)]);
        let mut book = ItemStack::new(403, 1, 0);
        mc_core::enchant::add_stored_enchantment(&mut book, 35, 1);
        let p = panel(&cfg, &lang, &exceptional, Some(&book), &None, false, 100, &five);
        assert!(p.outcome.result.is_none());
        assert_eq!(p.lines.len(), 2);
        assert_eq!(p.lines.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" "), "Enchanted books cannot be applied to exceptional items");
        assert!(p.lines.iter().all(|(t, c)| *c == RED && five(t) <= 160));
        // the word wrap itself: greedy, whole words, at most the lines asked for
        assert_eq!(wrap("aa bb cc dd", 8, &|t| t.len() as i32, 2), vec!["aa bb cc", "dd"]);
        assert_eq!(wrap("aa bb cc dd", 5, &|t| t.len() as i32, 3), vec!["aa bb", "cc dd"]);
        assert_eq!(wrap("aaaaaaaaaa b", 3, &|t| t.len() as i32, 5), vec!["aaaaaaaaaa", "b"]);
        assert_eq!(wrap("a b c d", 1, &|t| t.len() as i32, 2), vec!["a", "b"]);
    }

    /// `enchanting_hints` off: the panel is vanilla's single "Enchantment Cost: N" line (the real cost, green when payable, red when not, never
    /// "Too Expensive!") when there is a result; no quote, no refusal text, no tooltip line, and nothing at all without a result.
    #[test]
    fn without_hints_the_panel_is_the_vanilla_line() {
        let cfg = mc_core::ench_ext::EnchConfig::default();
        let lang = lang_en();
        let (pick, mats) = (ench_pick(900, &[(32, 3)]), ItemStack::new(264, 8, 0));
        let full = panel(&cfg, &lang, &pick, Some(&mats), &None, false, 100, &five);
        let plain = full.without_hints(&lang);
        let levels = plain.outcome.levels;
        assert_eq!(plain.lines, vec![(format!("Enchantment Cost: {levels}"), GREEN)]);
        assert!(plain.tooltip.is_empty());
        // too few levels: the same line, red
        let poor = panel(&cfg, &lang, &pick, Some(&mats), &None, false, 0, &five).without_hints(&lang);
        assert_eq!(poor.lines, vec![(format!("Enchantment Cost: {levels}"), RED)]);
        // 40 levels or more: still the cost, never "Too Expensive!"
        let mut worn = ench_pick(0, &[]);
        mc_core::anvil::set_repair_cost(&mut worn, 63);
        let mut book = ItemStack::new(403, 1, 0);
        mc_core::enchant::add_stored_enchantment(&mut book, 35, 3);
        let big = panel(&cfg, &lang, &worn, Some(&book), &None, false, 100, &five).without_hints(&lang);
        assert!(big.outcome.levels >= 40 && big.lines.len() == 1 && !big.lines[0].0.contains("Expensive"), "{:?}", big.lines);
        // the item alone (a preview), and a refusal: no line, as in vanilla when the items do not combine
        assert!(panel(&cfg, &lang, &pick, None, &None, false, 100, &five).without_hints(&lang).lines.is_empty());
        let exceptional = ench_pick(0, &[(32, 7)]);
        let mut book = ItemStack::new(403, 1, 0);
        mc_core::enchant::add_stored_enchantment(&mut book, 35, 1);
        let refused = panel(&cfg, &lang, &exceptional, Some(&book), &None, false, 100, &five).without_hints(&lang);
        assert!(refused.outcome.result.is_none() && refused.lines.is_empty() && refused.tooltip.is_empty());
    }

    fn player_with_anvil(xp: i32) -> SandboxPlayer {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.xp_level = xp;
        p.inv.items[0] = Some(ItemStack::new(267, 1, 120));
        p.inv.items[1] = Some(ItemStack::new(265, 5, 0));
        p.open = Some(OpenContainer::new(MenuKind::Anvil(3, 64, 4), "container.repair"));
        // the hotbar's first two slots are menu slots 30 and 31: shift-clicked into the inputs
        p.click_open_menu(30, 0, 1);
        p.click_open_menu(31, 0, 1);
        p
    }

    /// The screen's menu calls: the sword and the iron go into the inputs, the result and its cost appear, a rename
    /// (`MC|ItemName`) changes the result; a name over 30 characters is ignored, the section sign is cut out.
    #[test]
    fn repair_and_rename_through_the_menu() {
        let mut p = player_with_anvil(30);
        assert_eq!(p.open_slot(0).map(|s| s.id), Some(267));
        assert_eq!(p.open_slot(1).map(|s| s.id), Some(265));
        let result = p.open_slot(2).expect("a repaired sword");
        assert!(result.metadata < 120);
        let plain = player_with_anvil(30).open.as_ref().unwrap().menu.anvil.repair_cost;
        assert!(plain > 0);
        p.anvil_item_name("Exca\u{a7}libur");
        assert_eq!(mc_core::anvil::custom_hover_name(&p.open_slot(2).expect("renamed")).as_deref(), Some("Excalibur"));
        let renamed_cost = p.open.as_ref().unwrap().menu.anvil.repair_cost;
        assert!(renamed_cost > plain, "a rename costs a level more");
        p.anvil_item_name(&"x".repeat(31));
        assert_eq!(mc_core::anvil::custom_hover_name(&p.open_slot(2).unwrap()).as_deref(), Some("Excalibur"), "ignored");
        // the empty name resets the rename
        p.anvil_item_name("");
        assert_eq!(mc_core::anvil::custom_hover_name(&p.open_slot(2).unwrap()), None);
        assert_eq!(p.open.as_ref().unwrap().menu.anvil.repair_cost, plain);
    }

    /// Taking the result needs the levels: without them the click does nothing; with them it costs them, uses up the inputs and
    /// queues the anvil's wear.
    #[test]
    fn taking_the_result_costs_levels() {
        let mut poor = player_with_anvil(0);
        poor.click_open_menu(2, 0, 0);
        assert!(poor.inv.cursor.is_none() && poor.open_slot(0).is_some(), "not enough levels");
        let mut p = player_with_anvil(30);
        let cost = p.open.as_ref().unwrap().menu.anvil.repair_cost;
        p.click_open_menu(2, 0, 0);
        assert_eq!(p.inv.cursor.as_ref().map(|s| s.id), Some(267));
        assert_eq!(p.pending_levels, -cost);
        assert!(p.open_slot(0).is_none());
        assert_eq!(p.anvil_used, vec![(3, 64, 4)]);
    }
}
