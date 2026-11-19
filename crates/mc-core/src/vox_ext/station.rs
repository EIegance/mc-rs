//! VOX-UI (playtest 0.7.16, item 4): the workstation screen. A right-click on a VOX workstation that has no function of its own shows a read-only view of the station:
//! its store (the items the villagers keep in it; `world/vox/stores.rs`) and what each level of its villager needs, with the progress (the role's work-area counts of
//! `World::vox_role`, the trade XP thresholds, the Master's village happiness). The server sends it (`MCRS|Vox` Station, only to a client that listed
//! `MCRS|Vox.Station`); this module holds the requirement codes both sides share, the blocks that open the screen and the view itself.

use super::types::Prof;
use mc_backports::ids;

/// The requirement codes of a Station row (the wire's `kind`).
pub mod req {
    /// The trade XP of the station's villager (have) against the level's threshold (want).
    pub const XP: u8 = 0;
    /// The village's happiness against the Master's threshold.
    pub const HAPPINESS: u8 = 1;
    pub const FARMLAND: u8 = 2;
    pub const PLANTED: u8 = 3;
    pub const CROP_KINDS: u8 = 4;
    pub const CHEST: u8 = 5;
    pub const WATER: u8 = 6;
    pub const SHEEP: u8 = 7;
    pub const SHEEP_COLOURS: u8 = 8;
    pub const CHICKENS: u8 = 9;
    pub const BOOKSHELVES: u8 = 10;
    pub const ITEM_FRAMES: u8 = 11;
    pub const MAP_FRAMES: u8 = 12;
    pub const CAULDRON: u8 = 13;
    pub const NETHER_WART: u8 = 14;
    pub const ANVIL: u8 = 15;
    pub const FURNACES: u8 = 16;
    pub const ANIMALS: u8 = 17;
    pub const ANIMAL_KINDS: u8 = 18;
    pub const COWS_HORSES: u8 = 19;
    pub const MORALE: u8 = 20;
    pub const BARRACKS: u8 = 21;
    /// The highest code (the decoder keeps unknown codes; the screen names them "?").
    pub const LAST: u8 = BARRACKS;
}

/// The English name of a requirement (short: the station screen gives it about 90 px).
pub fn req_name(code: u8) -> &'static str {
    match code {
        req::XP => "Trade XP",
        req::HAPPINESS => "Happiness",
        req::FARMLAND => "Farmland",
        req::PLANTED => "Planted crops",
        req::CROP_KINDS => "Crop kinds",
        req::CHEST => "Chest nearby",
        req::WATER => "Water",
        req::SHEEP => "Sheep",
        req::SHEEP_COLOURS => "Wool colours",
        req::CHICKENS => "Chickens",
        req::BOOKSHELVES => "Bookshelves",
        req::ITEM_FRAMES => "Item frames",
        req::MAP_FRAMES => "Map frames",
        req::CAULDRON => "Cauldron",
        req::NETHER_WART => "Nether wart",
        req::ANVIL => "Anvil",
        req::FURNACES => "Furnaces",
        req::ANIMALS => "Animals",
        req::ANIMAL_KINDS => "Animal kinds",
        req::COWS_HORSES => "Cows, horses",
        req::MORALE => "Guard morale",
        req::BARRACKS => "Barracks bed",
        _ => "?",
    }
}

/// One requirement of a level: (level 2..=5, code, have, want). Met when `have >= want`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Req {
    pub level: u8,
    pub kind: u8,
    pub have: i32,
    pub want: i32,
}

impl Req {
    pub fn met(&self) -> bool {
        self.have >= self.want
    }
}

/// What the station screen shows: the profession, the villager working there (its level and trade XP), the store and the requirements per level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StationView {
    pub prof: u8,
    /// The villager whose job site this is: (level, XP); none when nobody works here.
    pub worker: Option<(u8, i32)>,
    /// (item id, damage, count) of the store, in its order.
    pub store: Vec<(i32, i32, i32)>,
    pub reqs: Vec<Req>,
    /// Some counts could not be read (a chunk around the station is not loaded): the rows may be short.
    pub unknown: bool,
}

/// The workstations whose right-click opens the station screen: the VOX blocks that do nothing else for a player (the barrel is a chest, the stonecutter, the
/// enchanting table, the brewing stand and the cauldron keep their own use, the Ledger opens the village's Ledger).
pub fn opens_screen(block: i32) -> bool {
    let Ok(b) = u16::try_from(block) else { return false };
    matches!(b, ids::COMPOSTER | ids::KILN | ids::BUTCHER_BLOCK | ids::CARTOGRAPHY_TABLE | ids::FLETCHING_TABLE | ids::LOOM | ids::GRINDSTONE | ids::SMITHING_TABLE | ids::GUARD_POST)
}

/// The profession whose station a block is (for the screen's title), when it opens the screen.
pub fn station_prof(block: i32) -> Option<Prof> {
    if !opens_screen(block) {
        return None;
    }
    Prof::for_workstation(block as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_function_less_station_opens_the_screen_and_names_its_profession() {
        for p in Prof::ALL {
            let Some(b) = p.workstation() else { continue };
            let opens = opens_screen(i32::from(b));
            // (the blocks with a use of their own keep it)
            let own_use = matches!(p, Prof::Fisherman | Prof::Librarian | Prof::Cleric | Prof::Leatherworker | Prof::Mason | Prof::Consul);
            assert_eq!(opens, !own_use, "{p:?}");
            if opens {
                assert_eq!(station_prof(i32::from(b)), Some(p));
            }
        }
        assert!(!opens_screen(1) && !opens_screen(-1) && !opens_screen(70_000));
        assert_eq!(station_prof(54), None);
    }

    #[test]
    fn every_code_has_a_short_name() {
        for code in 0..=req::LAST {
            let n = req_name(code);
            assert!(n != "?" && n.len() <= 14, "{code}: {n}");
        }
        assert_eq!(req_name(req::LAST + 1), "?");
        assert!(Req { level: 2, kind: req::XP, have: 10, want: 10 }.met() && !Req { level: 2, kind: req::XP, have: 9, want: 10 }.met());
    }
}
