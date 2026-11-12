//! Villagers' trades, bug-for-bug: `VillagerEntity.addTradeOffers` (the profession tables with their chances and
//! amounts, `Collections.shuffle`, `TradeOffers.improve`).

use super::*;
use crate::entity::{Entity, LivingBase};
use crate::item::ItemStack;
use crate::math_helper::sqrt_f;
use crate::village::{offers_improve, TradeOffer, VillagerState};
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
            Some(Entity::PathMob(v)) if v.kind == crate::entity::MobKind::Villager => Some(v.clone()),
            _ => None,
        }
    }

    fn put_villager(&mut self, vid: u64, v: crate::entity::PathMob) {
        match self.entity_map.entry(vid) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                e.insert(Entity::PathMob(v));
            }
            std::collections::hash_map::Entry::Vacant(_) => {
                self.ghosts.insert(vid, Entity::PathMob(v));
            }
        }
    }

    /// `VillagerEntity.getOffers(player)`: made on first use (`addTradeOffers(1)`).
    pub fn villager_get_offers(&mut self, vid: u64) -> Vec<TradeOffer> {
        let mut v = self.take_villager(vid).expect("the villager of a trade that opens");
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
        let offers = v.vil.offers.as_mut().expect("a trade needs offers");
        offers[offer].uses += 1;
        v.mob.ambient_sound_delay = -v.living.ambient_interval;
        let volume = v.living.sound_volume;
        let pitch = Self::living_sound_pitch(&mut v.living);
        self.living_sound(&v.base, "mob.villager.yes", volume, pitch);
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
