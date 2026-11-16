//! VOX trades (plan 1.7 and 1.10, user rounds 4, 10, 12, 14): the price maths, the trade pools per profession and level, and the seeded
//! re-roll. Pure: no world access. The world hooks are in `world/trade.rs`.
//!
//! A [`VoxOffer`] is stored at its BASE price (the emerald price already scaled by the level factor of its tier, the item counts as in the
//! pool); the price multiplier (village size, happiness, the stranger fee) is applied when the offers are shown, by [`priced_offers`], so
//! a reload rolls the same offers and happiness changes prices at once.
//!
//! The stock of the table (plan 1.10 gives "S" only for a few): buys 16 (levels 1-2) / 12 (3+), food and blocks 12, gear and books 3 / 3 / 3 / 2 / 1.
//! These are constants below (not file keys). Round 14: stranger fee after the clamp; prices of 1-3 E scale the item count instead (the balance review).

use super::books;
use super::config::VoxConfig;
use super::happiness;
use super::prof;
use super::types::{Prof, VoxOffer};
use crate::item::ItemStack;
use crate::village::TradeOffer;
use mc_jvm::JavaRandom;

pub const EMERALD: i32 = 388;
pub const EMERALD_BLOCK: i32 = 133;
pub const IRON_INGOT: i32 = 265;
pub const IRON_BLOCK: i32 = 42;
pub const DIAMOND: i32 = 264;
pub const DIAMOND_BLOCK: i32 = 57;
const BOOK: i32 = 340;

/// Stock of a buy offer at tier 1-2 / 3+, and of a sell offer of goods (food, blocks).
const STOCK_BUY_LOW: i32 = 16;
const STOCK_BUY_HIGH: i32 = 12;
const STOCK_GOODS: i32 = 12;
/// The armorer's and weaponsmith's L2 bell: 4 E (A4-7: 36 E for a bell was dearer than the 5-gold recipe the bell replaces).
const BELL_E: i32 = 4;

// ---------------------------------------------------------------------------------------------------------------------------------------
// the price maths
// ---------------------------------------------------------------------------------------------------------------------------------------

/// The offer cycle of a day (`day = world time / 24000`): `floor(day / economy.cycle-days)`.
pub fn cycle_of(day: i64, cfg: &VoxConfig) -> i32 {
    (day.max(0) / cfg.economy_cycle_days.max(1) as i64) as i32
}

/// The village size factor: `1 + min(cap, per x max(0, adults - free))`.
pub fn size_mult(adults: i32, cfg: &VoxConfig) -> f64 {
    1.0 + cfg.size_cap.min(cfg.size_per_adult * (adults - cfg.size_free_adults).max(0) as f64)
}

/// The member price multiplier `m = size x price_happy`, clamped to `price.min ..= price.max`.
pub fn price_mult(adults: i32, happiness: i32, cfg: &VoxConfig) -> f64 {
    (size_mult(adults, cfg) * happiness::price_happy(happiness, cfg)).clamp(cfg.price_min, cfg.price_max)
}

/// The multiplier a player pays: the member's, +`price.stranger-fee` after the clamp for a stranger (a member of no Ledger of this village, or
/// any player in a village without a Ledger).
pub fn player_mult(m: f64, stranger: bool, cfg: &VoxConfig) -> f64 {
    if stranger {
        m * (1.0 + cfg.price_stranger_fee)
    } else {
        m
    }
}

/// The level factor on the emerald price of a sell offer of tier `level`: x1 up to level 3, x1.5 at 4, x2.5 at 5.
pub fn level_factor(level: i32, cfg: &VoxConfig) -> f64 {
    match level {
        ..=3 => 1.0,
        4 => cfg.price_level_factor_4,
        _ => cfg.price_level_factor_5,
    }
}

/// `round(E x m x level factor)` emeralds the player pays (at least 1).
pub fn sell_price(e: i32, m: f64, level: i32, cfg: &VoxConfig) -> i32 {
    ((e as f64 * m * level_factor(level, cfg)).round() as i32).max(1)
}

/// `ceil(n x m)` items the player gives per emerald, at most 64 (one slot).
pub fn buy_count(n: i32, m: f64) -> i32 {
    (((n as f64 * m) - 1e-9).ceil() as i32).clamp(1, 64)
}

/// The same count split over the two payment slots: `(first slot, second slot)`, at most 64 + 64 (sticks and rotten flesh cannot dodge the fee).
pub fn buy_split(n: i32, m: f64) -> (i32, i32) {
    let total = (((n as f64 * m) - 1e-9).ceil() as i32).clamp(1, 128);
    (total.min(64), (total - 64).max(0))
}

/// An emerald price as `(emerald blocks, emeralds)`: up to `price.block-threshold` plain emeralds; above it floor(P / 9) blocks and P mod 9
/// emeralds when the second slot is free, ceil(P / 9) blocks alone when it holds a book or another payment.
pub fn emerald_split(p: i32, second_slot_used: bool, cfg: &VoxConfig) -> (i32, i32) {
    if p <= cfg.price_block_threshold {
        (0, p)
    } else if second_slot_used {
        (((p + 8) / 9).min(64), 0)
    } else {
        ((p / 9).min(64), p % 9)
    }
}

/// The stock of an offer: `max(1, round(S x stock_mult(H) x (1 - mourning)))`.
pub fn stock_for(base: i32, h: i32, mourning: f64, cfg: &VoxConfig) -> i32 {
    ((base as f64 * happiness::stock_mult(h, cfg) * (1.0 - mourning)).round() as i32).max(1)
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the pools
// ---------------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The villager buys: the player gives goods, gets 1 emerald.
    Buy,
    /// The villager sells: the player pays emeralds (and maybe a second payment).
    Sell,
}

/// One row of a pool (plan 1.10).
#[derive(Clone, Debug)]
pub struct Entry {
    pub side: Side,
    /// The goods as `(id, damage)`; one is drawn when there are several (a colour, a potion).
    pub goods: Vec<(i32, i32)>,
    /// Goods per trade: items a buy takes per emerald, items a sell gives.
    pub n: i32,
    /// Sell price in emeralds (a range `lo..=hi`; 0 for buys).
    pub e_lo: i32,
    pub e_hi: i32,
    /// A second payment of a sell `(id, damage, count)`: "1E + 6 fish".
    pub extra: Option<(i32, i32, i32)>,
    /// An enchantment level (`addRandomEnchantment`), 0 for none.
    pub ench: i32,
    /// An enchantment forced on top (id, level).
    pub forced: Option<(i32, i32)>,
    /// > 0 a fixed base stock, 0 the default of the side, -1 the gear stock of the tier (3 / 3 / 3 / 2 / 1).
    pub stock: i32,
    /// Only through the rare roll.
    pub rare: bool,
    /// The listed price is final: no level factor (emerald-block prices, books).
    pub fixed: bool,
}

impl Entry {
    fn new(side: Side, goods: Vec<(i32, i32)>, n: i32, e: i32) -> Self {
        Entry { side, goods, n, e_lo: e, e_hi: e, extra: None, ench: 0, forced: None, stock: 0, rare: false, fixed: false }
    }
    fn range(mut self, hi: i32) -> Self {
        self.e_hi = hi;
        self
    }
    fn extra(mut self, id: i32, dmg: i32, n: i32) -> Self {
        self.extra = Some((id, dmg, n));
        self
    }
    fn ench(mut self, level: i32) -> Self {
        self.ench = level;
        self
    }
    fn forced(mut self, id: i32, level: i32) -> Self {
        self.forced = Some((id, level));
        self
    }
    fn stock(mut self, s: i32) -> Self {
        self.stock = s;
        self
    }
    fn gear(mut self) -> Self {
        self.stock = -1;
        self
    }
    fn rare(mut self) -> Self {
        self.rare = true;
        self
    }
    /// A price listed in emerald blocks (`lo..=hi`), final, gear stock.
    fn blocks(mut self, lo: i32, hi: i32) -> Self {
        self.e_lo = lo * 9;
        self.e_hi = hi * 9;
        self.fixed = true;
        self.stock = if self.stock == 0 { -1 } else { self.stock };
        self
    }
}

fn it(id: i32) -> Vec<(i32, i32)> {
    vec![(id, 0)]
}
fn buy(id: i32, n: i32) -> Entry {
    Entry::new(Side::Buy, it(id), n, 0)
}
fn buy_d(id: i32, dmg: i32, n: i32) -> Entry {
    Entry::new(Side::Buy, vec![(id, dmg)], n, 0)
}
fn buy_any(goods: Vec<(i32, i32)>, n: i32) -> Entry {
    Entry::new(Side::Buy, goods, n, 0)
}
fn sell(id: i32, n: i32, e: i32) -> Entry {
    Entry::new(Side::Sell, it(id), n, e)
}
fn sell_d(id: i32, dmg: i32, n: i32, e: i32) -> Entry {
    Entry::new(Side::Sell, vec![(id, dmg)], n, e)
}
fn sell_any(goods: Vec<(i32, i32)>, n: i32, e: i32) -> Entry {
    Entry::new(Side::Sell, goods, n, e)
}
fn ids(list: &[i32]) -> Vec<(i32, i32)> {
    list.iter().map(|&i| (i, 0)).collect()
}
fn all_dmg(id: i32) -> Vec<(i32, i32)> {
    (0..16).map(|d| (id, d)).collect()
}

mod i {
    pub const WHEAT: i32 = 296;
    pub const POTATO: i32 = 392;
    pub const CARROT: i32 = 391;
    pub const BREAD: i32 = 297;
    pub const PUMPKIN: i32 = 86;
    pub const PUMPKIN_PIE: i32 = 400;
    pub const APPLE: i32 = 260;
    pub const MELON_BLOCK: i32 = 103;
    pub const COOKIE: i32 = 357;
    pub const CAKE: i32 = 354;
    pub const GOLDEN_CARROT: i32 = 396;
    pub const GLISTERING_MELON: i32 = 382;
    pub const GOLDEN_APPLE: i32 = 322;
    pub const STRING: i32 = 287;
    pub const COAL: i32 = 263;
    pub const RAW_FISH: i32 = 349;
    pub const COOKED_FISH: i32 = 350;
    pub const FISHING_ROD: i32 = 346;
    pub const LILY_PAD: i32 = 111;
    pub const DYE: i32 = 351;
    pub const NAME_TAG: i32 = 421;
    pub const WOOL: i32 = 35;
    pub const SHEARS: i32 = 359;
    pub const CARPET: i32 = 171;
    pub const BED: i32 = 355;
    pub const PAINTING: i32 = 321;
    pub const STICK: i32 = 280;
    pub const ARROW: i32 = 262;
    pub const GRAVEL: i32 = 13;
    pub const FLINT: i32 = 318;
    pub const BOW: i32 = 261;
    pub const FEATHER: i32 = 288;
    pub const TRIPWIRE_HOOK: i32 = 131;
    pub const PAPER: i32 = 339;
    pub const BOOKSHELF: i32 = 47;
    pub const GLASS: i32 = 20;
    pub const GLASS_PANE: i32 = 102;
    pub const COMPASS: i32 = 345;
    pub const CLOCK: i32 = 347;
    pub const BOOK_AND_QUILL: i32 = 386;
    pub const EMPTY_MAP: i32 = 395;
    pub const ITEM_FRAME: i32 = 389;
    pub const EYE_OF_ENDER: i32 = 381;
    pub const ROTTEN_FLESH: i32 = 367;
    pub const REDSTONE: i32 = 331;
    pub const GOLD_INGOT: i32 = 266;
    pub const SPIDER_EYE: i32 = 375;
    pub const GLOWSTONE: i32 = 89;
    pub const POTION: i32 = 373;
    pub const GLASS_BOTTLE: i32 = 374;
    pub const ENDER_PEARL: i32 = 368;
    pub const NETHER_WART: i32 = 372;
    pub const XP_BOTTLE: i32 = 384;
    pub const LAVA_BUCKET: i32 = 327;
    pub const BELL: i32 = 216;
    pub const RAW_CHICKEN: i32 = 365;
    pub const RAW_PORK: i32 = 319;
    pub const RAW_BEEF: i32 = 363;
    pub const COOKED_CHICKEN: i32 = 366;
    pub const COOKED_PORK: i32 = 320;
    pub const STEAK: i32 = 364;
    pub const MUSHROOM_STEW: i32 = 282;
    pub const LEATHER: i32 = 334;
    pub const SADDLE: i32 = 329;
    pub const LEAD: i32 = 420;
    pub const CLAY_BALL: i32 = 337;
    pub const BRICK: i32 = 336;
    pub const STONE: i32 = 1;
    pub const STONE_BRICK: i32 = 98;
    pub const MOSSY_COBBLE: i32 = 48;
    pub const CLAY_BLOCK: i32 = 82;
    pub const STAINED_CLAY: i32 = 159;
    pub const QUARTZ: i32 = 406;
    pub const QUARTZ_BLOCK: i32 = 155;
    pub const ICE: i32 = 79;
    pub const MYCELIUM: i32 = 110;
    pub const GLOWSTONE_DUST: i32 = 348;
    pub const OBSIDIAN: i32 = 49;
    pub const END_STONE: i32 = 121;
    pub const GRASS: i32 = 2;
    pub const COBWEB: i32 = 30;
    pub const SPONGE: i32 = 19;
    pub const BONES: i32 = 352;
    pub const GUNPOWDER: i32 = 289;
    pub const SKULL: i32 = 397;
    pub const IRON_SWORD: i32 = 267;
    pub const IRON_AXE: i32 = 258;
    pub const DIAMOND_SWORD: i32 = 276;
    pub const DIAMOND_AXE: i32 = 279;
    pub const DIAMOND_PICK: i32 = 278;
}

/// Potion damage values (1.6.4: 8192 drinkable, 16384 splash, 32 level II, 64 extended; effect ids 1 regeneration, 2 speed, 3 fire resistance,
/// 5 healing).
const POTIONS_I: [i32; 3] = [8197, 8194, 8195];
const POTIONS_II: [i32; 4] = [8229, 8226, 8258, 8259];
const POTIONS_SPLASH: [i32; 3] = [16421, 16418, 16450];
const REGENERATION_II: i32 = 8225;

fn potion(list: &[i32], n: i32, e: i32) -> Entry {
    Entry::new(Side::Sell, list.iter().map(|&d| (i::POTION, d)).collect(), n, e)
}

/// The pool of `prof` at `tier` (1..=5), the rare rows included (`Entry::rare`). The librarian's books are not rows: see [`books`].
pub fn pool(p: Prof, tier: i32) -> Vec<Entry> {
    use i::*;
    let dyes_a: Vec<(i32, i32)> = [1, 2, 11, 12].iter().map(|&d| (DYE, d)).collect();
    let dyes_b: Vec<(i32, i32)> = [5, 6, 10, 14].iter().map(|&d| (DYE, d)).collect();
    match (p, tier) {
        (Prof::Farmer, 1) => vec![buy(WHEAT, 20), buy(POTATO, 26), buy(CARROT, 22), sell(BREAD, 6, 1)],
        (Prof::Farmer, 2) => vec![buy(PUMPKIN, 6), sell(PUMPKIN_PIE, 4, 1), sell(APPLE, 4, 1)],
        (Prof::Farmer, 3) => vec![buy(MELON_BLOCK, 4), sell(COOKIE, 18, 1)],
        (Prof::Farmer, 4) => vec![sell(CAKE, 1, 1), sell(GOLDEN_CARROT, 3, 2)],
        (Prof::Farmer, 5) => vec![sell(GLISTERING_MELON, 3, 4), sell(GOLDEN_APPLE, 1, 12), sell_d(GOLDEN_APPLE, 1, 1, 8).blocks(8, 8).stock(1).rare()],

        (Prof::Fisherman, 1) => vec![buy(STRING, 20), buy(COAL, 10), sell(COOKED_FISH, 6, 1).extra(RAW_FISH, 0, 6)],
        (Prof::Fisherman, 2) => vec![buy(RAW_FISH, 15), sell(FISHING_ROD, 1, 2).gear()],
        (Prof::Fisherman, 3) => vec![sell(LILY_PAD, 4, 3), sell_d(DYE, 0, 4, 1)],
        (Prof::Fisherman, 4) => vec![sell(FISHING_ROD, 1, 12).range(22).ench(15).stock(3)],
        (Prof::Fisherman, 5) => vec![sell(FISHING_ROD, 1, 30).range(50).ench(30).stock(1), sell(NAME_TAG, 1, 20).rare()],

        (Prof::Shepherd, 1) => vec![buy_d(WOOL, 0, 18), sell(SHEARS, 1, 2).gear()],
        (Prof::Shepherd, 2) => vec![buy_any(dyes_a, 12), sell_any(all_dmg(WOOL), 1, 1), sell_any(all_dmg(CARPET), 4, 1)],
        (Prof::Shepherd, 3) => vec![buy_any(dyes_b, 12), sell(BED, 1, 3)],
        (Prof::Shepherd, 4) => vec![sell_any(all_dmg(WOOL), 4, 2)],
        (Prof::Shepherd, 5) => vec![sell(PAINTING, 1, 3), sell_any(all_dmg(WOOL), 16, 12)],

        (Prof::Fletcher, 1) => vec![buy(STICK, 48), sell(ARROW, 16, 1), sell(FLINT, 10, 1).extra(GRAVEL, 0, 10)],
        (Prof::Fletcher, 2) => vec![buy(FLINT, 26), sell(BOW, 1, 2).gear()],
        (Prof::Fletcher, 3) => vec![buy(STRING, 14), sell(ARROW, 32, 3)],
        (Prof::Fletcher, 4) => vec![buy(FEATHER, 24), sell(BOW, 1, 12).range(24).ench(15).gear()],
        (Prof::Fletcher, 5) => vec![buy(TRIPWIRE_HOOK, 8), sell(BOW, 1, 40).range(60).ench(30).gear(), sell(BOW, 1, 40).range(60).ench(30).forced(51, 1).stock(1).rare()],

        (Prof::Librarian, 1) => vec![buy(PAPER, 24), sell(BOOKSHELF, 1, 9)],
        (Prof::Librarian, 2) => vec![buy(BOOK, 4), sell(GLASS, 4, 1)],
        (Prof::Librarian, 3) => vec![buy_d(DYE, 0, 5), sell(COMPASS, 1, 4).gear()],
        (Prof::Librarian, 4) => vec![buy(BOOK_AND_QUILL, 1), sell(CLOCK, 1, 5).gear()],
        (Prof::Librarian, _) => vec![],

        (Prof::Cartographer, 1) => vec![buy(PAPER, 24), sell(EMPTY_MAP, 1, 7)],
        (Prof::Cartographer, 2) => vec![buy(GLASS_PANE, 11), sell(ITEM_FRAME, 2, 4)],
        (Prof::Cartographer, 3) => vec![buy(COMPASS, 1), sell(PAINTING, 2, 3)],
        (Prof::Cartographer, 4) => vec![sell(ITEM_FRAME, 1, 7), sell(EMPTY_MAP, 4, 8)],
        (Prof::Cartographer, 5) => vec![sell(EYE_OF_ENDER, 1, 8).stock(2)],

        (Prof::Cleric, 1) => vec![buy(ROTTEN_FLESH, 32), sell(REDSTONE, 2, 1)],
        (Prof::Cleric, 2) => vec![buy(GOLD_INGOT, 3), sell_d(DYE, 4, 2, 1)],
        (Prof::Cleric, 3) => vec![buy(SPIDER_EYE, 4), sell(GLOWSTONE, 1, 4), potion(&POTIONS_I, 1, 3).gear()],
        (Prof::Cleric, 4) => vec![buy(GLASS_BOTTLE, 9), sell(ENDER_PEARL, 1, 5).gear(), potion(&POTIONS_II, 1, 6).gear()],
        (Prof::Cleric, 5) => vec![buy(NETHER_WART, 22), sell(XP_BOTTLE, 1, 3), potion(&POTIONS_SPLASH, 1, 12).gear(), potion(&[REGENERATION_II], 1, 40).rare().stock(1)],

        (Prof::Armorer, 1) => vec![buy(COAL, 15), sell(306, 1, 5).gear(), sell(307, 1, 9).gear(), sell(308, 1, 7).gear(), sell(309, 1, 4).gear()],
        (Prof::Armorer, 2) => vec![buy(IRON_INGOT, 4), sell(BELL, 1, BELL_E).gear(), sell(304, 1, 3).gear(), sell(305, 1, 1).gear()],
        (Prof::Armorer, 3) => vec![buy(LAVA_BUCKET, 1), buy(DIAMOND, 1), sell(302, 1, 1).gear(), sell(303, 1, 4).gear()],
        (Prof::Armorer, 4) => vec![sell_any(ids(&[306, 307, 308, 309]), 1, 12).range(24).ench(15).gear()],
        (Prof::Armorer, 5) => vec![
            sell_any(ids(&[310, 313]), 1, 0).blocks(4, 7).ench(30).stock(1),
            sell_any(ids(&[311, 312]), 1, 0).blocks(6, 9).ench(30).stock(1),
        ],

        (Prof::Weaponsmith, 1) => vec![buy(COAL, 15), sell(IRON_AXE, 1, 3).gear(), sell(IRON_SWORD, 1, 4).gear()],
        (Prof::Weaponsmith, 2) => vec![buy(IRON_INGOT, 4), sell(BELL, 1, BELL_E).gear()],
        (Prof::Weaponsmith, 3) => vec![buy(FLINT, 24)],
        (Prof::Weaponsmith, 4) => vec![buy(DIAMOND, 1), sell(IRON_SWORD, 1, 10).range(20).ench(15).gear()],
        (Prof::Weaponsmith, 5) => vec![sell(DIAMOND_SWORD, 1, 0).blocks(6, 9).ench(30).stock(1), sell(DIAMOND_AXE, 1, 0).blocks(5, 8).ench(30).stock(1)],

        (Prof::Toolsmith, 1) => vec![buy(COAL, 15), sell_any(ids(&[273, 274, 275, 291]), 1, 1).gear()],
        (Prof::Toolsmith, 2) => vec![buy(IRON_INGOT, 4), sell(257, 1, 4).gear()],
        (Prof::Toolsmith, 3) => vec![buy(FLINT, 30), sell_any(ids(&[256, 257, 258, 292]), 1, 6).range(15).ench(10).gear(), sell(293, 1, 4).gear()],
        (Prof::Toolsmith, 4) => vec![buy(DIAMOND, 1), sell_any(ids(&[DIAMOND_AXE, 277]), 1, 15).range(25).ench(15).gear()],
        (Prof::Toolsmith, 5) => vec![sell(DIAMOND_PICK, 1, 0).blocks(6, 10).ench(30).stock(1)],

        (Prof::Butcher, 1) => vec![buy(RAW_CHICKEN, 14), buy(RAW_PORK, 7), sell(MUSHROOM_STEW, 1, 1)],
        (Prof::Butcher, 2) => vec![buy(COAL, 15), sell(COOKED_CHICKEN, 8, 1), sell(COOKED_PORK, 5, 1)],
        (Prof::Butcher, 3) => vec![buy(RAW_BEEF, 10), sell(STEAK, 6, 1)],
        (Prof::Butcher, 4) => vec![sell(STEAK, 8, 3)],
        (Prof::Butcher, 5) => vec![sell(COOKED_PORK, 12, 2), sell(LEAD, 2, 20).rare()],

        (Prof::Leatherworker, 1) => vec![buy(LEATHER, 6), sell(300, 1, 3).gear(), sell(299, 1, 7).gear()],
        (Prof::Leatherworker, 2) => vec![buy(FLINT, 26), sell(298, 1, 5).gear(), sell(301, 1, 4).gear()],
        (Prof::Leatherworker, 3) => vec![buy(LEATHER, 4), sell(299, 1, 7).gear()],
        (Prof::Leatherworker, 4) => vec![sell(417, 1, 20).gear()],
        (Prof::Leatherworker, 5) => vec![sell(SADDLE, 1, 24).gear(), sell(418, 1, 40).gear(), sell(419, 1, 0).blocks(9, 9).stock(1).rare()],

        (Prof::Mason, 1) => vec![buy(CLAY_BALL, 10), sell(BRICK, 10, 1)],
        (Prof::Mason, 2) => vec![buy(STONE, 20), sell_d(STONE_BRICK, 3, 4, 1), sell(MOSSY_COBBLE, 4, 1)],
        (Prof::Mason, 3) => vec![sell_d(STONE_BRICK, 2, 4, 1), sell_d(STONE_BRICK, 1, 4, 1), sell(CLAY_BLOCK, 2, 1), sell_any(all_dmg(STAINED_CLAY), 4, 1)],
        (Prof::Mason, 4) => vec![buy(QUARTZ, 12), sell(QUARTZ_BLOCK, 4, 2), sell(ICE, 8, 2), sell(MYCELIUM, 4, 3), sell(GLOWSTONE_DUST, 8, 1)],
        (Prof::Mason, 5) => vec![sell(OBSIDIAN, 4, 4), sell(END_STONE, 4, 8), sell(GRASS, 4, 6), sell(COBWEB, 4, 15), sell(SPONGE, 1, 20).rare()],

        (Prof::Guard, 1) => vec![buy(BONES, 16), buy(GUNPOWDER, 12)],
        (Prof::Guard, 2) => vec![sell(BONES, 12, 1)],
        (Prof::Guard, 3) => vec![sell(STRING, 16, 1)],
        (Prof::Guard, 4) => vec![sell(ENDER_PEARL, 1, 3)],
        (Prof::Guard, 5) => vec![sell(GUNPOWDER, 16, 2), sell_d(SKULL, 1, 1, 30).stock(1).rare()],

        _ => vec![],
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the roll
// ---------------------------------------------------------------------------------------------------------------------------------------

/// What the re-roll of one villager needs besides its profession and level.
pub struct RollCtx<'a> {
    pub world_seed: i64,
    pub uuid: (i64, i64),
    pub cycle: i32,
    /// The village happiness (50 when the village has no record).
    pub happiness: i32,
    /// The mourning production loss, 0.0 ..= 0.6 ([`happiness::mourning_factor`]).
    pub mourning: f64,
    /// A festival is remembered (E4): the rare roll is drawn twice ([`happiness::rare_chance_festival`]).
    pub extra_rare: bool,
    /// `bp_fishing_enchants` is on (Luck of the Sea and Lure books).
    pub fishing: bool,
    pub cfg: &'a VoxConfig,
}

fn mix(z: u64) -> u64 {
    let mut z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The seed of a villager's re-roll: `hash(world seed, villager UUID, cycle)`, so a reload rolls the same offers.
pub fn roll_seed(world_seed: i64, uuid: (i64, i64), cycle: i32) -> i64 {
    mix(mix(mix(mix(world_seed as u64 ^ 0x0056_4F58) ^ uuid.0 as u64) ^ uuid.1 as u64) ^ cycle as u32 as u64) as i64
}

fn default_stock(e: &Entry, tier: i32, cfg: &VoxConfig) -> i32 {
    match e.stock {
        s if s > 0 => s,
        0 => match e.side {
            Side::Buy if tier <= 2 => STOCK_BUY_LOW,
            Side::Buy => STOCK_BUY_HIGH,
            Side::Sell => STOCK_GOODS,
        },
        _ => books::book_stock(tier, cfg),
    }
}

fn make_offer(e: &Entry, tier: i32, rng: &JavaRandom, ctx: &RollCtx) -> VoxOffer {
    let cfg = ctx.cfg;
    let (id, dmg) = if e.goods.len() > 1 { e.goods[rng.next_int_bounded(e.goods.len() as i32) as usize] } else { e.goods[0] };
    let max = stock_for(default_stock(e, tier, cfg), ctx.happiness, ctx.mourning, cfg);
    match e.side {
        Side::Buy => VoxOffer { a: ItemStack::new(id, e.n, dmg), b: None, r: ItemStack::new(EMERALD, 1, 0), uses: 0, max, tier: tier as u8 },
        Side::Sell => {
            let price = if e.e_hi > e.e_lo { e.e_lo + rng.next_int_bounded(e.e_hi - e.e_lo + 1) } else { e.e_lo };
            let base = if e.fixed { price.max(1) } else { ((price as f64 * level_factor(tier, cfg)).round() as i32).max(1) };
            let mut r = ItemStack::new(id, e.n, dmg);
            if e.ench > 0 {
                crate::enchant::add_random_enchantment(rng, &mut r, e.ench);
            }
            if let Some((eid, lvl)) = e.forced {
                crate::enchant::add_enchantment(&mut r, eid, lvl);
            }
            let b = e.extra.map(|(xid, xd, xn)| ItemStack::new(xid, xn, xd));
            VoxOffer { a: ItemStack::new(EMERALD, base, 0), b, r, uses: 0, max, tier: tier as u8 }
        }
    }
}

fn book_offer(tier: i32, rng: &JavaRandom, taken: &mut Vec<usize>, ctx: &RollCtx) -> VoxOffer {
    let cfg = ctx.cfg;
    let p = books::pick(rng, tier, happiness::rare_chance_festival(ctx.happiness, ctx.extra_rare, cfg), ctx.fishing, taken, cfg);
    taken.push(p.ench);
    VoxOffer {
        a: ItemStack::new(EMERALD, books::pick_price(&p, cfg), 0),
        b: Some(ItemStack::new(BOOK, 1, 0)),
        r: books::make_book(&p),
        uses: 0,
        max: stock_for(books::book_stock(tier, cfg), ctx.happiness, ctx.mourning, cfg),
        tier: tier as u8,
    }
}

/// Re-rolls the offers of a villager of profession `p` at `level`: `economy.offers-per-level` rows without repeats from the pool of every
/// unlocked tier, plus a rare row with the rare chance from level 4 on; a librarian also gets its book slots (1 / 1 / 1 / 2 / 3). Seeded by
/// [`roll_seed`], so the same villager in the same cycle rolls the same offers. A profession without trades rolls none.
pub fn roll(p: Prof, level: i32, ctx: &RollCtx) -> Vec<VoxOffer> {
    if !prof::trades(p) {
        return Vec::new();
    }
    let cfg = ctx.cfg;
    let rng = JavaRandom::new(roll_seed(ctx.world_seed, ctx.uuid, ctx.cycle));
    let mut out = Vec::new();
    let mut taken = Vec::new();
    for tier in 1..=level.clamp(1, 5) {
        let all = pool(p, tier);
        let (rares, mut normal): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(|e| e.rare);
        // a partial shuffle: the first `k` rows are the draw
        let k = (cfg.economy_offers_per_level.max(1) as usize).min(normal.len());
        for j in 0..k {
            let pick = j + rng.next_int_bounded((normal.len() - j) as i32) as usize;
            normal.swap(j, pick);
            out.push(make_offer(&normal[j], tier, &rng, ctx));
        }
        if !rares.is_empty() && tier >= cfg.books_rare_from_level && rng.next_double() < happiness::rare_chance_festival(ctx.happiness, ctx.extra_rare, cfg) {
            let r = &rares[rng.next_int_bounded(rares.len() as i32) as usize];
            out.push(make_offer(r, tier, &rng, ctx));
        }
        if p == Prof::Librarian {
            for _ in 0..books::book_slots(tier, cfg) {
                out.push(book_offer(tier, &rng, &mut taken, ctx));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// showing the offers
// ---------------------------------------------------------------------------------------------------------------------------------------

/// Whether the stored offer is a villager buy (the player gives goods, gets 1 emerald).
pub fn is_buy(o: &VoxOffer) -> bool {
    o.r.id == EMERALD && o.a.id != EMERALD
}

/// One stored offer at the player's multiplier `mm` ([`player_mult`]) as the trade menu's offer: sells cost `round(E x mm)` emeralds (emerald
/// blocks above the threshold); a sell of 1-3 E with 4 or more items scales the item count instead (`floor(n / mm)`, at least 1); buys take
/// `ceil(n x mm)` items over the two slots. Uses and stock carry over (`max_uses` = the stock).
pub fn priced_offer(o: &VoxOffer, mm: f64, cfg: &VoxConfig) -> TradeOffer {
    let (a, b, r) = if is_buy(o) {
        let (first, second) = buy_split(o.a.size, mm);
        let a = ItemStack { size: first, ..o.a.clone() };
        let b = (second > 0).then(|| ItemStack { size: second, ..o.a.clone() });
        (a, b, o.r.clone())
    } else {
        let e = o.a.size;
        let mut r = o.r.clone();
        let price;
        if e <= 3 && o.r.size >= 4 && o.b.is_none() {
            price = e;
            r.size = (((o.r.size as f64 / mm) + 1e-9).floor() as i32).clamp(1, 64);
        } else {
            price = ((e as f64 * mm).round() as i32).max(1);
        }
        let (blocks, ems) = emerald_split(price, o.b.is_some(), cfg);
        if blocks > 0 {
            let second = if o.b.is_some() { o.b.clone() } else { (ems > 0).then(|| ItemStack::new(EMERALD, ems, 0)) };
            (ItemStack::new(EMERALD_BLOCK, blocks, 0), second, r)
        } else {
            (ItemStack::new(EMERALD, ems.max(1), 0), o.b.clone(), r)
        }
    };
    let mut t = TradeOffer::new(a, b, r);
    t.uses = o.uses;
    t.max_uses = o.max;
    t
}

/// All stored offers at `mm`, in order (the index of an offer is the same in both lists).
pub fn priced_offers(offers: &[VoxOffer], mm: f64, cfg: &VoxConfig) -> Vec<TradeOffer> {
    offers.iter().map(|o| priced_offer(o, mm, cfg)).collect()
}

/// What a trade adds to the village supply: `(iron, diamonds)` from a smith's buy of iron, iron blocks, diamonds or diamond blocks (the
/// payment of `paid`, the priced offer that was used). Others add nothing.
pub fn supply_gain(p: Prof, paid: &TradeOffer) -> (i32, i32) {
    if !matches!(p, Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith) || paid.result.id != EMERALD {
        return (0, 0);
    }
    let count = |id: i32| -> i32 {
        let mut n = 0;
        for s in std::iter::once(&paid.primary).chain(paid.secondary.iter()) {
            if s.id == id {
                n += s.size;
            }
        }
        n
    };
    (count(IRON_INGOT) + 9 * count(IRON_BLOCK), count(DIAMOND) + 9 * count(DIAMOND_BLOCK))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn size_curve_gentle_capped() {
        let c = cfg();
        let v: Vec<f64> = [0, 10, 11, 25, 35, 60].iter().map(|&a| size_mult(a, &c)).collect();
        for (got, want) in v.iter().zip([1.00, 1.00, 1.02, 1.30, 1.50, 1.50]) {
            assert!(close(*got, want), "{got} vs {want}");
        }
    }

    #[test]
    fn price_mult_clamped() {
        let c = cfg();
        assert!(close(price_mult(10, 50, &c), 0.95));
        assert!(close(price_mult(35, 0, &c), 1.65));
        assert!(close(price_mult(10, 100, &c), 0.80));
        // the floor: nothing goes under 0.7
        assert!(price_mult(0, 100, &c) >= 0.7);
    }

    #[test]
    fn sell_price_rounds_and_level_factor() {
        let c = cfg();
        assert_eq!(sell_price(9, 0.95, 1, &c), 9);
        assert_eq!(sell_price(4, 0.95, 5, &c), 10);
        assert_eq!(sell_price(46, 1.14, 5, &c), 131);
        assert_eq!(sell_price(1, 0.7, 1, &c), 1, "never free");
    }

    #[test]
    fn buy_count_ceil_and_cap() {
        assert_eq!(buy_count(20, 0.95), 19);
        assert_eq!(buy_count(20, 1.425), 29);
        assert_eq!(buy_count(48, 1.65), 64);
        // the second slot takes the rest, so sticks cannot dodge the fee
        assert_eq!(buy_split(48, 1.65), (64, 16));
        assert_eq!(buy_split(20, 0.95), (19, 0));
        assert_eq!(buy_split(64, 2.475), (64, 64), "at most two full slots");
    }

    #[test]
    fn stranger_surcharge() {
        let c = cfg();
        // a bookshelf 9E at m 0.95: a stranger pays +50 % after the clamp
        let mm = player_mult(0.95, true, &c);
        assert_eq!(sell_price(9, mm, 1, &c), 13);
        assert_eq!(sell_price(9, player_mult(0.95, false, &c), 1, &c), 9);
        // after the clamp: 35 adults at H 0 is 1.65, the stranger 2.475
        assert!(close(player_mult(price_mult(35, 0, &c), true, &c), 1.65 * 1.5));
    }

    #[test]
    fn emerald_block_split() {
        let c = cfg();
        assert_eq!(emerald_split(131, true, &c), (15, 0));
        assert_eq!(emerald_split(131, false, &c), (14, 5));
        assert_eq!(emerald_split(64, false, &c), (0, 64));
        assert_eq!(emerald_split(5000, false, &c).0, 64, "a stack of blocks at most");
    }

    #[test]
    fn stock_after_happiness_and_mourning() {
        let c = cfg();
        let s = |base, h, mourn| stock_for(base, h, mourn, &c);
        assert_eq!([s(3, 0, 0.0), s(3, 50, 0.0), s(3, 100, 0.0), s(3, 50, 0.3), s(3, 50, 0.6)], [2, 3, 5, 2, 1]);
        assert_eq!(s(1, 0, 0.6), 1, "never 0");
    }

    #[test]
    fn cycle_and_roll_seed() {
        let c = cfg();
        assert_eq!([0, 1, 2, 3].map(|d| cycle_of(d, &c)), [0, 0, 1, 1]);
        assert_eq!(cycle_of(-5, &c), 0);
        let uuid = (0x1234_5678_9ABC_DEF0, 0x0FED_CBA9_8765_4321);
        assert_eq!(roll_seed(99, uuid, 4), roll_seed(99, uuid, 4));
        assert_ne!(roll_seed(99, uuid, 4), roll_seed(99, uuid, 5));
        assert_ne!(roll_seed(99, uuid, 4), roll_seed(98, uuid, 4));
        assert_ne!(roll_seed(99, uuid, 4), roll_seed(99, (uuid.0, uuid.1 + 1), 4));
    }

    fn ctx(c: &VoxConfig, cycle: i32) -> RollCtx<'_> {
        RollCtx { world_seed: 7, uuid: (11, 22), cycle, happiness: 50, mourning: 0.0, extra_rare: false, fishing: false, cfg: c }
    }

    fn key(o: &VoxOffer) -> (i32, i32, i32, i32, i32) {
        (o.a.id, o.a.size, o.r.id, o.r.size, o.max)
    }

    #[test]
    fn a_reload_rolls_the_same_offers_and_a_new_cycle_new_ones() {
        let c = cfg();
        let a: Vec<_> = roll(Prof::Armorer, 4, &ctx(&c, 3)).iter().map(key).collect();
        let b: Vec<_> = roll(Prof::Armorer, 4, &ctx(&c, 3)).iter().map(key).collect();
        assert_eq!(a, b);
        let mut different = false;
        for cyc in 4..12 {
            let n: Vec<_> = roll(Prof::Armorer, 4, &ctx(&c, cyc)).iter().map(key).collect();
            different |= n != a;
        }
        assert!(different);
    }

    #[test]
    fn every_trading_profession_rolls_two_offers_per_level_without_panicking() {
        let c = cfg();
        for p in Prof::ALL {
            for level in 1..=5 {
                for cyc in 0..6 {
                    let offers = roll(p, level, &ctx(&c, cyc));
                    if !prof::trades(p) {
                        assert!(offers.is_empty(), "{p:?}");
                        continue;
                    }
                    assert!(!offers.is_empty(), "{p:?} L{level}");
                    for o in &offers {
                        assert!(o.max >= 1 && o.uses == 0 && (1..=5).contains(&(o.tier as i32)), "{p:?}");
                        assert!(o.a.size >= 1 && o.r.size >= 1 && o.a.id > 0 && o.r.id > 0);
                    }
                    if p != Prof::Librarian {
                        // 2 per unlocked tier at most (+ a rare row), never fewer than 1 per tier that has a pool
                        let tiers_with_pool = (1..=level).filter(|&t| !pool(p, t).iter().all(|e| e.rare)).count();
                        assert!(offers.len() >= tiers_with_pool, "{p:?} L{level}");
                        assert!(offers.len() <= 3 * level as usize, "{p:?} L{level}: {}", offers.len());
                    }
                }
            }
        }
    }

    #[test]
    fn a_librarian_has_book_slots_and_a_master_has_three_books() {
        let c = cfg();
        let books_of = |level| roll(Prof::Librarian, level, &ctx(&c, 1)).into_iter().filter(|o| o.r.id == crate::item::ENCHANTED_BOOK).collect::<Vec<_>>();
        assert_eq!(books_of(1).len(), 1);
        assert_eq!(books_of(3).len(), 3);
        assert_eq!(books_of(4).len(), 5);
        assert_eq!(books_of(5).len(), 8);
        // every book costs a book as the second payment, and its stock follows the tier
        for o in books_of(5) {
            assert_eq!(o.b.as_ref().map(|b| b.id), Some(340));
            assert!(o.a.size >= 8, "a book costs at least 8 base emeralds");
            assert_eq!(o.max, stock_for(books::book_stock(o.tier as i32, &c), 50, 0.0, &c));
        }
    }

    #[test]
    fn happiness_and_mourning_change_the_stock_not_the_offers_list() {
        let c = cfg();
        let happy = RollCtx { happiness: 100, ..ctx(&c, 2) };
        let sad = RollCtx { happiness: 0, mourning: 0.6, ..ctx(&c, 2) };
        let a = roll(Prof::Farmer, 3, &happy);
        let b = roll(Prof::Farmer, 3, &sad);
        assert_eq!(a.len(), b.len());
        let ma: i32 = a.iter().map(|o| o.max).sum();
        let mb: i32 = b.iter().map(|o| o.max).sum();
        assert!(ma > mb, "{ma} vs {mb}");
    }

    #[test]
    fn the_level_factor_scales_a_tier_five_sell_but_not_a_listed_block_price() {
        let c = cfg();
        // the L5 farmer's glistering melon: 4E x 2.5 = 10 base
        let o = (0..60).flat_map(|cyc| roll(Prof::Farmer, 5, &ctx(&c, cyc))).find(|o| o.r.id == 382).expect("a glistering melon offer");
        assert_eq!(o.a.size, 10);
        // the L5 diamond helmet: listed in blocks (4-7), final: 36..=63 base emeralds
        let d = (0..200).flat_map(|cyc| roll(Prof::Armorer, 5, &ctx(&c, cyc))).find(|o| o.r.id == 310 || o.r.id == 313).expect("a diamond piece");
        assert!((36..=63).contains(&d.a.size), "{}", d.a.size);
    }

    fn so(e: i32, n: i32, b: Option<ItemStack>) -> VoxOffer {
        VoxOffer { a: ItemStack::new(EMERALD, e, 0), b, r: ItemStack::new(297, n, 0), uses: 1, max: 5, tier: 1 }
    }

    #[test]
    fn a_priced_sell_uses_blocks_above_the_threshold() {
        let c = cfg();
        let book = Some(ItemStack::new(340, 1, 0));
        let t = priced_offer(&so(120, 1, book.clone()), 1.14, &c);
        // 137 E = 16 blocks (ceil), the book stays in the second slot
        assert_eq!((t.primary.id, t.primary.size), (EMERALD_BLOCK, 16));
        assert_eq!(t.secondary.as_ref().map(|s| s.id), Some(340));
        assert_eq!((t.uses, t.max_uses), (1, 5));
        // a free second slot takes the remainder in emeralds
        let t = priced_offer(&so(120, 1, None), 1.14, &c);
        assert_eq!((t.primary.id, t.primary.size), (EMERALD_BLOCK, 15));
        assert_eq!(t.secondary.as_ref().map(|s| (s.id, s.size)), Some((EMERALD, 2)));
        // small prices stay emeralds
        let t = priced_offer(&so(9, 1, None), 0.95, &c);
        assert_eq!((t.primary.id, t.primary.size), (EMERALD, 9));
    }

    #[test]
    fn a_one_emerald_sell_scales_the_item_count_not_the_price() {
        let c = cfg();
        let t = priced_offer(&so(1, 6, None), 1.14, &c);
        assert_eq!((t.primary.size, t.result.size), (1, 5));
        let t = priced_offer(&so(1, 6, None), 1.5, &c);
        assert_eq!(t.result.size, 4);
        let t = priced_offer(&so(1, 6, None), 0.8, &c);
        assert_eq!(t.result.size, 7);
        let t = priced_offer(&so(1, 16, None), 3.0, &c);
        assert_eq!(t.result.size, 5);
        // a single item (a bed, 3 E) still scales the price
        let t = priced_offer(&so(3, 1, None), 1.5, &c);
        assert_eq!((t.primary.size, t.result.size), (5, 1));
    }

    #[test]
    fn a_priced_buy_gives_one_emerald_and_the_stranger_gives_more_items() {
        let c = cfg();
        let buy_o = VoxOffer { a: ItemStack::new(296, 20, 0), b: None, r: ItemStack::new(EMERALD, 1, 0), uses: 0, max: 16, tier: 1 };
        assert!(is_buy(&buy_o));
        let member = priced_offer(&buy_o, 0.95, &c);
        assert_eq!((member.primary.size, member.result.id, member.result.size), (19, EMERALD, 1));
        let stranger = priced_offer(&buy_o, player_mult(0.95, true, &c), &c);
        assert_eq!(stranger.primary.size, 29);
        assert!(!is_buy(&so(1, 6, None)));
    }

    #[test]
    fn a_smiths_buy_of_iron_and_diamonds_goes_to_the_supply() {
        let c = cfg();
        let iron = VoxOffer { a: ItemStack::new(IRON_INGOT, 4, 0), b: None, r: ItemStack::new(EMERALD, 1, 0), uses: 0, max: 12, tier: 2 };
        let t = priced_offer(&iron, 1.0, &c);
        assert_eq!(supply_gain(Prof::Armorer, &t), (4, 0));
        assert_eq!(supply_gain(Prof::Farmer, &t), (0, 0), "only the smiths' buys count");
        let dia = VoxOffer { a: ItemStack::new(DIAMOND, 1, 0), b: None, r: ItemStack::new(EMERALD, 1, 0), uses: 0, max: 12, tier: 3 };
        assert_eq!(supply_gain(Prof::Toolsmith, &priced_offer(&dia, 1.5, &c)), (0, 2));
        let sold = priced_offer(&so(5, 1, None), 1.0, &c);
        assert_eq!(supply_gain(Prof::Armorer, &sold), (0, 0));
    }

    #[test]
    fn the_pool_prices_match_the_balance_examples() {
        let c = cfg();
        // plan 1.10 balance check with the doubled book price: Sharpness III (30) at m 1.14 = 34 E
        assert_eq!(sell_price(books::book_price(5, 3, false, &c), 1.14, 1, &c), 34);
        assert_eq!(sell_price(books::book_price(4, 3, false, &c), 1.14, 1, &c), 68);
        assert_eq!(sell_price(books::book_price(3, 3, true, &c), 1.14, 1, &c), 274);
        // the L1 farmer bread is 1 E vanilla-like
        let m = price_mult(20, 50, &c);
        assert!(close(m, 1.14));
        let bread = priced_offer(&so(1, 6, None), m, &c);
        assert_eq!(bread.primary.size, 1);
    }
}
