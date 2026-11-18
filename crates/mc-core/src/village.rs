//! Villages and villagers' own state, bug-for-bug: `SavedVillageData` (`VillageSet`), `Village`, `VillageDoor`, the
//! trade offers (`TradeOffer`, `TradeOffers`) and the fields `VillagerEntity` keeps.
//!
//! Vanilla villagers, goals and the siege hold references to `Village` and `VillageDoor` objects that outlive their
//! place in the collection (a village emptied of doors leaves the list but its villagers still point at it; a door
//! removed from its village stays in the goal that took it). Both live in arenas here and are named by index.

// `!(a < b)` as vanilla writes it (floats)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::item::ItemStack;
use std::collections::BTreeMap;

/// `VillageDoor`.
#[derive(Clone, Debug)]
pub struct VillageDoor {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub indoors_offset_x: i32,
    pub indoors_offset_z: i32,
    pub last_update_tick: i32,
    pub is_outside_village: bool,
    pub restricted_ticks: i32,
}

impl VillageDoor {
    pub fn new(x: i32, y: i32, z: i32, indoors_offset_x: i32, indoors_offset_z: i32, last_update_tick: i32) -> Self {
        Self { x, y, z, indoors_offset_x, indoors_offset_z, last_update_tick, is_outside_village: false, restricted_ticks: 0 }
    }

    pub fn squared_distance_to(&self, x: i32, y: i32, z: i32) -> i32 {
        let (a, b, c) = (x.wrapping_sub(self.x), y.wrapping_sub(self.y), z.wrapping_sub(self.z));
        a.wrapping_mul(a).wrapping_add(b.wrapping_mul(b)).wrapping_add(c.wrapping_mul(c))
    }

    pub fn squared_distance_to_indoors(&self, x: i32, y: i32, z: i32) -> i32 {
        let a = x.wrapping_sub(self.x).wrapping_sub(self.indoors_offset_x);
        let b = y.wrapping_sub(self.y);
        let c = z.wrapping_sub(self.z).wrapping_sub(self.indoors_offset_z);
        a.wrapping_mul(a).wrapping_add(b.wrapping_mul(b)).wrapping_add(c.wrapping_mul(c))
    }

    pub fn indoors_x(&self) -> i32 {
        self.x + self.indoors_offset_x
    }

    pub fn indoors_y(&self) -> i32 {
        self.y
    }

    pub fn indoors_z(&self) -> i32 {
        self.z + self.indoors_offset_z
    }

    pub fn is_indoors(&self, x: i32, z: i32) -> bool {
        let a = x - self.x;
        let b = z - self.z;
        a.wrapping_mul(self.indoors_offset_x).wrapping_add(b.wrapping_mul(self.indoors_offset_z)) >= 0
    }
}

/// `Vec3i.squaredDistanceTo(x, y, z)`: a float.
pub fn vec3i_squared_distance(p: (i32, i32, i32), x: i32, y: i32, z: i32) -> f32 {
    let a = p.0.wrapping_sub(x) as f32;
    let b = p.1.wrapping_sub(y) as f32;
    let c = p.2.wrapping_sub(z) as f32;
    a * a + b * b + c * c
}

/// `Village`: doors are arena indices into [`VillageSet::doors`].
#[derive(Clone, Debug)]
pub struct Village {
    pub doors: Vec<usize>,
    pub combined: (i32, i32, i32),
    pub center: (i32, i32, i32),
    pub radius: i32,
    pub last_update_tick: i32,
    pub ticks: i32,
    pub population_size: i32,
    pub last_mating_ticks: i32,
    /// `TreeMap<String, Integer>`.
    pub reputations: BTreeMap<String, i32>,
    /// `Village.Attacker`s: the attacker's entity id and `lastUpdateTick`.
    pub attackers: Vec<(u64, i32)>,
    pub golems: i32,
    /// VOX hostile villages (alpha 2, E5; runtime, never saved): a bandit village spawns no iron golems (`World::village_tick`); set by `vox_hostile_*`.
    pub vox_hostile: bool,
}

impl Village {
    pub fn new() -> Self {
        Self {
            doors: Vec::new(),
            combined: (0, 0, 0),
            center: (0, 0, 0),
            radius: 0,
            last_update_tick: 0,
            ticks: 0,
            population_size: 0,
            last_mating_ticks: 0,
            reputations: BTreeMap::new(),
            attackers: Vec::new(),
            golems: 0,
            vox_hostile: false,
        }
    }

    pub fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        vec3i_squared_distance(self.center, x, y, z) < self.radius.wrapping_mul(self.radius) as f32
    }

    pub fn get_reputation(&self, name: &str) -> i32 {
        self.reputations.get(name).copied().unwrap_or(0)
    }

    /// `updateReputation(name, delta)`: clamped to -30 ..= 10.
    pub fn update_reputation(&mut self, name: &str, delta: i32) -> i32 {
        let v = (self.get_reputation(name) + delta).clamp(-30, 10);
        self.reputations.insert(name.to_string(), v);
        v
    }

    pub fn has_bad_reputation(&self, name: &str) -> bool {
        self.get_reputation(name) <= -15
    }

    /// `updateAllReputations(delta)`.
    pub fn update_all_reputations(&mut self, delta: i32) {
        let names: Vec<String> = self.reputations.keys().cloned().collect();
        for n in names {
            self.update_reputation(&n, delta);
        }
    }

    pub fn stop_mating(&mut self) {
        self.last_mating_ticks = self.ticks;
    }

    pub fn can_mate(&self) -> bool {
        self.last_mating_ticks == 0 || self.ticks - self.last_mating_ticks >= 3600
    }
}

impl Default for Village {
    fn default() -> Self {
        Self::new()
    }
}

/// `SavedVillageData` (`World.villages`).
#[derive(Clone, Debug, Default)]
pub struct VillageSet {
    /// Every village ever made; `list` names the live ones in order.
    pub arena: Vec<Village>,
    pub doors: Vec<VillageDoor>,
    pub list: Vec<usize>,
    pub pending_updates: Vec<(i32, i32, i32)>,
    pub pending_doors: Vec<usize>,
    pub ticks: i32,
    /// `markDirty()` was called since the last save.
    pub dirty: bool,
}

impl VillageSet {
    pub fn mark_for_update(&mut self, x: i32, y: i32, z: i32) {
        if self.pending_updates.len() <= 64 && !self.pending_updates.contains(&(x, y, z)) {
            self.pending_updates.push((x, y, z));
        }
    }

    /// `getNearestVillage(x, y, z, range)`.
    pub fn nearest_village(&self, x: i32, y: i32, z: i32, range: i32) -> Option<usize> {
        let mut best = None;
        let mut best_d = f32::MAX;
        for &v in &self.list {
            let village = &self.arena[v];
            let d = vec3i_squared_distance(village.center, x, y, z);
            if !(d >= best_d) {
                let r = range.wrapping_add(village.radius) as f32;
                if !(d > r * r) {
                    best = Some(v);
                    best_d = d;
                }
            }
        }
        best
    }

    /// `Village.getNearestDoor`: the first door with the smallest squared distance.
    pub fn nearest_door(&self, v: usize, x: i32, y: i32, z: i32) -> Option<usize> {
        let mut best = None;
        let mut best_d = i32::MAX;
        for &d in &self.arena[v].doors {
            let sq = self.doors[d].squared_distance_to(x, y, z);
            if sq < best_d {
                best = Some(d);
                best_d = sq;
            }
        }
        best
    }

    /// `Village.getNearestTickingDoor`.
    pub fn nearest_ticking_door(&self, v: usize, x: i32, y: i32, z: i32) -> Option<usize> {
        let mut best = None;
        let mut best_d = i32::MAX;
        for &d in &self.arena[v].doors {
            let door = &self.doors[d];
            let mut sq = door.squared_distance_to(x, y, z);
            if sq > 256 {
                sq = sq.wrapping_mul(1000);
            } else {
                sq = door.restricted_ticks;
            }
            if sq < best_d {
                best = Some(d);
                best_d = sq;
            }
        }
        best
    }

    /// `Village.getDoor(x, y, z)`.
    pub fn village_door(&self, v: usize, x: i32, y: i32, z: i32) -> Option<usize> {
        let village = &self.arena[v];
        if vec3i_squared_distance(village.center, x, y, z) > village.radius.wrapping_mul(village.radius) as f32 {
            return None;
        }
        village.doors.iter().copied().find(|&d| {
            let door = &self.doors[d];
            door.x == x && door.z == z && (door.y - y).abs() <= 1
        })
    }

    /// `Village.addDoor(door)`.
    pub fn village_add_door(&mut self, v: usize, d: usize) {
        let (x, y, z, t) = {
            let door = &self.doors[d];
            (door.x, door.y, door.z, door.last_update_tick)
        };
        let village = &mut self.arena[v];
        village.doors.push(d);
        village.combined.0 = village.combined.0.wrapping_add(x);
        village.combined.1 = village.combined.1.wrapping_add(y);
        village.combined.2 = village.combined.2.wrapping_add(z);
        self.update_center_and_radius(v);
        self.arena[v].last_update_tick = t;
    }

    /// `Village.updateCenterAndRadius`.
    pub fn update_center_and_radius(&mut self, v: usize) {
        let n = self.arena[v].doors.len() as i32;
        if n == 0 {
            self.arena[v].center = (0, 0, 0);
            self.arena[v].radius = 0;
        } else {
            let c = self.arena[v].combined;
            let center = (c.0 / n, c.1 / n, c.2 / n);
            self.arena[v].center = center;
            let mut m = 0;
            for &d in &self.arena[v].doors {
                m = m.max(self.doors[d].squared_distance_to(center.0, center.1, center.2));
            }
            // (int) Math.sqrt(m) + 1
            self.arena[v].radius = 32.max((m as f64).sqrt() as i32 + 1);
        }
    }

    /// `SavedVillageData.getDoor(x, y, z)`: the pending doors first, then each village's.
    pub fn find_door(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        for &d in &self.pending_doors {
            let door = &self.doors[d];
            if door.x == x && door.z == z && (door.y - y).abs() <= 1 {
                return Some(d);
            }
        }
        for &v in &self.list {
            if let Some(d) = self.village_door(v, x, y, z) {
                return Some(d);
            }
        }
        None
    }

    /// `Village.getNearestPlayer`'s helper: the iron golem search positions are in the world code.
    pub fn new_village(&mut self) -> usize {
        self.arena.push(Village::new());
        self.arena.len() - 1
    }

    pub fn new_door(&mut self, d: VillageDoor) -> usize {
        self.doors.push(d);
        self.doors.len() - 1
    }
}

impl VillageSet {
    /// `SavedVillageData.writeNbt(nbt)`: `{Tick, Villages: [{PopSize, Radius, Golems, Stable, Tick, MTick, CX, CY, CZ, ACX,
    /// ACY, ACZ, Doors: [{X, Y, Z, IDX, IDZ, TS}], Players: [{Name, S}]}]}`.
    pub fn to_nbt(&self) -> crate::nbt::NbtCompound {
        use crate::nbt::{Nbt, NbtCompound, NbtList};
        let mut root = NbtCompound::new();
        root.put("Tick", Nbt::Int(self.ticks));
        let mut villages = NbtList::new();
        for &v in &self.list {
            let village = &self.arena[v];
            let mut c = NbtCompound::new();
            c.put("PopSize", Nbt::Int(village.population_size));
            c.put("Radius", Nbt::Int(village.radius));
            c.put("Golems", Nbt::Int(village.golems));
            c.put("Stable", Nbt::Int(village.last_update_tick));
            c.put("Tick", Nbt::Int(village.ticks));
            c.put("MTick", Nbt::Int(village.last_mating_ticks));
            c.put("CX", Nbt::Int(village.center.0));
            c.put("CY", Nbt::Int(village.center.1));
            c.put("CZ", Nbt::Int(village.center.2));
            c.put("ACX", Nbt::Int(village.combined.0));
            c.put("ACY", Nbt::Int(village.combined.1));
            c.put("ACZ", Nbt::Int(village.combined.2));
            let mut doors = NbtList::new();
            for &d in &village.doors {
                let door = &self.doors[d];
                let mut dc = NbtCompound::new();
                dc.put("X", Nbt::Int(door.x));
                dc.put("Y", Nbt::Int(door.y));
                dc.put("Z", Nbt::Int(door.z));
                dc.put("IDX", Nbt::Int(door.indoors_offset_x));
                dc.put("IDZ", Nbt::Int(door.indoors_offset_z));
                dc.put("TS", Nbt::Int(door.last_update_tick));
                doors.add(Nbt::Compound(dc));
            }
            c.put("Doors", Nbt::List(doors));
            let mut players = NbtList::new();
            for (name, score) in &village.reputations {
                let mut pc = NbtCompound::new();
                pc.put("Name", Nbt::String(mc_jvm::JString::from(name.as_str())));
                pc.put("S", Nbt::Int(*score));
                players.add(Nbt::Compound(pc));
            }
            c.put("Players", Nbt::List(players));
            villages.add(Nbt::Compound(c));
        }
        root.put("Villages", Nbt::List(villages));
        root
    }

    /// `SavedVillageData.readNbt(nbt)` (a missing number is 0, a missing list empty).
    pub fn from_nbt(n: &crate::nbt::NbtCompound) -> Self {
        let mut set = VillageSet { ticks: n.get_int("Tick").unwrap_or(0), ..Default::default() };
        let int = |c: &crate::nbt::NbtCompound, k: &str| c.get_int(k).unwrap_or(0);
        if let Some(list) = n.get_list("Villages") {
            for e in &list.elements {
                let crate::nbt::Nbt::Compound(c) = e else { continue };
                let mut v = Village::new();
                v.population_size = int(c, "PopSize");
                v.radius = int(c, "Radius");
                v.golems = int(c, "Golems");
                v.last_update_tick = int(c, "Stable");
                v.ticks = int(c, "Tick");
                v.last_mating_ticks = int(c, "MTick");
                v.center = (int(c, "CX"), int(c, "CY"), int(c, "CZ"));
                v.combined = (int(c, "ACX"), int(c, "ACY"), int(c, "ACZ"));
                if let Some(doors) = c.get_list("Doors") {
                    for de in &doors.elements {
                        let crate::nbt::Nbt::Compound(dc) = de else { continue };
                        let d = VillageDoor::new(int(dc, "X"), int(dc, "Y"), int(dc, "Z"), int(dc, "IDX"), int(dc, "IDZ"), int(dc, "TS"));
                        set.doors.push(d);
                        v.doors.push(set.doors.len() - 1);
                    }
                }
                if let Some(players) = c.get_list("Players") {
                    for pe in &players.elements {
                        let crate::nbt::Nbt::Compound(pc) = pe else { continue };
                        let name = pc.get_string("Name").map(|s| s.to_string()).unwrap_or_default();
                        v.reputations.insert(name, int(pc, "S"));
                    }
                }
                set.arena.push(v);
                set.list.push(set.arena.len() - 1);
            }
        }
        set
    }
}

/// `TradeOffer`.
#[derive(Clone, Debug)]
pub struct TradeOffer {
    pub primary: ItemStack,
    pub secondary: Option<ItemStack>,
    pub result: ItemStack,
    pub uses: i32,
    pub max_uses: i32,
}

impl TradeOffer {
    pub fn new(primary: ItemStack, secondary: Option<ItemStack>, result: ItemStack) -> Self {
        Self { primary, secondary, result, uses: 0, max_uses: 7 }
    }

    pub fn matches_payment_items(&self, o: &TradeOffer) -> bool {
        if self.primary.id == o.primary.id && self.result.id == o.result.id {
            self.secondary.is_none() && o.secondary.is_none()
                || matches!((&self.secondary, &o.secondary), (Some(a), Some(b)) if a.id == b.id)
        } else {
            false
        }
    }

    pub fn is_cheaper_than(&self, o: &TradeOffer) -> bool {
        // (a secondary payment compared with the other's: both exist once the offers match)
        self.matches_payment_items(o)
            && (self.primary.size < o.primary.size
                || matches!((&self.secondary, &o.secondary), (Some(a), Some(b)) if a.size < b.size))
    }

    pub fn is_disabled(&self) -> bool {
        self.uses >= self.max_uses
    }
}

impl TradeOffer {
    /// `TradeOffer.toNbt()`.
    pub fn to_nbt(&self) -> crate::nbt::NbtCompound {
        use crate::nbt::{Nbt, NbtCompound};
        let mut c = NbtCompound::new();
        let mut buy = NbtCompound::new();
        self.primary.write_nbt(&mut buy);
        c.put("buy", Nbt::Compound(buy));
        let mut sell = NbtCompound::new();
        self.result.write_nbt(&mut sell);
        c.put("sell", Nbt::Compound(sell));
        if let Some(s) = &self.secondary {
            let mut b = NbtCompound::new();
            s.write_nbt(&mut b);
            c.put("buyB", Nbt::Compound(b));
        }
        c.put("uses", Nbt::Int(self.uses));
        c.put("maxUses", Nbt::Int(self.max_uses));
        c
    }

    /// `TradeOffer.readNbt(nbt)`.
    pub fn from_nbt(n: &crate::nbt::NbtCompound) -> Option<Self> {
        let stack = |key: &str| -> Option<ItemStack> {
            let empty = crate::nbt::NbtCompound::new();
            let c = n.get_compound(key).unwrap_or(&empty);
            crate::chunk::read_item_stack_pub(c).ok().flatten()
        };
        let primary = stack("buy")?;
        let result = stack("sell")?;
        // (`buyB` of an item that does not exist reads as no second payment)
        let secondary = if n.contains("buyB") { stack("buyB") } else { None };
        let uses = if n.contains("uses") { n.get_int("uses").unwrap_or(0) } else { 0 };
        let max_uses = if n.contains("maxUses") { n.get_int("maxUses").unwrap_or(0) } else { 7 };
        Some(Self { primary, secondary, result, uses, max_uses })
    }
}

/// `TradeOffers.toNbt()`: `{Recipes: [...]}`.
pub fn offers_to_nbt(offers: &[TradeOffer]) -> crate::nbt::NbtCompound {
    use crate::nbt::{Nbt, NbtCompound, NbtList};
    let mut list = NbtList::new();
    for o in offers {
        list.add(Nbt::Compound(o.to_nbt()));
    }
    let mut c = NbtCompound::new();
    c.put("Recipes", Nbt::List(list));
    c
}

/// `new TradeOffers(nbt)`; None when an item of it is not registered.
pub fn offers_from_nbt(n: &crate::nbt::NbtCompound) -> Option<Vec<TradeOffer>> {
    // (`getList` of a missing key is an empty list: no offers)
    let empty = crate::nbt::NbtList::new();
    let list = n.get_list("Recipes").unwrap_or(&empty);
    let mut out = Vec::new();
    for e in &list.elements {
        match e {
            crate::nbt::Nbt::Compound(c) => out.push(TradeOffer::from_nbt(c)?),
            _ => return None,
        }
    }
    Some(out)
}

/// `TradeOffers.get(primary, secondary, index)`: the offer at `index` when the payments fit it, else the first that
/// fits.
pub fn offers_get(offers: &[TradeOffer], primary: &ItemStack, secondary: Option<&ItemStack>, index: i32) -> Option<usize> {
    if index > 0 && (index as usize) < offers.len() {
        let o = &offers[index as usize];
        let bad = primary.id != o.primary.id
            || (secondary.is_some() || o.secondary.is_some())
                && (o.secondary.is_none() || secondary.is_none() || o.secondary.as_ref().unwrap().id != secondary.unwrap().id)
            || primary.size < o.primary.size
            || o.secondary.is_some() && secondary.unwrap().size < o.secondary.as_ref().unwrap().size;
        return if bad { None } else { Some(index as usize) };
    }
    for (i, o) in offers.iter().enumerate() {
        if primary.id == o.primary.id
            && primary.size >= o.primary.size
            && (o.secondary.is_none() && secondary.is_none()
                || o.secondary.is_some()
                    && secondary.is_some()
                    && o.secondary.as_ref().unwrap().id == secondary.unwrap().id
                    && secondary.unwrap().size >= o.secondary.as_ref().unwrap().size)
        {
            return Some(i);
        }
    }
    None
}

/// `TradeOffers.improve(offer)`.
pub fn offers_improve(offers: &mut Vec<TradeOffer>, offer: TradeOffer) {
    for existing in offers.iter_mut() {
        if offer.matches_payment_items(existing) {
            if offer.is_cheaper_than(existing) {
                *existing = offer;
            }
            return;
        }
    }
    offers.push(offer);
}

/// The fields `VillagerEntity` (and `PathFinderMobEntity`'s village restriction) keep. `divider` is the field the
/// decompiled source calls `profession` (it counts the ticks to the next village lookup).
#[derive(Clone, Debug)]
pub struct VillagerState {
    pub profession: i32,
    pub divider: i32,
    pub mating: bool,
    pub in_caravan: bool,
    pub village: Option<usize>,
    pub customer: Option<u64>,
    pub offers: Option<Vec<TradeOffer>>,
    pub level_up_countdown: i32,
    pub level_up: bool,
    pub riches: i32,
    pub last_customer: Option<String>,
    pub converted_zombie: bool,
    pub trade_offer_size: f32,
    /// `PathFinderMobEntity.pos` / `villageRadius` (-1: unrestricted).
    pub home: (i32, i32, i32),
    pub home_radius: f32,
    /// An iron golem's fields (`IronGolemEntity`): the village lookup countdown (`mobTickCooldown`), `attackTicksLeft`,
    /// `lookingAtVillagerTicksLeft`; its village is `village`.
    pub golem_cooldown: i32,
    pub golem_attack_ticks: i32,
    pub golem_looking_ticks: i32,
    /// VOX (the villager overhaul): the `Vox` compound; `None` is a villager VOX has not seen (or a golem). Shared (`Arc`) because the AI context
    /// copies the state every tick; a change clones it (`Arc::make_mut`).
    pub vox: Option<std::sync::Arc<crate::vox_ext::VoxVillager>>,
    /// With the overhaul off: the `Vox` compound of the save, kept raw so it is written back untouched (loading it with the overhaul on reads it then).
    pub vox_raw: Option<std::sync::Arc<crate::nbt::NbtCompound>>,
    /// An animal (alpha 2, E3): a villager set its love / it was born of a pair a villager set in love (`VoxBred` in the save; read only with the overhaul on).
    pub vox_love: bool,
    pub vox_bred: bool,
    /// A keeper villager walks to its pair holding the animals' feed (alpha 5, A5-5; runtime): the show leaves its hand alone.
    pub vox_feed: bool,
    /// The VOX schedule goal runs (an errand: the walk to a bed, a patrol, a delivery; runtime): the vanilla night door rule leaves the villager alone (AI-2).
    pub vox_errand: bool,
}

impl Default for VillagerState {
    fn default() -> Self {
        Self {
            profession: 0,
            divider: 0,
            mating: false,
            in_caravan: false,
            village: None,
            customer: None,
            offers: None,
            level_up_countdown: 0,
            level_up: false,
            riches: 0,
            last_customer: None,
            converted_zombie: false,
            trade_offer_size: 0.0,
            home: (0, 0, 0),
            home_radius: -1.0,
            golem_cooldown: 0,
            golem_attack_ticks: 0,
            golem_looking_ticks: 0,
            vox: None,
            vox_raw: None,
            vox_love: false,
            vox_bred: false,
            vox_feed: false,
            vox_errand: false,
        }
    }
}

impl VillagerState {
    /// `PathFinderMobEntity.isValidGoalTarget(x, y, z)`.
    pub fn is_valid_goal_target(&self, x: i32, y: i32, z: i32) -> bool {
        self.home_radius == -1.0 || vec3i_squared_distance(self.home, x, y, z) < self.home_radius * self.home_radius
    }

    pub fn in_village(&self) -> bool {
        self.home_radius != -1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_village_data_round_trips() {
        let mut set = VillageSet { ticks: 1234, ..Default::default() };
        let v = set.new_village();
        for (x, z) in [(10, 20), (14, 20), (10, 26)] {
            let d = set.new_door(VillageDoor::new(x, 64, z, 0, -2, 1200));
            set.village_add_door(v, d);
        }
        set.list.push(v);
        set.arena[v].update_reputation("alex", -3);
        set.arena[v].update_reputation("bob", 7);
        set.arena[v].population_size = 5;
        let n = set.to_nbt();
        let back = VillageSet::from_nbt(&n);
        assert_eq!(back.ticks, 1234);
        assert_eq!(back.list.len(), 1);
        let b = &back.arena[back.list[0]];
        assert_eq!((b.center, b.radius, b.doors.len(), b.population_size), (set.arena[v].center, set.arena[v].radius, 3, 5));
        assert_eq!(b.reputations, set.arena[v].reputations);
        assert_eq!(back.to_nbt().get_list("Villages").unwrap().elements.len(), 1);
    }
}
