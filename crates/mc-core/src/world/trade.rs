//! Villagers' trades, bug-for-bug: `VillagerEntity.addTradeOffers` (the profession tables with their chances and
//! amounts, `Collections.shuffle`, `TradeOffers.improve`).

use super::*;
use crate::entity::{Entity, LivingBase};
use crate::item::ItemStack;
use crate::math_helper::sqrt_f;
use crate::village::{offers_improve, TradeOffer, VillagerState};
use crate::vox_ext::{happiness as vox_happiness, prof as vox_prof, trades as vox_trades, VoxVillager};
use mc_jvm::JavaRandom;

// item ids (256 + the Item constructor's number) and block ids used by the tables
const WHEAT: i32 = 296;
const WOOL: i32 = 35;
const CHICKEN: i32 = 365;
const COOKED_FISH: i32 = 350;
const BREAD: i32 = 297;
const MELON: i32 = 360;
const APPLE: i32 = 260;
const COOKIE: i32 = 357;
const SHEARS: i32 = 359;
const FLINT_AND_STEEL: i32 = 259;
const COOKED_CHICKEN: i32 = 366;
const ARROW: i32 = 262;
const GRAVEL: i32 = 13;
const EMERALD: i32 = 388;
const FLINT: i32 = 318;
const PAPER: i32 = 339;
const BOOK: i32 = 340;
const WRITTEN_BOOK: i32 = 387;
const BOOKSHELF: i32 = 47;
const GLASS: i32 = 20;
const COMPASS: i32 = 345;
const CLOCK: i32 = 347;
const EYE_OF_ENDER: i32 = 381;
const EXPERIENCE_BOTTLE: i32 = 384;
const REDSTONE: i32 = 331;
const GLOWSTONE: i32 = 89;
const COAL: i32 = 263;
const IRON_INGOT: i32 = 265;
const GOLD_INGOT: i32 = 266;
const DIAMOND: i32 = 264;
const PORKCHOP: i32 = 319;
const BEEF: i32 = 363;
const SADDLE: i32 = 329;
const COOKED_PORKCHOP: i32 = 320;
const COOKED_BEEF: i32 = 364;
const ENDER_PEARL: i32 = 368;
const WHEAT_SEEDS: i32 = 295;
const MELON_SEEDS: i32 = 362;
const PUMPKIN_SEEDS: i32 = 361;
const ROTTEN_FLESH: i32 = 367;

/// `BUY_OFFERS`: the range of the amount a villager wants for an emerald.
fn buy_range(item: i32) -> Option<(i32, i32)> {
    Some(match item {
        COAL => (16, 24),
        IRON_INGOT => (8, 10),
        GOLD_INGOT => (8, 10),
        DIAMOND => (4, 6),
        PAPER => (24, 36),
        BOOK => (11, 13),
        WRITTEN_BOOK => (1, 1),
        ENDER_PEARL => (3, 4),
        EYE_OF_ENDER => (2, 3),
        PORKCHOP => (14, 18),
        BEEF => (14, 18),
        CHICKEN => (14, 18),
        COOKED_FISH => (9, 13),
        WHEAT_SEEDS => (34, 48),
        MELON_SEEDS => (30, 38),
        PUMPKIN_SEEDS => (30, 38),
        WHEAT => (18, 22),
        WOOL => (14, 22),
        ROTTEN_FLESH => (36, 64),
        _ => return None,
    })
}

/// `SELL_OFFERS`: the emeralds an item costs (negative: that many items for one emerald).
fn sell_range(item: i32) -> Option<(i32, i32)> {
    Some(match item {
        FLINT_AND_STEEL => (3, 4),
        SHEARS => (3, 4),
        267 => (7, 11),
        276 => (12, 14),
        258 => (6, 8),
        279 => (9, 12),
        257 => (7, 9),
        278 => (10, 12),
        256 => (4, 6),
        277 => (7, 8),
        292 => (4, 6),
        293 => (7, 8),
        309 => (4, 6),
        313 => (7, 8),
        306 => (4, 6),
        310 => (7, 8),
        307 => (10, 14),
        311 => (16, 19),
        308 => (8, 10),
        312 => (11, 14),
        305 => (5, 7),
        302 => (5, 7),
        303 => (11, 15),
        304 => (9, 11),
        BREAD => (-4, -2),
        MELON => (-8, -4),
        APPLE => (-8, -4),
        COOKIE => (-10, -7),
        GLASS => (-5, -3),
        BOOKSHELF => (3, 4),
        299 => (4, 5),
        301 => (2, 4),
        298 => (2, 4),
        300 => (2, 4),
        SADDLE => (6, 8),
        EXPERIENCE_BOTTLE => (-4, -1),
        REDSTONE => (-4, -1),
        COMPASS => (10, 12),
        CLOCK => (10, 12),
        GLOWSTONE => (-3, -1),
        COOKED_PORKCHOP => (-7, -5),
        COOKED_BEEF => (-7, -5),
        COOKED_CHICKEN => (-8, -6),
        EYE_OF_ENDER => (7, 11),
        ARROW => (-12, -8),
        _ => return None,
    })
}

fn pick_amount(range: Option<(i32, i32)>, random: &JavaRandom) -> i32 {
    match range {
        None => 1,
        Some((a, b)) => {
            if a >= b {
                a
            } else {
                a + random.next_int_bounded(b - a)
            }
        }
    }
}

fn add_buy(offers: &mut Vec<TradeOffer>, item: i32, random: &JavaRandom, chance: f32) {
    if random.next_float() < chance {
        let n = pick_amount(buy_range(item), random);
        offers.push(TradeOffer::new(ItemStack::new(item, n, 0), None, ItemStack::new(EMERALD, 1, 0)));
    }
}

fn add_sell(offers: &mut Vec<TradeOffer>, item: i32, random: &JavaRandom, chance: f32) {
    if random.next_float() < chance {
        let n = pick_amount(sell_range(item), random);
        let (primary, result) = if n < 0 {
            (ItemStack::new(EMERALD, 1, 0), ItemStack::new(item, -n, 0))
        } else {
            (ItemStack::new(EMERALD, n, 0), ItemStack::new(item, 1, 0))
        };
        offers.push(TradeOffer::new(primary, None, result));
    }
}

impl World {
    /// `VillagerEntity.addTradeOffers(count)`.
    pub(super) fn villager_add_trade_offers(&mut self, l: &mut LivingBase, vil: &mut VillagerState, count: i32) {
        // VOX: a villager with a `Vox` state trades its own offers (rolled by `vox_reroll_offers`), never the 1.6.4 tables
        if self.vox_economy_on() && vil.vox.is_some() {
            return;
        }
        vil.trade_offer_size = match &vil.offers {
            Some(o) => sqrt_f(o.len() as f32) * 0.2f32,
            None => 0.0,
        };
        let size = vil.trade_offer_size;
        let chance = |base: f32| -> f32 {
            let v = base + size;
            if v > 0.9f32 {
                0.9f32 - (v - 0.9f32)
            } else {
                v
            }
        };
        let r = &l.random;
        let mut list: Vec<TradeOffer> = Vec::new();
        match vil.profession {
            0 => {
                add_buy(&mut list, WHEAT, r, chance(0.9));
                add_buy(&mut list, WOOL, r, chance(0.5));
                add_buy(&mut list, CHICKEN, r, chance(0.5));
                add_buy(&mut list, COOKED_FISH, r, chance(0.4));
                add_sell(&mut list, BREAD, r, chance(0.9));
                add_sell(&mut list, MELON, r, chance(0.3));
                add_sell(&mut list, APPLE, r, chance(0.3));
                add_sell(&mut list, COOKIE, r, chance(0.3));
                add_sell(&mut list, SHEARS, r, chance(0.3));
                add_sell(&mut list, FLINT_AND_STEEL, r, chance(0.3));
                add_sell(&mut list, COOKED_CHICKEN, r, chance(0.3));
                add_sell(&mut list, ARROW, r, chance(0.5));
                if r.next_float() < chance(0.5) {
                    let n = 4 + r.next_int_bounded(2);
                    list.push(TradeOffer::new(ItemStack::new(GRAVEL, 10, 0), Some(ItemStack::new(EMERALD, 1, 0)), ItemStack::new(FLINT, n, 0)));
                }
            }
            1 => {
                add_buy(&mut list, PAPER, r, chance(0.8));
                add_buy(&mut list, BOOK, r, chance(0.8));
                add_buy(&mut list, WRITTEN_BOOK, r, chance(0.3));
                add_sell(&mut list, BOOKSHELF, r, chance(0.8));
                add_sell(&mut list, GLASS, r, chance(0.2));
                add_sell(&mut list, COMPASS, r, chance(0.2));
                add_sell(&mut list, CLOCK, r, chance(0.2));
                if r.next_float() < chance(0.07) {
                    let all = crate::item::enchantments_all();
                    let e = &all[r.next_int_bounded(all.len() as i32) as usize];
                    let level = crate::math_helper::next_int(r, e.min_level, e.max_level);
                    let mut book = ItemStack::new(crate::item::ENCHANTED_BOOK, 1, 0);
                    crate::item::enchanted_book_add(&mut book, e.id, level);
                    let cost = 2 + r.next_int_bounded(5 + level * 10) + 3 * level;
                    list.push(TradeOffer::new(ItemStack::new(BOOK, 1, 0), Some(ItemStack::new(EMERALD, cost, 0)), book));
                }
            }
            2 => {
                add_sell(&mut list, EYE_OF_ENDER, r, chance(0.3));
                add_sell(&mut list, EXPERIENCE_BOTTLE, r, chance(0.2));
                add_sell(&mut list, REDSTONE, r, chance(0.4));
                add_sell(&mut list, GLOWSTONE, r, chance(0.3));
                for id in [267, 276, 307, 311, 258, 279, 257, 278] {
                    if r.next_float() < chance(0.05) {
                        let cost = 2 + r.next_int_bounded(3);
                        let level = 5 + r.next_int_bounded(15);
                        let mut result = ItemStack::new(id, 1, 0);
                        super::monsters::add_random_enchantment(r, &mut result, level);
                        list.push(TradeOffer::new(ItemStack::new(id, 1, 0), Some(ItemStack::new(EMERALD, cost, 0)), result));
                    }
                }
            }
            3 => {
                add_buy(&mut list, COAL, r, chance(0.7));
                add_buy(&mut list, IRON_INGOT, r, chance(0.5));
                add_buy(&mut list, GOLD_INGOT, r, chance(0.5));
                add_buy(&mut list, DIAMOND, r, chance(0.5));
                for (id, c) in [
                    (267, 0.5f32),
                    (276, 0.5),
                    (258, 0.3),
                    (279, 0.3),
                    (257, 0.5),
                    (278, 0.5),
                    (256, 0.2),
                    (277, 0.2),
                    (292, 0.2),
                    (293, 0.2),
                    (309, 0.2),
                    (313, 0.2),
                    (306, 0.2),
                    (310, 0.2),
                    (307, 0.2),
                    (311, 0.2),
                    (308, 0.2),
                    (312, 0.2),
                    (305, 0.1),
                    (302, 0.1),
                    (303, 0.1),
                    (304, 0.1),
                ] {
                    add_sell(&mut list, id, r, chance(c));
                }
            }
            4 => {
                add_buy(&mut list, COAL, r, chance(0.7));
                add_buy(&mut list, PORKCHOP, r, chance(0.5));
                add_buy(&mut list, BEEF, r, chance(0.5));
                add_sell(&mut list, SADDLE, r, chance(0.1));
                add_sell(&mut list, 299, r, chance(0.3));
                add_sell(&mut list, 301, r, chance(0.3));
                add_sell(&mut list, 298, r, chance(0.3));
                add_sell(&mut list, 300, r, chance(0.3));
                add_sell(&mut list, COOKED_PORKCHOP, r, chance(0.3));
                add_sell(&mut list, COOKED_BEEF, r, chance(0.3));
            }
            _ => {}
        }
        if list.is_empty() {
            add_buy(&mut list, GOLD_INGOT, r, 1.0);
        }
        // Collections.shuffle(list): the static Random
        let rnd = &self.shuffle_random;
        for i in (2..=list.len()).rev() {
            let j = rnd.next_int_bounded(i as i32) as usize;
            list.swap(i - 1, j);
        }
        let offers = vil.offers.get_or_insert_with(Vec::new);
        for offer in list.into_iter().take(count.max(0) as usize) {
            offers_improve(offers, offer);
        }
    }
}

impl World {
    /// The villager `vid` (a copy: put back with `put_villager`).
    ///
    /// The `IMerchant` object lives on when the villager leaves the world (a menu that was open keeps working on it): the object
    /// that left is used then ([`World::entity_or_ghost`]).
    ///
    /// `None` when not even the object that left is kept (a ghost is only dropped for good when [`World::bury`] runs out of room, and
    /// a villager with a customer is never dropped): the callers then do nothing, as the orphaned object's changes cannot be seen.
    fn take_villager(&self, vid: u64) -> Option<crate::entity::PathMob> {
        match self.entity_or_ghost(vid) {
            Some(Entity::PathMob(v)) if v.kind == crate::entity::MobKind::Villager => Some((**v).clone()),
            _ => None,
        }
    }

    fn put_villager(&mut self, vid: u64, v: crate::entity::PathMob) {
        match self.entity_map.entry(vid) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                e.insert(Entity::PathMob(Box::new(v)));
            }
            std::collections::hash_map::Entry::Vacant(_) => {
                self.ghosts.insert(vid, Entity::PathMob(Box::new(v)));
            }
        }
    }

    /// `VillagerEntity.getOffers(player)`: made on first use (`addTradeOffers(1)`).
    pub fn villager_get_offers(&mut self, vid: u64) -> Vec<TradeOffer> {
        let mut v = self.take_villager(vid).expect("the villager of a trade that opens");
        if self.vox_economy_on() && v.vil.vox.is_some() {
            let offers = self.vox_offers_for(vid, &mut v);
            self.put_villager(vid, v);
            return offers;
        }
        if v.vil.offers.is_none() {
            self.villager_add_trade_offers(&mut v.living, &mut v.vil, 1);
        }
        let offers = v.vil.offers.clone().expect("offers exist now");
        self.put_villager(vid, v);
        offers
    }

    /// `VillagerEntity.getCustomer()`.
    pub fn villager_customer(&self, vid: u64) -> Option<u64> {
        match self.entity_or_ghost(vid) {
            Some(Entity::PathMob(v)) => v.vil.customer,
            _ => None,
        }
    }

    /// `VillagerEntity.setCustomer(player)`.
    pub fn villager_set_customer(&mut self, vid: u64, customer: Option<u64>) {
        if let Some(Entity::PathMob(v)) = self.entity_or_ghost_mut(vid) {
            v.vil.customer = customer;
        }
    }

    /// `VillagerEntity.trade(offer)`: the offer is used, the villager says yes, a trade of the last offer's kind levels it
    /// up soon, emeralds paid add to its riches.
    pub fn villager_trade(&mut self, vid: u64, offer: usize) {
        let Some(mut v) = self.take_villager(vid) else { return };
        let name = v.vil.customer.and_then(|c| match self.entity_map.get(&c) {
            Some(Entity::Player(p)) => Some(p.name.clone()),
            _ => None,
        });
        // VOX: the stock of its own offer counts, the profession locks (a smith's iron and diamonds no longer join a village supply: gear is free, alpha 2); trading never
        // levels the villager up (levels come from needs), so the 1.6.4 level-up below is skipped
        let vox_trade = self.vox_economy_on() && v.vil.vox.is_some();
        if vox_trade {
            self.vox_trade_bookkeeping(&mut v, offer, name.as_deref());
        } else {
            let offers = v.vil.offers.as_mut().expect("a trade needs offers");
            offers[offer].uses += 1;
        }
        v.mob.ambient_sound_delay = -v.living.ambient_interval;
        let volume = v.living.sound_volume;
        let pitch = Self::living_sound_pitch(&mut v.living);
        self.living_sound(&v.base, "mob.villager.yes", volume, pitch);
        if !vox_trade {
            let offers = v.vil.offers.as_ref().expect("offers");
            if offers[offer].matches_payment_items(offers.last().expect("an offer")) {
                v.vil.level_up_countdown = 40;
                v.vil.level_up = true;
                v.vil.last_customer = name;
            }
            let primary = &offers[offer].primary;
            if primary.id == EMERALD {
                v.vil.riches += primary.size;
            }
        }
        self.put_villager(vid, v);
    }

    /// `VillagerEntity.updateOffer(item)`: yes (a result) or no, when its sound delay allows.
    pub fn villager_update_offer(&mut self, vid: u64, has_result: bool) {
        let Some(mut v) = self.take_villager(vid) else { return };
        if v.mob.ambient_sound_delay > -v.living.ambient_interval + 20 {
            v.mob.ambient_sound_delay = -v.living.ambient_interval;
            let volume = v.living.sound_volume;
            let pitch = Self::living_sound_pitch(&mut v.living);
            self.living_sound(&v.base, if has_result { "mob.villager.yes" } else { "mob.villager.no" }, volume, pitch);
        }
        self.put_villager(vid, v);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// VOX (the villager overhaul, WP-A): the trade hooks. Every one starts with a check of `World.vox`: with the extension off (or the Economy part
// off) nothing here runs and the 1.6.4 code above is what trades.
// ---------------------------------------------------------------------------------------------------------------------------------------

impl World {
    /// Whether VOX trades: the extension is on and its Economy part is on.
    pub(super) fn vox_economy_on(&self) -> bool {
        self.vox.as_ref().is_some_and(|v| v.cfg.parts.economy)
    }

    /// The VOX record of the village the villager belongs to (`VillagerState.village`, an arena index).
    ///
    fn vox_village_record(&self, village: Option<usize>) -> Option<&crate::vox_ext::VoxVillage> {
        // the same match as `vox_village_at` (the vanilla village's centre against the stored centre within radius + 16), without creating a record
        let a = self.villages.arena.get(village?)?;
        let (c, lim) = (a.center, (a.radius + 16) as i64 * (a.radius + 16) as i64);
        let d2 = |p: (i32, i32, i32)| -> i64 { (p.0 - c.0) as i64 * (p.0 - c.0) as i64 + (p.1 - c.1) as i64 * (p.1 - c.1) as i64 + (p.2 - c.2) as i64 * (p.2 - c.2) as i64 };
        self.vox.as_ref()?.villages.iter().find(|r| d2(r.center) <= lim)
    }

    /// The village happiness (50 for a village with no record yet), the mourning production loss and the festival's extra rare roll, for a re-roll.
    fn vox_village_state(&self, village: Option<usize>) -> (i32, f64, bool) {
        let Some(vw) = self.vox.as_ref() else { return (50, 0.0, false) };
        match self.vox_village_record(village) {
            Some(r) => (r.happiness, vox_happiness::mourning_factor(&r.mourning, self.time, &vw.cfg), r.extra_rare),
            None => (50, 0.0, false),
        }
    }

    /// The price multiplier a player pays at the villager's village: size (the village's population) x happiness, clamped, and +50 % for a
    /// stranger (a player who is neither a member nor a King of the village; a village without a Ledger, and a villager outside any village,
    /// treat everyone as a stranger; round 12/14), less the defender's discount ([`Self::vox_defender_mult`]).
    pub fn vox_player_mult(&self, village: Option<usize>, customer: Option<&str>) -> f64 {
        let Some(vw) = self.vox.as_ref() else { return 1.0 };
        let cfg = &vw.cfg;
        let adults = village.and_then(|i| self.villages.arena.get(i)).map_or(0, |v| v.population_size);
        let rec = self.vox_village_record(village);
        let h = rec.map_or(50, |r| r.happiness);
        let stranger = match (rec, customer) {
            (Some(r), Some(n)) => r.ledger.is_none() || !r.members.iter().chain(r.kings.iter()).any(|m| m.eq_ignore_ascii_case(n)),
            _ => true,
        };
        vox_trades::player_mult(vox_trades::price_mult(adults, h, cfg), stranger, cfg) * self.vox_defender_mult(village, customer)
    }

    /// The discount of a player who helped against a threat at this village (VOX-MOMENTS, `vox_ext::moments::defender_mult`; 1.0 for none).
    fn vox_defender_mult(&self, village: Option<usize>, customer: Option<&str>) -> f64 {
        let (Some(vw), Some(n)) = (self.vox.as_ref(), customer) else { return 1.0 };
        if !vw.cfg.events_moments {
            return 1.0;
        }
        self.vox_village_record(village).map_or(1.0, |r| crate::vox_ext::moments::defender_mult(&r.defenders, n, self.day_time / 24_000))
    }

    /// Alpha 4 (A4-1): the price of every offer of a VOX villager taken apart for its customer, in the order of the offers the menu shows (`None`: the
    /// overhaul is off, or the villager has no trades). The factors multiply to [`Self::vox_player_mult`] and each breakdown adds up to its offer's price.
    pub fn vox_price_breakdown(&self, vid: u64) -> Option<(crate::vox_ext::explain::PriceFactors, Vec<crate::vox_ext::explain::Breakdown>)> {
        use crate::vox_ext::explain::{self, Who};
        let vw = self.vox.as_ref()?;
        let Some(Entity::PathMob(v)) = self.entity_map.get(&vid) else { return None };
        let state = v.vil.vox.as_deref().filter(|s| vox_prof::trades(s.prof))?;
        let customer = v.vil.customer.and_then(|c| match self.entity_map.get(&c) {
            Some(Entity::Player(p)) => Some(p.name.clone()),
            _ => None,
        });
        let village = v.vil.village;
        let adults = village.and_then(|i| self.villages.arena.get(i)).map_or(0, |v| v.population_size);
        let rec = self.vox_village_record(village);
        let who = match (rec, customer.as_deref()) {
            (None, _) => Who::NoVillage,
            (Some(r), _) if r.ledger.is_none() => Who::NoLedger,
            (Some(r), Some(n)) if r.members.iter().chain(r.kings.iter()).any(|m| m.eq_ignore_ascii_case(n)) => Who::Member,
            _ => Who::Stranger,
        };
        // (the defender's discount is its own step of the breakdown, after the personal one; the steps still add up)
        let f = explain::price_factors(adults, rec.map_or(50, |r| r.happiness), who, &vw.cfg).with_defender(self.vox_defender_mult(village, customer.as_deref()));
        let rows = explain::breakdowns(&state.offers, &f);
        Some((f, rows))
    }

    /// Re-rolls the offers of a VOX villager for the current cycle (`floor(world time / 24000 / economy.cycle-days)`), seeded by the world seed,
    /// the villager's UUID and the cycle, with the stock set by the village's happiness and mourning. WP-C's dawn job calls this at the first
    /// dawn of a new cycle and at a level change; `villager_get_offers` calls it for a villager that has none yet.
    pub fn vox_reroll_offers(&self, vid: u64, uuid: (i64, i64), village: Option<usize>, state: &mut VoxVillager) {
        let Some(vw) = self.vox.as_ref() else { return };
        let (h, mourning, extra_rare) = self.vox_village_state(village);
        let cycle = vox_trades::cycle_of(self.time / 24000, &vw.cfg);
        let ctx = vox_trades::RollCtx {
            world_seed: self.source.as_ref().map_or(0, |s| s.seed),
            // (a villager without a UUID of its own, as in tests, rolls by its entity id)
            uuid: if uuid == (0, 0) { (vid as i64, 0) } else { uuid },
            cycle,
            happiness: h,
            mourning,
            extra_rare,
            fishing: crate::bp_ext::fishing::enchants_active(),
            cfg: &vw.cfg,
        };
        state.offers = vox_trades::roll(state.prof, state.level, &ctx);
        state.cycle = cycle;
    }

    /// The offers a VOX villager shows: none without a trade profession (the needs panel only), else its stored offers at the customer's price.
    fn vox_offers_for(&self, vid: u64, v: &mut crate::entity::PathMob) -> Vec<TradeOffer> {
        let Some(vw) = self.vox.as_ref() else { return Vec::new() };
        let customer = v.vil.customer.and_then(|c| match self.entity_map.get(&c) {
            Some(Entity::Player(p)) => Some(p.name.clone()),
            _ => None,
        });
        let village = v.vil.village;
        let uuid = v.base.uuid;
        let Some(state) = v.vil.vox.as_mut().map(std::sync::Arc::make_mut) else { return Vec::new() };
        if !vox_prof::trades(state.prof) {
            return Vec::new();
        }
        if state.offers.is_empty() {
            self.vox_reroll_offers(vid, uuid, village, state);
        }
        let mm = self.vox_player_mult(village, customer.as_deref());
        vox_trades::priced_offers(&state.offers, mm, &vw.cfg)
    }

    /// What a trade does to a VOX villager: the offer's stock is used and the profession locks (plan 1.1). Alpha 2 (user round 17): iron and diamonds a
    /// smith buys are a plain buy; they no longer go into a village supply (`Supply` stays in the save, unused).
    fn vox_trade_bookkeeping(&mut self, v: &mut crate::entity::PathMob, offer: usize, _customer: Option<&str>) {
        if self.vox.is_none() {
            return;
        }
        let Some(state) = v.vil.vox.as_mut().map(std::sync::Arc::make_mut) else { return };
        if state.offers.get(offer).is_none() {
            return;
        }
        state.offers[offer].uses += 1;
        state.locked = true;
        // alpha 5 (A5-6): the trade is the villager's XP (by the offer's tier); at the threshold, with the next level's needs met at the last dawn, the screen's close starts
        // the 40-tick countdown to the level-up (`vox_xp_close`; the vanilla countdown field is free under VOX, its end plays the level-up sparkle)
        let Some(cfg) = self.vox.as_ref().map(|w| w.cfg.clone()) else { return };
        if super::vox::rules::xp_mode(&cfg, state.prof) {
            let gain = crate::vox_ext::work::trade_xp(&cfg, i32::from(state.offers[offer].tier));
            state.xp = super::vox::rules::add_xp(&cfg, state.level, state.xp, gain);
            state.progress = super::vox::rules::xp_as_progress(&cfg, state.level, state.xp);
            let next = state.level + 1;
            let need = super::vox::rules::required_mask(next);
            if state.level < 5 && state.xp >= crate::vox_ext::work::level_xp(&cfg, next) && (state.need_bits as u32) & need == need {
                v.vil.level_up_countdown = 40;
            }
        }
    }
}

#[cfg(test)]
mod vox_tests {
    use super::*;
    use crate::vox_ext::{Prof, VoxConfig, VoxVillage, VoxWorld};
    use std::sync::Arc;

    const VID: u64 = 7300;
    const PLAYER: u64 = 7301;

    fn world(vox: bool) -> World {
        let mut w = World::new(true);
        w.empty_for_missing = true;
        w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
        if vox {
            w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
        }
        w
    }

    fn villager(w: &mut World, prof: Prof, level: i32) {
        let mut m = w.new_villager(0, 1.5, 70.0, 1.5);
        m.base.id = VID;
        let mut s = VoxVillager::fresh(0);
        s.prof = prof;
        s.level = level;
        m.vil.vox = Some(crate::world::vox::share(s));
        w.entity_map.insert(VID, Entity::PathMob(Box::new(m)));
    }

    fn state(w: &World) -> VoxVillager {
        match &w.entity_map[&VID] {
            Entity::PathMob(m) => (**m.vil.vox.as_ref().expect("a Vox state")).clone(),
            _ => panic!("no villager"),
        }
    }

    fn customer(w: &mut World, name: &str) {
        let mut p = w.new_server_player(name, (0, 70, 0), 0, 0);
        p.base.id = PLAYER;
        w.entity_map.insert(PLAYER, Entity::Player(Box::new(p)));
        w.villager_set_customer(VID, Some(PLAYER));
    }

    fn set_village(w: &mut World, vi: usize) {
        match w.entity_map.get_mut(&VID) {
            Some(Entity::PathMob(m)) => m.vil.village = Some(vi),
            _ => unreachable!(),
        }
    }

    #[test]
    fn with_the_extension_off_a_villager_trades_the_1_6_4_tables_whatever_it_carries() {
        let mut w = world(false);
        villager(&mut w, Prof::Farmer, 5);
        let offers = w.villager_get_offers(VID);
        assert!(!offers.is_empty());
        match &w.entity_map[&VID] {
            Entity::PathMob(m) => assert_eq!(m.vil.offers.as_ref().map(|o| o.len()), Some(offers.len()), "the vanilla offers were made"),
            _ => unreachable!(),
        }
        assert!(state(&w).offers.is_empty(), "the Vox state is dormant");
        w.villager_trade(VID, 0);
        match &w.entity_map[&VID] {
            Entity::PathMob(m) => assert_eq!(m.vil.offers.as_ref().expect("offers")[0].uses, 1),
            _ => unreachable!(),
        }
        assert!(!state(&w).locked);
    }

    #[test]
    fn an_unemployed_villager_has_nothing_to_sell() {
        let mut w = world(true);
        villager(&mut w, Prof::Unemployed, 1);
        assert!(w.villager_get_offers(VID).is_empty());
        villager(&mut w, Prof::Nitwit, 1);
        assert!(w.villager_get_offers(VID).is_empty());
        match &w.entity_map[&VID] {
            Entity::PathMob(m) => assert!(m.vil.offers.is_none(), "never the vanilla tables"),
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_vox_villager_rolls_its_offers_once_and_the_stock_counts() {
        let mut w = world(true);
        villager(&mut w, Prof::Farmer, 2);
        let first = w.villager_get_offers(VID);
        assert_eq!(first.len(), 4, "2 per unlocked level");
        let again = w.villager_get_offers(VID);
        let key = |o: &TradeOffer| (o.primary.id, o.primary.size, o.result.id, o.result.size, o.max_uses);
        assert_eq!(first.iter().map(key).collect::<Vec<_>>(), again.iter().map(key).collect::<Vec<_>>(), "the same offers every time it is opened");
        let max = first[0].max_uses;
        for _ in 0..max {
            w.villager_trade(VID, 0);
        }
        let s = state(&w);
        assert_eq!(s.offers[0].uses, max);
        assert!(s.locked, "the first trade locks the profession");
        assert!(w.villager_get_offers(VID)[0].is_disabled(), "sold out");
        match &w.entity_map[&VID] {
            Entity::PathMob(m) => {
                assert!(m.vil.offers.is_none() && !m.vil.level_up && m.vil.level_up_countdown == 0, "trading never levels a VOX villager up");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_stranger_pays_half_again_and_a_member_does_not() {
        let mut w = world(true);
        villager(&mut w, Prof::Librarian, 1);
        // a village of 20 adults at happiness 50 with a Ledger and one member
        let vi = w.villages.new_village();
        w.villages.arena[vi].population_size = 20;
        let rec = VoxVillage { id: vi as i32, happiness: 50, ledger: Some(crate::chunk::BlockPos { x: 0, y: 64, z: 0 }), members: vec!["Alex".into()], ..Default::default() };
        w.vox.as_mut().expect("vox").villages.push(rec);
        set_village(&mut w, vi);
        customer(&mut w, "Alex");
        let member = w.vox_player_mult(Some(vi), Some("Alex"));
        let stranger = w.vox_player_mult(Some(vi), Some("Steve"));
        assert!((member - 1.14).abs() < 1e-9, "{member}");
        assert!((stranger - 1.71).abs() < 1e-9, "{stranger}");
        // a villager's bookshelf (9 E at the first level), when it was drawn, as the member and as the stranger
        let shelf = |o: &TradeOffer| o.result.id == 47;
        let m = w.villager_get_offers(VID);
        if let Some(o) = m.iter().find(|o| shelf(o)) {
            assert_eq!(o.primary.size, 10, "9 x 1.14 = 10.26");
        }
        customer(&mut w, "Steve");
        let s = w.villager_get_offers(VID);
        if let Some(o) = s.iter().find(|o| shelf(o)) {
            assert_eq!(o.primary.size, 15, "9 x 1.71 = 15.39");
        }
        // no Ledger: everybody is a stranger, a village-less villager too
        w.vox.as_mut().expect("vox").villages[0].ledger = None;
        assert!((w.vox_player_mult(Some(vi), Some("Alex")) - 1.71).abs() < 1e-9);
        assert!((w.vox_player_mult(None, Some("Alex")) - 1.5 * vox_trades::price_mult(0, 50, &VoxConfig::default())).abs() < 1e-9);
    }

    #[test]
    fn a_defender_pays_less_for_a_day_or_two_and_the_breakdown_still_adds_up() {
        use crate::vox_ext::moments::Defender;
        let mut w = world(true);
        villager(&mut w, Prof::Librarian, 2);
        let vi = w.villages.new_village();
        w.villages.arena[vi].population_size = 20;
        let rec = VoxVillage { id: vi as i32, happiness: 50, ledger: Some(crate::chunk::BlockPos { x: 0, y: 64, z: 0 }), members: vec!["Alex".into()], ..Default::default() };
        w.vox.as_mut().expect("vox").villages.push(rec);
        set_village(&mut w, vi);
        let plain = (w.vox_player_mult(Some(vi), Some("Alex")), w.vox_player_mult(Some(vi), Some("Steve")));
        w.vox.as_mut().expect("vox").villages[0].defenders = vec![Defender { name: "steve".into(), until_day: 3, pct: 20 }, Defender { name: "Alex".into(), until_day: 3, pct: 6 }];
        w.day_time = 3 * 24_000 + 100;
        assert!((w.vox_player_mult(Some(vi), Some("Steve")) - plain.1 * 0.8).abs() < 1e-9, "a stranger: the fee, then the discount");
        assert!((w.vox_player_mult(Some(vi), Some("Alex")) - plain.0 * 0.94).abs() < 1e-9, "a member too");
        for name in ["Alex", "Steve"] {
            customer(&mut w, name);
            let offers = w.villager_get_offers(VID);
            let (f, rows) = w.vox_price_breakdown(VID).expect("a VOX trader");
            assert!((f.mult() - w.vox_player_mult(Some(vi), Some(name))).abs() < 1e-9);
            assert_eq!(rows.len(), offers.len());
            for b in &rows {
                assert_eq!(b.total_tenths(), b.shown * 10, "{name}: the parts add up to the price");
            }
        }
        // two days later it is over
        w.day_time = 4 * 24_000;
        assert!((w.vox_player_mult(Some(vi), Some("Steve")) - plain.1).abs() < 1e-9);
        // with the moments off nothing is discounted
        w.day_time = 3 * 24_000;
        let mut cfg = VoxConfig::clone(&w.vox.as_ref().expect("vox").cfg);
        cfg.events_moments = false;
        w.vox.as_mut().expect("vox").cfg = std::sync::Arc::new(cfg);
        assert!((w.vox_player_mult(Some(vi), Some("Steve")) - plain.1).abs() < 1e-9);
    }

    #[test]
    fn the_price_breakdown_matches_the_offers_the_menu_shows() {
        let mut w = world(true);
        villager(&mut w, Prof::Librarian, 2);
        let vi = w.villages.new_village();
        w.villages.arena[vi].population_size = 24;
        let rec = VoxVillage { id: vi as i32, happiness: 35, ledger: Some(crate::chunk::BlockPos { x: 0, y: 64, z: 0 }), members: vec!["Alex".into()], ..Default::default() };
        w.vox.as_mut().expect("vox").villages.push(rec);
        set_village(&mut w, vi);
        for (name, member) in [("Alex", true), ("Steve", false)] {
            customer(&mut w, name);
            let offers = w.villager_get_offers(VID);
            let (f, rows) = w.vox_price_breakdown(VID).expect("a VOX trader");
            assert_eq!(rows.len(), offers.len(), "one row per offer");
            assert_eq!(f.who == crate::vox_ext::explain::Who::Member, member);
            assert!((f.mult() - w.vox_player_mult(Some(vi), Some(name))).abs() < 1e-9);
            for (o, b) in offers.iter().zip(&rows) {
                assert_eq!(b.total_tenths(), b.shown * 10, "the parts add up to the price");
                let shown = match b.mode {
                    crate::vox_ext::explain::Mode::Sell => {
                        if o.primary.id == vox_trades::EMERALD { o.primary.size } else { o.primary.size * 9 + o.secondary.as_ref().map_or(0, |s| s.size) }
                    }
                    crate::vox_ext::explain::Mode::Buy => o.primary.size + o.secondary.as_ref().map_or(0, |s| s.size),
                    crate::vox_ext::explain::Mode::Scaled => o.result.size,
                };
                assert_eq!(shown, b.shown, "{name}: the breakdown names the price of the offer");
            }
        }
        // a villager with no trades (or the overhaul off) has no breakdown
        assert!(world(false).vox_price_breakdown(VID).is_none());
    }

    #[test]
    fn a_smiths_iron_buy_is_a_plain_buy_and_leaves_no_supply() {
        let mut w = world(true);
        villager(&mut w, Prof::Armorer, 2);
        let vi = w.villages.new_village();
        w.vox.as_mut().expect("vox").villages.push(VoxVillage { id: vi as i32, happiness: 50, ..Default::default() });
        set_village(&mut w, vi);
        // the L2 armorer buys iron: look for a villager (uuid) that drew that offer
        let mut found = false;
        for n in 0..40i64 {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&VID) {
                m.base.uuid = (n + 1, 5);
                Arc::make_mut(m.vil.vox.as_mut().expect("vox")).offers.clear();
            }
            let offers = w.villager_get_offers(VID);
            if let Some(i) = offers.iter().position(|o| o.primary.id == 265 && o.result.id == 388) {
                let paid = offers[i].primary.size;
                w.villager_trade(VID, i);
                assert!(paid > 0);
                assert_eq!(w.vox.as_ref().expect("vox").villages[0].supply_iron, 0, "no ingots reach a village supply any more");
                found = true;
                break;
            }
        }
        assert!(found, "an iron buy was drawn within 40 villagers");
    }

    #[test]
    fn a_missing_village_record_never_crashes_a_trade() {
        let mut w = world(true);
        villager(&mut w, Prof::Mason, 3);
        // a village index with no arena entry and no record
        set_village(&mut w, 9);
        let offers = w.villager_get_offers(VID);
        assert!(!offers.is_empty());
        w.villager_trade(VID, 0);
        assert_eq!(state(&w).offers[0].uses, 1);
    }

    #[test]
    fn the_village_record_is_found_by_centre_whatever_its_id() {
        let mut w = world(true);
        villager(&mut w, Prof::Librarian, 1);
        let vi = w.villages.new_village();
        w.villages.arena[vi].center = (100, 64, 100);
        w.villages.arena[vi].radius = 32;
        w.villages.arena[vi].population_size = 20;
        // WP-C numbers its records from 1 and matches them by centre: id 7 here is not the arena index
        let rec = VoxVillage { id: 7, happiness: 50, center: (110, 64, 95), radius: 32, ledger: Some(crate::chunk::BlockPos { x: 100, y: 64, z: 100 }), members: vec!["Alex".into()], ..Default::default() };
        w.vox.as_mut().expect("vox").villages.push(rec);
        let member = w.vox_player_mult(Some(vi), Some("Alex"));
        let stranger = w.vox_player_mult(Some(vi), Some("Steve"));
        assert!((member - 1.14).abs() < 1e-9, "a member pays no stranger fee: {member}");
        assert!((stranger - 1.71).abs() < 1e-9, "{stranger}");
        // a village far from every record has none
        w.villages.arena[vi].center = (900, 64, 900);
        assert!((w.vox_player_mult(Some(vi), Some("Alex")) - 1.71).abs() < 1e-9);
    }
}
