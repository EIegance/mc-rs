//! EXT-STATS (**not vanilla**, Rust-only; on unless `modern_stats_screen` is off, `ext_options.rs`): a statistics screen in the style of
//! modern Minecraft (1.13 and later). Tabs General (a two-column list, formatted values), Items (a table: item icon and name, then the
//! columns Mined / Broken / Crafted / Used, sorted by clicking a column header) and Mobs (the combat counters), a scrollbar, vanilla's
//! buttons. It reads what the vanilla `StatsScreen` reads (`Minecraft.stats`, [`PlayerStats`]). With only what 1.6.4 keeps there is no "picked
//! up" or "dropped" per item and no kills per mob type, so the Mobs tab has three summary rows.
//!
//! With the backport `bp_more_stats` in force on the server (`mc_core::bp_ext::stats`; the client knows it from `MCRS|Ext`) the screen has four
//! tabs - General (the vanilla counters and the modern ones), Blocks (mined for every block, crafted, used, picked up, dropped), Items (broken,
//! crafted, used, picked up, dropped) and Mobs (killed and killed by, per mob). The vanilla screen (`stats_screens.rs`) stays reachable with
//! the option off; the parity mode `vanilla_menus` always shows it (`stats_screens::open`).
//!
//! The model (rows, sorting, scroll arithmetic, layout) is plain functions below, tested without a window; [`ModernStatsScreen`] draws it.

use crate::client_stats::ClientStats;
use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::stats_screens::StatsScreen;
use crate::Ctx;
use mc_core::bp_ext::stats as bs;
use mc_core::stats::{self, PlayerStats};
use render_gl::gl;
use std::cell::RefCell;
use std::rc::Rc;

/// LWJGL key codes of the keys that scroll (`Keyboard.KEY_UP` ...).
const KEY_UP: i32 = 200;
const KEY_PAGE_UP: i32 = 201;
const KEY_DOWN: i32 = 208;
const KEY_PAGE_DOWN: i32 = 209;

// ---- the model -------------------------------------------------------------------------------------------------------------------

/// The tabs. Blocks exists only with the extended statistics; without them the vanilla blocks list is part of Items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    General,
    Blocks,
    Items,
    Mobs,
}

impl Tab {
    /// The tab a scene's `screen=stats:<tab>` names.
    pub fn from_scene(name: &str) -> Tab {
        match name.trim() {
            "items" => Tab::Items,
            "blocks" => Tab::Blocks,
            "mobs" => Tab::Mobs,
            _ => Tab::General,
        }
    }

    /// The tab as it is without the extended statistics: Blocks is part of Items.
    pub fn plain(self) -> Tab {
        if self == Tab::Blocks {
            Tab::Items
        } else {
            self
        }
    }

    fn index(self) -> usize {
        match self {
            Tab::General => 0,
            Tab::Blocks => 1,
            Tab::Items => 2,
            Tab::Mobs => 3,
        }
    }
}

/// One line of the General tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneralRow {
    pub name: String,
    pub value: String,
    /// Whether the counter is zero (shown dimmer).
    pub zero: bool,
}

/// Every general statistic of 1.6.4 (`Stats.GENERAL`, in its order) with its name (`translate`) and its value in the statistic's own format:
/// distances in km / m / cm, the time played in y / d / h / m / s, damage in hearts' tenths, the rest as numbers with thousands separators.
/// `extended`: the modern counters of `bp_more_stats` follow, in their own order and wording.
pub fn general_rows(stats: &PlayerStats, translate: &dyn Fn(&str) -> String, extended: bool) -> Vec<GeneralRow> {
    let mut rows: Vec<GeneralRow> = stats::GENERAL
        .iter()
        .map(|g| {
            let v = stats.get(g.id);
            GeneralRow { name: translate(g.key), value: g.formatter.format(v), zero: v == 0 }
        })
        .collect();
    if extended {
        rows.extend(bs::CUSTOM.iter().map(|c| {
            let v = stats.get(bs::CUSTOM_BASE + c.n);
            GeneralRow { name: c.name.to_string(), value: c.formatter.format(v), zero: v == 0 }
        }));
    }
    rows
}

/// The statistic columns of the Items and Blocks tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemStat {
    Mined,
    Broken,
    Crafted,
    Used,
    PickedUp,
    Dropped,
}

/// The columns 1.6.4 keeps: the one table of the plain screen.
pub const ITEM_STATS: [ItemStat; 4] = [ItemStat::Mined, ItemStat::Broken, ItemStat::Crafted, ItemStat::Used];
/// The columns of the Blocks and Items tabs with the extended statistics.
pub const BLOCK_STATS: [ItemStat; 5] = [ItemStat::Mined, ItemStat::Crafted, ItemStat::Used, ItemStat::PickedUp, ItemStat::Dropped];
pub const TOOL_STATS: [ItemStat; 5] = [ItemStat::Broken, ItemStat::Crafted, ItemStat::Used, ItemStat::PickedUp, ItemStat::Dropped];

/// The columns of a tab.
pub fn columns(tab: Tab, extended: bool) -> &'static [ItemStat] {
    match (tab, extended) {
        (Tab::Blocks, true) => &BLOCK_STATS,
        (Tab::Items, true) => &TOOL_STATS,
        _ => &ITEM_STATS,
    }
}

impl ItemStat {
    pub fn label(self) -> &'static str {
        match self {
            ItemStat::Mined => "Mined",
            ItemStat::Broken => "Broken",
            ItemStat::Crafted => "Crafted",
            ItemStat::Used => "Used",
            ItemStat::PickedUp => "Picked Up",
            ItemStat::Dropped => "Dropped",
        }
    }

    /// The column's icon in `stats_icons.png` (the u of the 18-pixel square in the row at v = 18; the same icons as vanilla's headers). The two
    /// new columns have none in that sheet: they show an item instead ([`ItemStat::icon_item`]).
    fn icon_u(self) -> Option<i32> {
        match self {
            ItemStat::Mined => Some(54),
            ItemStat::Broken => Some(72),
            ItemStat::Crafted => Some(18),
            ItemStat::Used => Some(36),
            ItemStat::PickedUp | ItemStat::Dropped => None,
        }
    }

    /// The item drawn in the header of a column without an icon in the sheet: a hopper takes items in, a dropper puts them out.
    fn icon_item(self) -> Option<i32> {
        match self {
            ItemStat::PickedUp => Some(410),
            ItemStat::Dropped => Some(158),
            _ => None,
        }
    }

    /// The statistic of an item or block in this column (none: the column does not apply, shown as "-").
    pub fn stat_of(self, item: i32) -> Option<i32> {
        match self {
            // (the entry's own statistic, as vanilla's Blocks list shows it: a block merged into another has no row of its own)
            ItemStat::Mined => (item < 256 && stats::mined_list().contains(&item)).then_some(stats::BLOCKS_MINED_BASE + item),
            ItemStat::Broken => stats::broken_stat(item),
            ItemStat::Crafted => stats::crafted_stat(item),
            ItemStat::Used => stats::used_stat(item),
            ItemStat::PickedUp => bs::of(bs::PICKED_UP, item),
            ItemStat::Dropped => bs::of(bs::DROPPED, item),
        }
    }

    /// The count of a row in this column. `block` is the block id of a Blocks row (the mined count is the block's, the others are its item's:
    /// `item`); the extended "mined" counts every block, the vanilla one (kept for the blocks that had one before) only those with a statistic.
    fn value(self, stats: &PlayerStats, item: i32, block: Option<i32>, extended: bool) -> Option<i32> {
        match (self, block) {
            (ItemStat::Mined, Some(b)) if extended => {
                let any = stats.get(bs::MINED_ANY + b);
                let own = ItemStat::Mined.stat_of(b).map_or(0, |s| stats.get(s));
                Some(any.max(own))
            }
            (ItemStat::Mined, Some(_)) | (ItemStat::Mined, None) => self.stat_of(item).map(|s| stats.get(s)),
            _ => self.stat_of(item).map(|s| stats.get(s)),
        }
    }
}

/// One row of the Items or Blocks table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRow {
    /// The id the rows are ordered by (the block id on the Blocks tab, else the item id).
    pub item: i32,
    /// The item whose icon and name the row shows (the block's item; the same as `item` for an item).
    pub icon: i32,
    pub name: String,
    /// One count per column of the tab ([`columns`]); none where 1.6.4 has no such statistic for the item.
    pub values: Vec<Option<i32>>,
}

/// The item that stands for a block that is not held as itself (a bed is mined as block 26 and held as item 355), for its icon and name; the
/// crops stand for what they give. The item's own counts (picked up, crafted ...) are the block's row, not the Items tab's.
fn block_alias(block: i32) -> Option<i32> {
    Some(match block {
        26 => 355,
        55 => 331,
        59 => 296,
        62 => 61,
        63 | 68 => 323,
        64 => 324,
        71 => 330,
        74 => 73,
        75 => 76,
        83 => 338,
        92 => 354,
        93 | 94 => 356,
        115 => 372,
        117 => 379,
        118 => 380,
        124 => 123,
        132 => 287,
        140 => 390,
        141 => 391,
        142 => 392,
        144 => 397,
        149 | 150 => 404,
        _ => return None,
    })
}

/// The item whose icon and name a Blocks row shows: its alias, else the block's own item.
pub fn block_icon(block: i32) -> Option<i32> {
    block_alias(block).or_else(|| mc_core::item::by_id(block).map(|_| block))
}

/// The items and blocks with a count above zero in any column. Plain: vanilla's Blocks list (the mined list) and Items list (the used list)
/// in one table, by id. Extended: the Blocks tab lists every block (below 256 that exists), the Items tab every item that is no block's.
pub fn item_rows(stats: &PlayerStats, name_of: &dyn Fn(i32) -> String, tab: Tab, extended: bool) -> Vec<ItemRow> {
    let cols = columns(tab, extended);
    let build = |key: i32, icon: i32, block: Option<i32>| {
        let values: Vec<Option<i32>> = cols.iter().map(|c| c.value(stats, icon, block, extended)).collect();
        values.iter().any(|v| v.is_some_and(|v| v > 0)).then(|| ItemRow { item: key, icon, name: name_of(icon), values })
    };
    if !extended {
        let mut ids: Vec<i32> = stats::mined_list().iter().chain(stats::used_list().iter()).copied().collect();
        ids.sort_unstable();
        ids.dedup();
        return ids.into_iter().filter_map(|item| build(item, item, None)).collect();
    }
    if tab == Tab::Blocks {
        return (1..256).filter(|&b| mc_core::block::by_id(b).is_some()).filter_map(|b| build(b, block_icon(b)?, Some(b))).collect();
    }
    // (an item that stands for a block: its counts are the Blocks tab's)
    let standing: Vec<i32> = (1..256).filter_map(block_alias).collect();
    (256..bs::KIND).filter(|&i| mc_core::item::by_id(i).is_some() && !standing.contains(&i)).filter_map(|i| build(i, i, None)).collect()
}

/// One row of the Mobs table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobRow {
    /// The mob type (`Entities.getId`, 0 for a player), the order of the table; the plain table's three rows are 0, 1 and 2.
    pub id: i32,
    pub name: String,
    pub killed: Option<i32>,
    pub killed_by: Option<i32>,
}

/// Plain: 1.6.4 counts kills in total (`mobKills`, `playerKills`) and deaths (`deaths`, whatever killed the player), not per mob type, so the
/// table has these three rows and "-" where a counter does not exist. Extended: a row per mob type with a kill or a death (`translate` gives the
/// 1.6.4 name of the mob from its language key).
pub fn mob_rows(stats: &PlayerStats, translate: &dyn Fn(&str) -> String, extended: bool) -> Vec<MobRow> {
    if !extended {
        return vec![
            MobRow { id: 0, name: "All mobs".into(), killed: Some(stats.get(stats::MOBS_KILLED)), killed_by: None },
            MobRow { id: 1, name: "Players".into(), killed: Some(stats.get(stats::PLAYERS_KILLED)), killed_by: None },
            MobRow { id: 2, name: "Anything (deaths)".into(), killed: None, killed_by: Some(stats.get(stats::DEATHS)) },
        ];
    }
    bs::MOBS
        .iter()
        .filter_map(|&(id, key)| {
            let (killed, killed_by) = (stats.get(bs::KILLED + id), stats.get(bs::KILLED_BY + id));
            if killed <= 0 && killed_by <= 0 {
                return None;
            }
            let name = if id == 0 { "Player".to_string() } else { translate(&format!("entity.{key}.name")) };
            Some(MobRow { id, name, killed: Some(killed), killed_by: Some(killed_by) })
        })
        .collect()
}

/// The note under the plain Mobs table.
pub const MOBS_NOTE: &str = "Minecraft 1.6.4 counts the mobs you kill and the times you die, not which kind of mob it was.";

/// The sort of a table: the column (0 is the name, the others follow) and the direction; none is the default order (by id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Sort {
    pub column: Option<usize>,
    pub descending: bool,
}

impl Sort {
    /// A click on a column header: the column sorts in its first direction (`first_descending`: the counters most first, the names A to Z),
    /// a second click turns it round, a third goes back to the default order (as vanilla's lists do).
    pub fn click(self, column: usize, first_descending: bool) -> Sort {
        match self.column {
            Some(c) if c == column => {
                if self.descending == first_descending {
                    Sort { column: Some(column), descending: !first_descending }
                } else {
                    Sort::default()
                }
            }
            _ => Sort { column: Some(column), descending: first_descending },
        }
    }
}

/// Orders by a counter: the rows without one last, whatever the direction (as vanilla's), then the larger first when `descending`.
fn cmp_counts(a: Option<i32>, b: Option<i32>, descending: bool) -> std::cmp::Ordering {
    match (a, b) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(a), Some(b)) => {
            if descending {
                b.cmp(&a)
            } else {
                a.cmp(&b)
            }
        }
    }
}

/// Sorts the Items or Blocks table: column 0 is the name, 1 and up the counters. Ties go by item id, so the order is always fully defined.
pub fn sort_items(rows: &mut [ItemRow], sort: Sort) {
    rows.sort_by(|a, b| {
        let primary = match sort.column {
            Some(0) => {
                let o = a.name.to_lowercase().cmp(&b.name.to_lowercase());
                if sort.descending {
                    o.reverse()
                } else {
                    o
                }
            }
            Some(c) if c >= 1 && c <= a.values.len() => cmp_counts(a.values[c - 1], b.values[c - 1], sort.descending),
            _ => std::cmp::Ordering::Equal,
        };
        primary.then(a.item.cmp(&b.item))
    });
}

/// Sorts the Mobs table: column 0 is the name, 1 killed, 2 killed by. Ties go by mob type.
pub fn sort_mobs(rows: &mut [MobRow], sort: Sort) {
    rows.sort_by(|a, b| {
        let primary = match sort.column {
            Some(0) => {
                let o = a.name.to_lowercase().cmp(&b.name.to_lowercase());
                if sort.descending {
                    o.reverse()
                } else {
                    o
                }
            }
            Some(1) => cmp_counts(a.killed, b.killed, sort.descending),
            Some(2) => cmp_counts(a.killed_by, b.killed_by, sort.descending),
            _ => std::cmp::Ordering::Equal,
        };
        primary.then(a.id.cmp(&b.id))
    });
}

/// The row order a Mobs table starts in (`mob_rows` is already in it): kept as a function so a click back to "no sort" restores it.
fn mob_order(row: &MobRow) -> i32 {
    row.id
}

/// `text` cut to fit `max` pixels (`width_of` measures), with "..." where it was cut.
pub fn fit_text(text: &str, max: i32, width_of: &dyn Fn(&str) -> i32) -> String {
    if width_of(text) <= max {
        return text.to_string();
    }
    let mut out: Vec<char> = text.chars().collect();
    while !out.is_empty() {
        out.pop();
        let s: String = out.iter().collect::<String>().trim_end().to_string() + "...";
        if width_of(&s) <= max {
            return s;
        }
    }
    String::new()
}

// ---- layout and scrolling ----------------------------------------------------------------------------------------------------------

/// Where things are on a tab, in GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The table's left edge and width.
    pub left: i32,
    pub width: i32,
    /// The list panel's top and bottom (vanilla's lists: 32 and `height - 64`).
    pub top: i32,
    pub bottom: i32,
    /// The height of the column header (0: none), under `top`, and of one row.
    pub header_h: i32,
    pub row_h: i32,
}

/// The width of a counter column of the Items table and of the Mobs table.
pub const ITEM_COL_W: i32 = 50;
pub const MOB_COL_W: i32 = 76;
/// The width of the scrollbar and the gap between it and the table.
pub const SCROLLBAR_W: i32 = 6;

impl Layout {
    pub fn of(tab: Tab, screen_w: i32, screen_h: i32) -> Layout {
        Self::of_cols(tab, 4, screen_w, screen_h)
    }

    /// The layout of a tab whose table has `cols` counter columns.
    pub fn of_cols(tab: Tab, cols: usize, screen_w: i32, screen_h: i32) -> Layout {
        let (want, header_h, row_h) = match tab {
            Tab::General => (308, 0, 12),
            Tab::Blocks | Tab::Items => (172 + ITEM_COL_W * cols as i32, 22, 20),
            Tab::Mobs => (300, 22, 20),
        };
        let width = want.min(screen_w - 28).max(60);
        let top = 32;
        let bottom = (screen_h - 64).max(top + header_h + row_h);
        Layout { left: (screen_w - width) / 2, width, top, bottom, header_h, row_h }
    }

    /// The top of the scrolling rows and their height.
    pub fn rows_top(&self) -> i32 {
        self.top + self.header_h
    }

    pub fn view_h(&self) -> i32 {
        self.bottom - self.rows_top()
    }

    pub fn scrollbar_x(&self) -> i32 {
        self.left + self.width + 2
    }

    /// The left edge of counter column `k` of `n` (the columns fill the table's right end).
    pub fn col_left(&self, k: usize, n: usize, col_w: i32) -> i32 {
        self.left + self.width - 6 - (n - k) as i32 * col_w
    }

    /// The counter column (0-based) of `n` under `x`, if any.
    pub fn col_at(&self, x: i32, n: usize, col_w: i32) -> Option<usize> {
        (0..n).find(|&k| {
            let l = self.col_left(k, n, col_w);
            x >= l && x < l + col_w
        })
    }
}

/// The largest scroll position: what the rows are taller than the view.
pub fn max_scroll(content_h: i32, view_h: i32) -> f32 {
    (content_h - view_h).max(0) as f32
}

/// The scrollbar's thumb (top, height) in a track of `track_h` from `track_top`, or none when everything fits (as `ListWidget`'s: the
/// thumb is at least 32 and at most `track_h - 8` tall).
pub fn thumb(content_h: i32, view_h: i32, scroll: f32, track_top: i32, track_h: i32) -> Option<(i32, i32)> {
    let max = max_scroll(content_h, view_h);
    if max <= 0.0 || track_h <= 8 {
        return None;
    }
    let h = (track_h * track_h / content_h.max(1)).clamp(32.min(track_h - 8), track_h - 8);
    let y = (scroll / max * (track_h - h) as f32) as i32 + track_top;
    Some((y.max(track_top), h))
}

/// The scroll position for a thumb whose top is at `thumb_y` (the inverse of [`thumb`]).
pub fn scroll_for_thumb(thumb_y: i32, thumb_h: i32, track_top: i32, track_h: i32, max: f32) -> f32 {
    let free = (track_h - thumb_h).max(1) as f32;
    ((thumb_y - track_top) as f32 / free * max).clamp(0.0, max)
}

// ---- the screen ----------------------------------------------------------------------------------------------------------------------

const BUTTON_DONE: i32 = 0;
const BUTTON_GENERAL: i32 = 1;
const BUTTON_ITEMS: i32 = 2;
const BUTTON_MOBS: i32 = 3;
const BUTTON_BLOCKS: i32 = 4;

pub struct ModernStatsScreen {
    base: Base,
    title: String,
    tab: Tab,
    /// The extended statistics (`bp_more_stats`) are in force: four tabs and the new columns.
    extended: bool,
    general: Vec<GeneralRow>,
    blocks: Vec<ItemRow>,
    items: Vec<ItemRow>,
    mobs: Vec<MobRow>,
    block_sort: Sort,
    item_sort: Sort,
    mob_sort: Sort,
    /// The scroll position of each tab ([`Tab::index`]).
    scroll: [f32; 4],
    /// While the thumb is dragged: where on the thumb it was grabbed.
    grab: Option<i32>,
}

impl Default for ModernStatsScreen {
    fn default() -> Self {
        Self::with_tab(Tab::General)
    }
}

impl ModernStatsScreen {
    pub fn with_tab(tab: Tab) -> Self {
        Self {
            base: Base::default(),
            title: "Statistics".into(),
            tab,
            extended: false,
            general: Vec::new(),
            blocks: Vec::new(),
            items: Vec::new(),
            mobs: Vec::new(),
            block_sort: Sort::default(),
            item_sort: Sort::default(),
            mob_sort: Sort::default(),
            scroll: [0.0; 4],
            grab: None,
        }
    }

    /// The tab buttons of the screen, left to right.
    fn tab_buttons(&self) -> &'static [(i32, Tab)] {
        if self.extended {
            &[(BUTTON_GENERAL, Tab::General), (BUTTON_BLOCKS, Tab::Blocks), (BUTTON_ITEMS, Tab::Items), (BUTTON_MOBS, Tab::Mobs)]
        } else {
            &[(BUTTON_GENERAL, Tab::General), (BUTTON_ITEMS, Tab::Items), (BUTTON_MOBS, Tab::Mobs)]
        }
    }

    /// The counter columns of the table on the current tab.
    fn cols(&self) -> &'static [ItemStat] {
        columns(self.tab, self.extended)
    }

    fn layout(&self) -> Layout {
        Layout::of_cols(self.tab, self.cols().len(), self.base.width, self.base.height)
    }

    /// The rows of the Blocks or Items table on the current tab.
    fn table_rows(&self) -> &[ItemRow] {
        if self.tab == Tab::Blocks {
            &self.blocks
        } else {
            &self.items
        }
    }

    fn row_count(&self) -> usize {
        match self.tab {
            Tab::General => self.general.len(),
            Tab::Blocks | Tab::Items => self.table_rows().len(),
            Tab::Mobs => self.mobs.len(),
        }
    }

    /// The rows' height plus what is under them (a little air, the Mobs note, "nothing yet").
    fn content_h(&self, ctx: Option<&Ctx>) -> i32 {
        let l = self.layout();
        let mut h = self.row_count() as i32 * l.row_h + 4;
        if self.tab == Tab::Mobs && !self.extended {
            let lines = ctx.map_or(2, |c| c.font.split(MOBS_NOTE, l.width).len() as i32);
            h += 8 + 10 * lines;
        }
        h
    }

    fn max_scroll(&self, ctx: Option<&Ctx>) -> f32 {
        max_scroll(self.content_h(ctx), self.layout().view_h())
    }

    fn set_scroll(&mut self, ctx: Option<&Ctx>, pos: f32) {
        let max = self.max_scroll(ctx);
        self.scroll[self.tab.index()] = pos.clamp(0.0, max);
    }

    fn scroll_by(&mut self, ctx: Option<&Ctx>, delta: f32) {
        let now = self.scroll[self.tab.index()];
        self.set_scroll(ctx, now + delta);
    }

    fn select_tab(&mut self, tab: Tab) {
        self.tab = if self.extended { tab } else { tab.plain() };
        self.grab = None;
        let current = self.tab;
        for &(id, t) in self.tab_buttons() {
            self.base.button(id).active = t != current;
        }
    }

    /// A press in the header of a table: sorts by that column. True when a column was hit.
    fn header_click(&mut self, x: i32, y: i32) -> bool {
        let l = self.layout();
        if l.header_h == 0 || y < l.top || y >= l.rows_top() || x < l.left || x >= l.left + l.width {
            return false;
        }
        match self.tab {
            Tab::Blocks | Tab::Items => {
                let n = self.cols().len();
                let column = match l.col_at(x, n, ITEM_COL_W) {
                    Some(k) => k + 1,
                    None if x < l.col_left(0, n, ITEM_COL_W) => 0,
                    None => return false,
                };
                if self.tab == Tab::Blocks {
                    self.block_sort = self.block_sort.click(column, column != 0);
                    sort_items(&mut self.blocks, self.block_sort);
                } else {
                    self.item_sort = self.item_sort.click(column, column != 0);
                    sort_items(&mut self.items, self.item_sort);
                }
            }
            Tab::Mobs => {
                let column = match l.col_at(x, 2, MOB_COL_W) {
                    Some(k) => k + 1,
                    None if x < l.col_left(0, 2, MOB_COL_W) => 0,
                    None => return false,
                };
                self.mob_sort = self.mob_sort.click(column, column != 0);
                sort_mobs(&mut self.mobs, self.mob_sort);
                if self.mob_sort.column.is_none() {
                    self.mobs.sort_by_key(mob_order);
                }
            }
            Tab::General => return false,
        }
        crate::sound::click();
        true
    }

    // ---- drawing

    /// The dim dirt of a list panel between `y0` and `y1` (`ListWidget`'s: the texture moves with the scroll).
    fn draw_panel(ctx: &mut Ctx, w: i32, y0: i32, y1: i32, scroll: i32) {
        ctx.bind("textures/gui/options_background.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let f = 32.0f32;
        let t = &mut ctx.tess;
        t.begin();
        t.color_rgb(2105376);
        t.vertex_uv(0.0, y1 as f64, 0.0, 0.0, ((y1 + scroll) as f32 / f) as f64);
        t.vertex_uv(w as f64, y1 as f64, 0.0, (w as f32 / f) as f64, ((y1 + scroll) as f32 / f) as f64);
        t.vertex_uv(w as f64, y0 as f64, 0.0, (w as f32 / f) as f64, ((y0 + scroll) as f32 / f) as f64);
        t.vertex_uv(0.0, y0 as f64, 0.0, 0.0, ((y0 + scroll) as f32 / f) as f64);
        t.end();
    }

    /// `ListWidget.renderHoleBackground`: opaque dirt over what the rows spill outside the panel.
    fn draw_hole(ctx: &mut Ctx, w: i32, top: i32, bottom: i32) {
        ctx.bind("textures/gui/options_background.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let f = 32.0f32;
        let t = &mut ctx.tess;
        t.begin();
        t.color_rgb_alpha(4210752, 255);
        t.vertex_uv(0.0, bottom as f64, 0.0, 0.0, (bottom as f32 / f) as f64);
        t.vertex_uv(w as f64, bottom as f64, 0.0, (w as f32 / f) as f64, (bottom as f32 / f) as f64);
        t.vertex_uv(w as f64, top as f64, 0.0, (w as f32 / f) as f64, (top as f32 / f) as f64);
        t.vertex_uv(0.0, top as f64, 0.0, 0.0, (top as f32 / f) as f64);
        t.end();
    }

    fn draw_scrollbar(&self, ctx: &mut Ctx) {
        let l = self.layout();
        let Some((ty, th)) = thumb(self.content_h(Some(ctx)), l.view_h(), self.scroll[self.tab.index()], l.rows_top(), l.view_h()) else { return };
        let (x0, x1) = (l.scrollbar_x(), l.scrollbar_x() + SCROLLBAR_W);
        gui::fill(&mut ctx.tess, x0, l.rows_top(), x1, l.bottom, 0xFF000000u32 as i32);
        gui::fill(&mut ctx.tess, x0, ty, x1, ty + th, 0xFF808080u32 as i32);
        gui::fill(&mut ctx.tess, x0, ty, x1 - 1, ty + th - 1, 0xFFC0C0C0u32 as i32);
    }

    /// The row stripe and the highlight under the mouse.
    fn draw_row_bg(ctx: &mut Ctx, l: &Layout, y: i32, odd: bool, hovered: bool) {
        if hovered {
            gui::fill(&mut ctx.tess, l.left, y, l.left + l.width, y + l.row_h, 0x30FFFFFFu32 as i32);
        } else if odd {
            gui::fill(&mut ctx.tess, l.left, y, l.left + l.width, y + l.row_h, 0x14FFFFFFu32 as i32);
        }
    }

    fn draw_general(&self, ctx: &mut Ctx, mouse: (i32, i32)) {
        let l = self.layout();
        let scroll = self.scroll[Tab::General.index()] as i32;
        for (i, r) in self.general.iter().enumerate() {
            let y = l.rows_top() + 2 + i as i32 * l.row_h - scroll;
            if y + l.row_h <= l.rows_top() || y >= l.bottom {
                continue;
            }
            let hovered = (l.left..l.left + l.width).contains(&mouse.0) && (y..y + l.row_h).contains(&mouse.1) && (l.rows_top()..l.bottom).contains(&mouse.1);
            Self::draw_row_bg(ctx, &l, y, i % 2 == 1, hovered);
            gui::draw_string(ctx, &r.name, l.left + 4, y + 2, 0xFFFFFF);
            let w = ctx.font.width(&r.value);
            gui::draw_string(ctx, &r.value, l.left + l.width - 4 - w, y + 2, if r.zero { 0x909090 } else { 0xFFFFFF });
        }
    }

    fn draw_count(ctx: &mut Ctx, value: Option<i32>, right: i32, y: i32) {
        let (text, color) = match value {
            Some(v) => (stats::Formatter::Number.format(v), if v == 0 { 0x909090 } else { 0xFFFFFF }),
            None => ("-".to_string(), 0x707070),
        };
        let w = ctx.font.width(&text);
        gui::draw_string(ctx, &text, right - w, y, color);
    }

    /// The Blocks or Items table.
    fn draw_items(&self, ctx: &mut Ctx, mouse: (i32, i32)) {
        let l = self.layout();
        let n = self.cols().len();
        let rows = self.table_rows();
        let scroll = self.scroll[self.tab.index()] as i32;
        let name_max = l.col_left(0, n, ITEM_COL_W) - (l.left + 30) - 2;
        for (i, r) in rows.iter().enumerate() {
            let y = l.rows_top() + 2 + i as i32 * l.row_h - scroll;
            if y + l.row_h <= l.rows_top() || y >= l.bottom {
                continue;
            }
            let hovered = (l.left..l.left + l.width).contains(&mouse.0) && (y..y + l.row_h).contains(&mouse.1) && (l.rows_top()..l.bottom).contains(&mouse.1);
            Self::draw_row_bg(ctx, &l, y, i % 2 == 1, hovered);
            // (the slot and the item, 18 pixels, as vanilla's lists draw them)
            StatsScreen::render_stat_icon(ctx, l.left + 1, y, r.icon);
            let name = fit_text(&r.name, name_max, &|s| ctx.font.width(s));
            gui::draw_string(ctx, &name, l.left + 30, y + 6, 0xFFFFFF);
            for (k, v) in r.values.iter().enumerate() {
                Self::draw_count(ctx, *v, l.col_left(k, n, ITEM_COL_W) + ITEM_COL_W - 4, y + 6);
            }
        }
        if rows.is_empty() {
            gui::draw_centered_string(ctx, "Nothing recorded yet.", l.left + l.width / 2, l.rows_top() + 12, 0xA0A0A0);
        }
    }

    fn draw_mobs(&self, ctx: &mut Ctx, mouse: (i32, i32)) {
        let l = self.layout();
        let scroll = self.scroll[Tab::Mobs.index()] as i32;
        for (i, r) in self.mobs.iter().enumerate() {
            let y = l.rows_top() + 2 + i as i32 * l.row_h - scroll;
            if y + l.row_h <= l.rows_top() || y >= l.bottom {
                continue;
            }
            let hovered = (l.left..l.left + l.width).contains(&mouse.0) && (y..y + l.row_h).contains(&mouse.1) && (l.rows_top()..l.bottom).contains(&mouse.1);
            Self::draw_row_bg(ctx, &l, y, i % 2 == 1, hovered);
            gui::draw_string(ctx, &r.name, l.left + 6, y + 6, 0xFFFFFF);
            Self::draw_count(ctx, r.killed, l.col_left(0, 2, MOB_COL_W) + MOB_COL_W - 6, y + 6);
            Self::draw_count(ctx, r.killed_by, l.col_left(1, 2, MOB_COL_W) + MOB_COL_W - 6, y + 6);
        }
        if self.extended {
            if self.mobs.is_empty() {
                gui::draw_centered_string(ctx, "Nothing recorded yet.", l.left + l.width / 2, l.rows_top() + 12, 0xA0A0A0);
            }
            return;
        }
        let mut y = l.rows_top() + 2 + self.mobs.len() as i32 * l.row_h + 8 - scroll;
        for line in ctx.font.split(MOBS_NOTE, l.width) {
            if y + 10 > l.rows_top() && y < l.bottom {
                gui::draw_string(ctx, &line, l.left + 4, y, 0xA0A0A0);
            }
            y += 10;
        }
    }

    /// The column header of a table (fixed above the rows).
    fn draw_header(&self, ctx: &mut Ctx, mouse: (i32, i32)) {
        let l = self.layout();
        Self::draw_panel(ctx, self.base.width, l.top, l.rows_top(), 0);
        gui::fill(&mut ctx.tess, l.left, l.rows_top() - 1, l.left + l.width, l.rows_top(), 0x60FFFFFFu32 as i32);
        let y = l.top + 2;
        let tables = matches!(self.tab, Tab::Blocks | Tab::Items);
        let (sort, name) = match self.tab {
            Tab::Blocks => (self.block_sort, "Block"),
            Tab::Items => (self.item_sort, "Item"),
            _ => (self.mob_sort, "Mob"),
        };
        let n = if tables { self.cols().len() } else { 2 };
        // the name column
        let hot = |x0: i32, x1: i32| (x0..x1).contains(&mouse.0) && (l.top..l.rows_top()).contains(&mouse.1);
        let name_end = l.col_left(0, n, if tables { ITEM_COL_W } else { MOB_COL_W });
        let name_color = if hot(l.left, name_end) || sort.column == Some(0) { 0xFFFFA0 } else { 0xFFFFFF };
        let label = if tables { 30 } else { 6 };
        gui::draw_string(ctx, name, l.left + label, y + 7, name_color);
        if sort.column == Some(0) {
            let w = ctx.font.width(name);
            StatsScreen::render_slot(ctx, l.left + label + w + 2, y, if sort.descending { 18 } else { 36 }, 0);
        }
        if tables {
            for (k, stat) in self.cols().iter().enumerate() {
                let cl = l.col_left(k, n, ITEM_COL_W);
                let pressed = ctx.mouse_down && hot(cl, cl + ITEM_COL_W);
                let off = i32::from(pressed);
                if let Some(u) = stat.icon_u() {
                    StatsScreen::render_slot(ctx, cl + 3, y, 0, 18);
                    StatsScreen::render_slot(ctx, cl + 3 + off, y + off, u, 18);
                } else if let Some(item) = stat.icon_item() {
                    StatsScreen::render_stat_icon(ctx, cl + 2 + off, y - 1 + off, item);
                }
                if sort.column == Some(k + 1) {
                    StatsScreen::render_slot(ctx, cl + 3 + 19, y, if sort.descending { 18 } else { 36 }, 0);
                }
            }
        } else {
            for (k, label) in ["Killed", "Killed by"].iter().enumerate() {
                let cl = l.col_left(k, 2, MOB_COL_W);
                let w = ctx.font.width(label);
                let color = if hot(cl, cl + MOB_COL_W) || sort.column == Some(k + 1) { 0xFFFFA0 } else { 0xFFFFFF };
                let right = cl + MOB_COL_W - 6;
                gui::draw_string(ctx, label, right - w, y + 7, color);
                if sort.column == Some(k + 1) {
                    StatsScreen::render_slot(ctx, right - w - 19, y, if sort.descending { 18 } else { 36 }, 0);
                }
            }
        }
    }

    /// The tooltip over a counter column's icon.
    fn draw_tooltip(&self, ctx: &mut Ctx, mouse: (i32, i32)) {
        let l = self.layout();
        if !matches!(self.tab, Tab::Blocks | Tab::Items) || !(l.top..l.rows_top()).contains(&mouse.1) {
            return;
        }
        let cols = self.cols();
        let Some(k) = l.col_at(mouse.0, cols.len(), ITEM_COL_W) else { return };
        let text = cols[k].label();
        let (x, y) = (mouse.0 + 12, mouse.1 - 12);
        let w = ctx.font.width(text);
        gui::fill_gradient(&mut ctx.tess, 0.0, x - 3, y - 3, x + w + 3, y + 8 + 3, -1073741824, -1073741824);
        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, text, x, y, -1);
    }
}

impl Screen for ModernStatsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("gui.stats");
        self.extended = mc_core::bp_ext::render::is(mc_backports::Feature::MoreStats);
        let hub: Rc<RefCell<ClientStats>> = ctx.stats.clone();
        let h = hub.borrow();
        let stats = h.store.stats();
        let translate = |k: &str| ctx.lang.translate(k);
        self.general = general_rows(stats, &translate, self.extended);
        let name_of = |item: i32| crate::item_render::hover_name(&mc_core::item::ItemStack::new(item, 1, 0), &ctx.lang).trim().to_string();
        self.blocks = if self.extended { item_rows(stats, &name_of, Tab::Blocks, true) } else { Vec::new() };
        sort_items(&mut self.blocks, self.block_sort);
        self.items = item_rows(stats, &name_of, Tab::Items, self.extended);
        sort_items(&mut self.items, self.item_sort);
        self.mobs = mob_rows(stats, &translate, self.extended);
        sort_mobs(&mut self.mobs, self.mob_sort);
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::sized(BUTTON_DONE, width / 2 + 4, height - 28, 150, 20, &t("gui.done")));
        if self.extended {
            // (four tabs: 76 pixels each, 2 apart)
            for (k, &(id, tab)) in self.tab_buttons().iter().enumerate() {
                let label = match tab {
                    Tab::General => t("stat.generalButton"),
                    Tab::Blocks => t("stat.blocksButton"),
                    Tab::Items => t("stat.itemsButton"),
                    Tab::Mobs => "Mobs".to_string(),
                };
                self.base.buttons.push(Button::sized(id, width / 2 - 155 + k as i32 * 78, height - 52, 76, 20, &label));
            }
        } else {
            self.base.buttons.push(Button::sized(BUTTON_GENERAL, width / 2 - 154, height - 52, 100, 20, &t("stat.generalButton")));
            self.base.buttons.push(Button::sized(BUTTON_ITEMS, width / 2 - 46, height - 52, 100, 20, &t("stat.itemsButton")));
            self.base.buttons.push(Button::sized(BUTTON_MOBS, width / 2 + 62, height - 52, 100, 20, "Mobs"));
        }
        let tab = self.tab;
        self.select_tab(tab);
        self.set_scroll(Some(ctx), self.scroll[self.tab.index()]);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        let mouse = (mouse_x, mouse_y);
        // the wheel (a notch is one row) and a dragged thumb
        let l = self.layout();
        for d in std::mem::take(&mut ctx.wheel) {
            let step = -d.signum();
            if step != 0 && !ctx.options.touchscreen {
                self.scroll_by(Some(ctx), (step * l.row_h) as f32);
            }
        }
        if !ctx.mouse_down {
            self.grab = None;
        }
        let pos = self.scroll[self.tab.index()];
        self.set_scroll(Some(ctx), pos);
        render_background(ctx, w, h);
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::FOG);
        }
        Self::draw_panel(ctx, w, l.top, l.bottom, self.scroll[self.tab.index()] as i32);
        match self.tab {
            Tab::General => self.draw_general(ctx, mouse),
            Tab::Blocks | Tab::Items => self.draw_items(ctx, mouse),
            Tab::Mobs => self.draw_mobs(ctx, mouse),
        }
        unsafe { gl::Disable(gl::DEPTH_TEST) };
        Self::draw_hole(ctx, w, 0, l.rows_top());
        Self::draw_hole(ctx, w, l.bottom, h);
        if l.header_h > 0 {
            self.draw_header(ctx, mouse);
        }
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, l.rows_top(), w, l.rows_top() + 4, 0xFF000000u32 as i32, 0);
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, l.bottom - 4, w, l.bottom, 0, 0xFF000000u32 as i32);
        self.draw_scrollbar(ctx);
        let title = self.title.clone();
        gui::draw_centered_string(ctx, &title, w / 2, 20, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        self.draw_tooltip(ctx, mouse);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        // (the buttons do not overlap: at most one is hit)
        if let Some(id) = self.base.clicked(ctx, mouse_x, mouse_y, button).first().copied() {
            match id {
                BUTTON_DONE => return Action::Back,
                BUTTON_GENERAL => self.select_tab(Tab::General),
                BUTTON_BLOCKS => self.select_tab(Tab::Blocks),
                BUTTON_ITEMS => self.select_tab(Tab::Items),
                BUTTON_MOBS => self.select_tab(Tab::Mobs),
                _ => {}
            }
            let pos = self.scroll[self.tab.index()];
            self.set_scroll(Some(ctx), pos);
            return Action::None;
        }
        if button != 0 {
            return Action::None;
        }
        if self.header_click(mouse_x, mouse_y) {
            return Action::None;
        }
        // the scrollbar: a press on the thumb grabs it, one on the track puts the thumb's middle there
        let l = self.layout();
        if (l.scrollbar_x()..l.scrollbar_x() + SCROLLBAR_W).contains(&mouse_x) && (l.rows_top()..l.bottom).contains(&mouse_y) {
            if let Some((ty, th)) = thumb(self.content_h(Some(ctx)), l.view_h(), self.scroll[self.tab.index()], l.rows_top(), l.view_h()) {
                let grab = if (ty..ty + th).contains(&mouse_y) { mouse_y - ty } else { th / 2 };
                self.grab = Some(grab);
                let max = self.max_scroll(Some(ctx));
                let pos = scroll_for_thumb(mouse_y - grab, th, l.rows_top(), l.view_h(), max);
                self.set_scroll(Some(ctx), pos);
            }
        }
        Action::None
    }

    fn mouse_dragged(&mut self, ctx: &mut Ctx, _mouse_x: i32, mouse_y: i32, _button: i32) {
        let Some(grab) = self.grab else { return };
        let l = self.layout();
        let content = self.content_h(Some(ctx));
        if let Some((_, th)) = thumb(content, l.view_h(), 0.0, l.rows_top(), l.view_h()) {
            let max = self.max_scroll(Some(ctx));
            let pos = scroll_for_thumb(mouse_y - grab, th, l.rows_top(), l.view_h(), max);
            self.set_scroll(Some(ctx), pos);
        }
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
        if button == 0 {
            self.grab = None;
        }
    }

    /// Escape closes the screen (`openScreen(null)`, as vanilla's); the arrow and page keys scroll.
    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        let l = self.layout();
        match key {
            crate::keys::ESCAPE => return Action::Close,
            KEY_UP => self.scroll_by(Some(ctx), -(l.row_h as f32)),
            KEY_DOWN => self.scroll_by(Some(ctx), l.row_h as f32),
            KEY_PAGE_UP => self.scroll_by(Some(ctx), -(l.view_h() as f32)),
            KEY_PAGE_DOWN => self.scroll_by(Some(ctx), l.view_h() as f32),
            crate::keys::HOME => self.set_scroll(Some(ctx), 0.0),
            crate::keys::END => self.set_scroll(Some(ctx), f32::MAX),
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::stats::*;

    fn stats_with(values: &[(i32, i32)]) -> PlayerStats {
        let mut s = PlayerStats::new();
        for (k, v) in values {
            s.increment(*k, *v);
        }
        s
    }

    fn name(item: i32) -> String {
        format!("Item {item}")
    }

    #[test]
    fn the_general_tab_lists_every_general_statistic_in_the_formats_of_the_original() {
        let s = stats_with(&[(CM_WALKED, 123_456), (MINUTES_PLAYED, 72_000), (JUMPS, 12_345), (DAMAGE_DEALT, 245), (CM_SWUM, 80)]);
        let rows = general_rows(&s, &|k| k.to_string(), false);
        assert_eq!(rows.len(), GENERAL.len());
        let by = |key: &str| rows.iter().find(|r| r.name == key).unwrap();
        assert_eq!(by("stat.walkOneCm").value, "1.23 km");
        assert_eq!(by("stat.swimOneCm").value, "0.80 m");
        assert_eq!(by("stat.playOneMinute").value, "1.00 h", "72000 ticks");
        assert_eq!(by("stat.jump").value, "12,345");
        assert_eq!(by("stat.damageDealt").value, "24.50");
        assert!(by("stat.deaths").zero && !by("stat.jump").zero);
        assert_eq!(rows[0].name, "stat.startGame", "the order of Stats.GENERAL");
    }

    #[test]
    fn the_items_table_has_every_item_or_block_with_a_count_in_any_column() {
        let s = stats_with(&[
            (ITEMS_USED_BASE + 276, 3),
            (ITEMS_BROKEN_BASE + 257, 1),
            (ITEMS_CRAFTED_BASE + 258, 4),
            (ITEMS_USED_BASE + 1, 9),
            (BLOCKS_MINED_BASE + 1, 12),
            (BLOCKS_MINED_BASE + 3, 4),
        ]);
        let rows = item_rows(&s, &name, Tab::Items, false);
        assert_eq!(rows.iter().map(|r| r.item).collect::<Vec<_>>(), vec![1, 3, 257, 258, 276], "by id: blocks and items in one table");
        let stone = &rows[0];
        // mined 12, broken: none, crafted: stone is a smelting result, used 9
        assert_eq!(stone.values[0], Some(12));
        assert_eq!(stone.values[1], None, "a block cannot break");
        assert_eq!(stone.values[3], Some(9));
        let pickaxe = rows.iter().find(|r| r.item == 257).unwrap();
        assert_eq!(pickaxe.values, vec![None, Some(1), Some(0), Some(0)], "iron pickaxe: broken once, never used; an item that is no block has no mined column");
        assert_eq!(rows[0].name, "Item 1");
        // nothing counted: no rows
        assert!(item_rows(&PlayerStats::new(), &name, Tab::Items, false).is_empty());
    }

    #[test]
    fn the_columns_are_the_ones_1_6_4_keeps() {
        // no picked-up / dropped per item exist in 1.6.4: four counter columns only
        assert_eq!(ITEM_STATS.map(ItemStat::label), ["Mined", "Broken", "Crafted", "Used"]);
        let rows = mob_rows(&stats_with(&[(MOBS_KILLED, 9), (PLAYERS_KILLED, 1), (DEATHS, 2)]), &|k| k.to_string(), false);
        assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.killed, r.killed_by)).collect::<Vec<_>>(), vec![("All mobs", Some(9), None), ("Players", Some(1), None), ("Anything (deaths)", None, Some(2))]);
    }

    #[test]
    fn clicking_a_header_cycles_first_direction_other_direction_default() {
        let s = Sort::default();
        let s = s.click(3, true);
        assert_eq!(s, Sort { column: Some(3), descending: true });
        let s = s.click(3, true);
        assert_eq!(s, Sort { column: Some(3), descending: false });
        let s = s.click(3, true);
        assert_eq!(s, Sort::default());
        // another column starts over in its own first direction; the name column starts A to Z
        assert_eq!(Sort { column: Some(3), descending: false }.click(0, false), Sort { column: Some(0), descending: false });
        assert_eq!(Sort { column: Some(0), descending: false }.click(0, false), Sort { column: Some(0), descending: true });
        assert_eq!(Sort { column: Some(0), descending: true }.click(0, false), Sort::default());
    }

    fn rows() -> Vec<ItemRow> {
        vec![
            ItemRow { item: 1, icon: 1, name: "Stone".into(), values: vec![Some(50), None, Some(0), Some(10)] },
            ItemRow { item: 4, icon: 4, name: "apple".into(), values: vec![None, None, Some(7), Some(10)] },
            ItemRow { item: 9, icon: 9, name: "Dirt".into(), values: vec![Some(5), None, Some(7), Some(2)] },
            ItemRow { item: 20, icon: 20, name: "Axe".into(), values: vec![None, Some(3), None, Some(40)] },
        ]
    }

    fn ids(rows: &[ItemRow]) -> Vec<i32> {
        rows.iter().map(|r| r.item).collect()
    }

    #[test]
    fn the_items_table_sorts_by_a_column_with_the_missing_counters_last_and_ties_by_id() {
        let mut r = rows();
        sort_items(&mut r, Sort { column: Some(4), descending: true });
        assert_eq!(ids(&r), vec![20, 1, 4, 9], "used, most first; the tie of 10 by id");
        sort_items(&mut r, Sort { column: Some(4), descending: false });
        assert_eq!(ids(&r), vec![9, 1, 4, 20]);
        sort_items(&mut r, Sort { column: Some(1), descending: true });
        assert_eq!(ids(&r), vec![1, 9, 4, 20], "mined: the two without one last, whatever the direction");
        sort_items(&mut r, Sort { column: Some(1), descending: false });
        assert_eq!(ids(&r), vec![9, 1, 4, 20]);
        sort_items(&mut r, Sort { column: Some(0), descending: false });
        assert_eq!(ids(&r), vec![4, 20, 9, 1], "by name, ignoring case: apple, Axe, Dirt, Stone");
    }

    #[test]
    fn the_name_column_ignores_case() {
        let mut r = rows();
        sort_items(&mut r, Sort { column: Some(0), descending: false });
        assert_eq!(r.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["apple", "Axe", "Dirt", "Stone"]);
        sort_items(&mut r, Sort { column: Some(0), descending: true });
        assert_eq!(r.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["Stone", "Dirt", "Axe", "apple"]);
        sort_items(&mut r, Sort::default());
        assert_eq!(ids(&r), vec![1, 4, 9, 20], "no sort: by id");
    }

    #[test]
    fn the_mobs_table_sorts_and_goes_back_to_its_order() {
        let mut r = mob_rows(&stats_with(&[(MOBS_KILLED, 9), (PLAYERS_KILLED, 1), (DEATHS, 2)]), &|k| k.to_string(), false);
        sort_mobs(&mut r, Sort { column: Some(1), descending: false });
        assert_eq!(r.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["Players", "All mobs", "Anything (deaths)"], "killed ascending, none last");
        sort_mobs(&mut r, Sort { column: Some(2), descending: true });
        assert_eq!(r[0].name, "Anything (deaths)");
        r.sort_by_key(mob_order);
        assert_eq!(r.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["All mobs", "Players", "Anything (deaths)"]);
    }

    #[test]
    fn a_long_name_is_cut_with_dots_to_fit() {
        let w = |s: &str| s.chars().count() as i32 * 6;
        assert_eq!(fit_text("Stone", 60, &w), "Stone");
        assert_eq!(fit_text("Enchanted Golden Apple", 60, &w), "Enchant...");
        assert!(w(&fit_text("Enchanted Golden Apple", 60, &w)) <= 60);
        assert_eq!(fit_text("abc", 5, &w), "");
        assert_eq!(fit_text("", 0, &w), "");
    }

    #[test]
    fn the_layout_fits_the_screen_and_the_columns_do_not_overlap() {
        for (w, h) in [(854, 480), (427, 240), (320, 240), (240, 180), (1920, 1080)] {
            for tab in [Tab::General, Tab::Blocks, Tab::Items, Tab::Mobs] {
                let l = Layout::of_cols(tab, 5, w, h);
                assert!(l.left >= 0 && l.scrollbar_x() + SCROLLBAR_W <= w, "{tab:?} {w}x{h}: {l:?}");
                assert!(l.bottom > l.rows_top() && l.view_h() >= l.row_h);
            }
            let l = Layout::of(Tab::Items, w, h);
            let first = l.col_left(0, 4, ITEM_COL_W);
            assert!(first > l.left + 30 || w < 330, "room for the name at {w}: {first}");
            assert_eq!(l.col_left(3, 4, ITEM_COL_W) + ITEM_COL_W, l.left + l.width - 6);
            for k in 0..4 {
                assert_eq!(l.col_at(l.col_left(k, 4, ITEM_COL_W) + 3, 4, ITEM_COL_W), Some(k));
            }
            assert_eq!(l.col_at(l.left, 4, ITEM_COL_W), None);
        }
    }

    #[test]
    fn the_scrollbar_thumb_follows_the_scroll_and_back() {
        // everything fits: no thumb
        assert_eq!(thumb(100, 100, 0.0, 50, 100), None);
        assert_eq!(thumb(50, 100, 0.0, 50, 100), None);
        // content 400 in a view of 100: a 32 pixel thumb (100*100/400 = 25 < 32)
        let (y0, h) = thumb(400, 100, 0.0, 50, 100).unwrap();
        assert_eq!((y0, h), (50, 32));
        let max = max_scroll(400, 100);
        assert_eq!(max, 300.0);
        let (y1, _) = thumb(400, 100, max, 50, 100).unwrap();
        assert_eq!(y1, 50 + 100 - 32, "at the bottom the thumb ends at the track's end");
        for pos in [0.0, 75.0, 150.0, 300.0] {
            let (y, h) = thumb(400, 100, pos, 50, 100).unwrap();
            let back = scroll_for_thumb(y, h, 50, 100, max);
            assert!((back - pos).abs() <= max / (100 - h) as f32, "{pos} -> {y} -> {back}");
        }
        assert_eq!(scroll_for_thumb(-100, 32, 50, 100, max), 0.0);
        assert_eq!(scroll_for_thumb(1000, 32, 50, 100, max), max);
        // a tall list: the thumb is at most the track less 8
        let (_, h) = thumb(101, 100, 0.5, 0, 100).unwrap();
        assert_eq!(h, 92);
    }

    #[test]
    fn scenes_name_the_tabs() {
        assert_eq!(Tab::from_scene("general"), Tab::General);
        assert_eq!(Tab::from_scene("items"), Tab::Items);
        assert_eq!(Tab::from_scene("blocks"), Tab::Blocks);
        assert_eq!(Tab::from_scene("blocks").plain(), Tab::Items, "without the extended statistics the blocks are part of Items");
        assert_eq!(Tab::Mobs.plain(), Tab::Mobs);
        assert_eq!(Tab::from_scene("mobs"), Tab::Mobs);
        assert_eq!(Tab::from_scene("nonsense"), Tab::General);
    }

    // ---- bp_more_stats (the extended screen)

    #[test]
    fn the_extended_columns_are_the_modern_ones() {
        assert_eq!(columns(Tab::Blocks, true).iter().map(|c| c.label()).collect::<Vec<_>>(), ["Mined", "Crafted", "Used", "Picked Up", "Dropped"]);
        assert_eq!(columns(Tab::Items, true).iter().map(|c| c.label()).collect::<Vec<_>>(), ["Broken", "Crafted", "Used", "Picked Up", "Dropped"]);
        assert_eq!(columns(Tab::Items, false), &ITEM_STATS, "off: the 1.6.4 table, Blocks included");
        assert_eq!(columns(Tab::Blocks, false), &ITEM_STATS);
        // the two new columns have no icon in the stats sheet: an item stands for them
        assert!(ItemStat::PickedUp.icon_u().is_none() && ItemStat::PickedUp.icon_item().is_some() && ItemStat::Mined.icon_u().is_some());
    }

    #[test]
    fn the_extended_general_tab_lists_the_modern_counters_after_the_vanilla_ones_in_their_formats() {
        let s = stats_with(&[(bs::OPEN_CHEST, 12_345), (bs::CM_SPRINT, 150_000), (bs::TIME_SINCE_DEATH, 72_000), (bs::DAMAGE_ABSORBED, 25)]);
        let plain = general_rows(&s, &|k| k.to_string(), false);
        assert_eq!(plain.len(), GENERAL.len(), "off: not a row more");
        let rows = general_rows(&s, &|k| k.to_string(), true);
        assert_eq!(rows.len(), GENERAL.len() + bs::CUSTOM.len());
        let by = |name: &str| rows.iter().find(|r| r.name == name).unwrap();
        assert_eq!(by("Chests Opened").value, "12,345");
        assert_eq!(by("Distance Sprinted").value, "1.50 km");
        assert_eq!(by("Time Since Last Death").value, "1.00 h");
        assert_eq!(by("Damage Absorbed").value, "2.50");
        assert!(by("Ender Chests Opened").zero && !by("Chests Opened").zero);
        assert_eq!(rows[GENERAL.len()].name, "Chests Opened", "after the vanilla rows");
    }

    #[test]
    fn the_extended_blocks_tab_counts_mined_for_every_block_and_the_item_columns() {
        let s = stats_with(&[
            (bs::MINED_ANY + 59, 7),
            (bs::MINED_ANY + 2, 3),
            (BLOCKS_MINED_BASE + 3, 4),
            (bs::PICKED_UP + 1, 20),
            (bs::DROPPED + 1, 5),
            (ITEMS_USED_BASE + 1, 9),
            (bs::MINED_ANY + 26, 2),
            (bs::PICKED_UP + 355, 1),
        ]);
        let rows = item_rows(&s, &name, Tab::Blocks, true);
        let ids: Vec<i32> = rows.iter().map(|r| r.item).collect();
        assert_eq!(ids, vec![1, 2, 3, 26, 59], "by block id: stone (picked up), grass, dirt, the bed block, the wheat crop");
        let by = |id: i32| rows.iter().find(|r| r.item == id).unwrap();
        // columns: mined, crafted, used, picked up, dropped
        assert_eq!(by(59).values[0], Some(7), "a crop has no vanilla mined statistic: the extended one counts it");
        assert_eq!(by(2).values[0], Some(3), "grass is mined as grass here, not merged into dirt");
        assert_eq!(by(3).values[0], Some(4), "the vanilla count of an older world still shows");
        assert_eq!(by(1).values, vec![Some(0), Some(0), Some(9), Some(20), Some(5)]);
        assert_eq!((by(26).icon, by(26).values[0]), (355, Some(2)), "the bed block is shown with the bed item");
        assert_eq!(by(26).values[3], Some(1), "and carries the bed item's picked up count");
        assert!(item_rows(&PlayerStats::new(), &name, Tab::Blocks, true).is_empty());
    }

    #[test]
    fn the_extended_items_tab_has_the_items_that_are_no_block_and_sorts_by_the_new_columns() {
        let s = stats_with(&[
            (ITEMS_BROKEN_BASE + 257, 1),
            (bs::PICKED_UP + 257, 2),
            (bs::DROPPED + 264, 11),
            (bs::PICKED_UP + 264, 30),
            (bs::PICKED_UP + 355, 5),
            (bs::PICKED_UP + 1, 6),
        ]);
        let mut rows = item_rows(&s, &name, Tab::Items, true);
        assert_eq!(rows.iter().map(|r| r.item).collect::<Vec<_>>(), vec![257, 264], "stone is a block (Blocks tab), the bed item stands for the bed block");
        assert_eq!(rows[0].values, vec![Some(1), Some(0), Some(0), Some(2), Some(0)], "broken, crafted, used, picked up, dropped");
        sort_items(&mut rows, Sort { column: Some(4), descending: true });
        assert_eq!(rows.iter().map(|r| r.item).collect::<Vec<_>>(), vec![264, 257], "picked up, most first");
        sort_items(&mut rows, Sort { column: Some(5), descending: true });
        assert_eq!(rows[0].item, 264, "dropped, most first");
    }

    #[test]
    fn the_extended_mobs_tab_has_a_row_per_mob_with_a_kill_or_a_death() {
        let tr = |k: &str| k.trim_start_matches("entity.").trim_end_matches(".name").to_string();
        let s = stats_with(&[(bs::KILLED + 50, 3), (bs::KILLED_BY + 50, 1), (bs::KILLED + 90, 9), (bs::KILLED_BY + 51, 2), (bs::KILLED, 1)]);
        let mut rows = mob_rows(&s, &tr, true);
        assert_eq!(
            rows.iter().map(|r| (r.id, r.name.as_str(), r.killed, r.killed_by)).collect::<Vec<_>>(),
            vec![(0, "Player", Some(1), Some(0)), (50, "Creeper", Some(3), Some(1)), (51, "Skeleton", Some(0), Some(2)), (90, "Pig", Some(9), Some(0))]
        );
        sort_mobs(&mut rows, Sort { column: Some(1), descending: true });
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![90, 50, 0, 51]);
        sort_mobs(&mut rows, Sort { column: Some(2), descending: true });
        assert_eq!(rows[0].id, 51, "killed by, most first");
        rows.sort_by_key(mob_order);
        assert_eq!(rows[0].id, 0);
        assert!(mob_rows(&PlayerStats::new(), &tr, true).is_empty());
    }

    #[test]
    fn five_columns_make_the_table_wider_and_still_fit() {
        let (l4, l5) = (Layout::of_cols(Tab::Blocks, 4, 854, 480), Layout::of_cols(Tab::Blocks, 5, 854, 480));
        assert_eq!(l5.width, l4.width + ITEM_COL_W);
        let first = l5.col_left(0, 5, ITEM_COL_W);
        assert!(first - (l5.left + 30) >= 100, "room for the name: {first}");
        for k in 0..5 {
            assert_eq!(l5.col_at(l5.col_left(k, 5, ITEM_COL_W) + 3, 5, ITEM_COL_W), Some(k));
        }
        // a small window: the table shrinks to the screen and the scrollbar stays inside
        let small = Layout::of_cols(Tab::Items, 5, 240, 180);
        assert!(small.left >= 0 && small.scrollbar_x() + SCROLLBAR_W <= 240);
    }
}
