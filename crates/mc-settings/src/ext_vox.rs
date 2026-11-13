//! The schema of `villagers.properties` (VOX WP-0): every key with its section, kind, range, default and the explanation written above it in the
//! file and shown as the Server Manager's tooltip. GENERATED with `mc_core::vox_ext::config::VoxConfig` from one table; the loader stays the
//! authority on what the server accepts and `crates/mc-server/tests/ext_schema.rs` pins this table to it (same keys, same defaults).

use crate::ext::{ExtKey, ExtKind};

pub const FILE_NAME: &str = "villagers.properties";

/// The comment block at the top of the file.
pub const HEADER: &str = "# Villager overhaul parameters (an extension; read when villager-overhaul is on in server.properties). Flat key=value, one per line.\n\
# Every key is listed with its default and a comment; a missing key is added with its default on start.\n";

fn int(min: i64, max: i64) -> ExtKind {
    ExtKind::Int { min, max }
}

fn float(min: f64, max: f64) -> ExtKind {
    ExtKind::Float { min, max, min_exclusive: false }
}

/// Every key of the file, in the order the file lists them (grouped by section).
pub fn keys() -> Vec<ExtKey> {
    let mut v: Vec<ExtKey> = Vec::with_capacity(163);
    let mut add = |section: &str, key: &str, kind: ExtKind, default: &str, help: &[&str]| v.push(ExtKey::new(section, key, kind, default, help));
    add("Jobs and beds", "jobs.claim-interval", int(1, 24000), "100", &["Ticks between the workstation searches of a jobless villager (staggered by entity id).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Jobs and beds", "jobs.search-radius", int(8, 128), "48", &["Horizontal blocks around a villager in which it looks for a workstation.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Jobs and beds", "jobs.search-vertical", int(1, 32), "8", &["Vertical blocks (up and down) of the workstation search.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Jobs and beds", "jobs.release-seconds", int(5, 3600), "60", &["Seconds without a path to its workstation before a provisional claim is released.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Jobs and beds", "jobs.final-distance", int(1, 8), "2", &["Blocks from the workstation within which the claim becomes final.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Jobs and beds", "jobs.nitwit-one-in", int(0, 1000), "12", &["One in this many births and generated villagers is a nitwit (no job, no levels); 0: never.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Jobs and beds", "beds.search-radius", int(8, 128), "48", &["Blocks around a villager in which it claims a bed.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.work-start", int(0, 24000), "2000", &["Time of day at which adults start to work at their job site.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.gather-start", int(0, 24000), "9000", &["Time of day at which villagers gather at the bell.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.meal-start", int(0, 24000), "11000", &["Time of day at which villagers wander and eat the evening meal.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.sleep-start", int(0, 24000), "12000", &["Time of day at which villagers go to their claimed bed.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.child-play1-start", int(0, 24000), "3000", &["Start of the first play period of children.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.child-play1-end", int(0, 24000), "6000", &["End of the first play period of children.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.child-play2-start", int(0, 24000), "10000", &["Start of the second play period of children.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Schedule", "schedule.child-play2-end", int(0, 24000), "12000", &["End of the second play period of children.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.home.min-space", float(1.0, 256.0), "12.0", &["Effective floor cells per bed a room needs (12 is a 3x4 room, 3 high).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.home.flood-cap", int(16, 4096), "256", &["Cells of the room flood; a larger area is \"not in a room\".", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.home.cover-height", int(1, 32), "8", &["Every room cell must have a block within this many blocks above it.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.home.two-high-weight", float(0.0, 1.0), "0.5", &["Weight of a cell that is only 2 high (a 3-high cell counts 1).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.home.decor-min", int(1, 7), "2", &["Decor categories (carpet, pot, painting, window, light, furniture, music) a home needs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.home.decor-well", int(1, 7), "4", &["Decor categories at which a home counts as well decorated for happiness.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.food.adult", int(0, 64), "4", &["Food points an adult eats at the evening meal.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.food.child", int(0, 64), "2", &["Food points a child eats at the evening meal.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.food.nitwit", int(0, 64), "8", &["Food points a nitwit eats at the evening meal.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.social.villagers", int(0, 16), "2", &["Other villagers that must stand near the bell at gather time.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.social.radius", int(1, 32), "6", &["Blocks around the villager in which those villagers must stand.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.social.beds", int(0, 32), "2", &["Other claimed beds that must be within needs.social.beds-radius.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.social.beds-radius", int(4, 128), "32", &["Blocks around the villager in which the other claimed beds are counted.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "needs.freedom.min-cells", int(1, 4096), "64", &["Walkable cells the component of bed, job site and bell needs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "graph.cap", int(256, 1000000), "32768", &["Cells of the village walk graph; a capped graph counts as open.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "graph.margin", int(0, 64), "16", &["Blocks around the village radius the walk graph covers.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "graph.vertical", int(1, 64), "12", &["Blocks up and down from the village centre the walk graph covers.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: home, food, social, freedom", "graph.bed-cap", int(16, 32768), "512", &["Cells of the small search from a bed outside the main walkable component.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.small-radius", int(1, 16), "5", &["Radius of the small work area box (5 is 11x5x11).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.large-radius", int(1, 32), "8", &["Radius of the large work area box (8 is 17x5x17).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.animal-radius", int(4, 64), "16", &["Horizontal radius in which animals count for a role.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.animal-vertical", int(1, 16), "4", &["Vertical radius in which animals count for a role.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.farmer.farmland", int(0, 1000), "24", &["Farmland blocks a farmer needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.farmer.planted", int(0, 1000), "16", &["Of them, planted blocks (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.farmer.farmland-adv", int(0, 1000), "48", &["Farmland blocks for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.farmer.crop-kinds-adv", int(0, 8), "2", &["Crop kinds for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.fisherman.water", int(0, 10000), "32", &["Water source blocks a fisherman needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.fisherman.water-adv", int(0, 10000), "96", &["Water source blocks for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.shepherd.sheep", int(0, 200), "4", &["Sheep a shepherd needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.shepherd.sheep-adv", int(0, 200), "8", &["Sheep for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.shepherd.colours-adv", int(0, 16), "3", &["Wool colours among them for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.fletcher.chickens", int(0, 200), "4", &["Chickens a fletcher needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.fletcher.chickens-adv", int(0, 200), "8", &["Chickens for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.librarian.shelves", int(0, 200), "6", &["Bookshelves a librarian needs (basic); shelves are shared out among the librarians around them.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.librarian.shelves-adv", int(0, 200), "15", &["Bookshelves per librarian for the advanced tier (and a chest in the small work area).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.cartographer.frames", int(0, 64), "1", &["Item frames a cartographer needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.cartographer.frames-adv", int(0, 64), "4", &["Item frames holding maps for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.cleric.wart-adv", int(0, 256), "4", &["Nether wart on soul sand for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.smith.furnaces-adv", int(0, 64), "3", &["Furnaces an armorer, weaponsmith or toolsmith needs for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.butcher.animals", int(0, 200), "4", &["Animals a butcher needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.butcher.animals-adv", int(0, 200), "8", &["Animals for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.butcher.kinds-adv", int(0, 8), "2", &["Animal kinds among them for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.leatherworker.animals", int(0, 200), "4", &["Cows or horses a leatherworker needs (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.leatherworker.animals-adv", int(0, 200), "8", &["Cows or horses for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.mason.furnaces-adv", int(0, 64), "3", &["Furnaces a mason needs for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.guard.morale", int(0, 100), "30", &["Morale a guard needs for its role (basic).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Needs: work area (role)", "role.guard.morale-adv", int(0, 100), "60", &["Morale for the advanced tier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.days.2", int(1, 60), "1", &["Good days from Novice to Apprentice.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.days.3", int(1, 60), "2", &["Good days from Apprentice to Journeyman.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.days.4", int(1, 60), "3", &["Good days from Journeyman to Expert.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.days.5", int(1, 60), "5", &["Good days from Expert to Master.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.bad-days", int(1, 60), "3", &["Bad days in a row after which a villager loses a level.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.happiness-l5", int(0, 100), "60", &["Village happiness needed for Master.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Levels", "levels.bad-day-halves", ExtKind::Bool, "true", &["A bad day halves the progress towards the next level.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.needs-max", int(0, 100), "50", &["Happiness points for the needs of the adults.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.safety-base", int(0, 25), "10", &["Safety points every village starts with.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.safety-guards", int(0, 25), "10", &["Safety points for enough guards.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.guards-per-villagers", int(1, 100), "8", &["One guard per this many villagers gives the full guard points.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.guard-morale-bonus", int(0, 25), "5", &["Safety points when the average guard morale is high enough.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.guard-morale-min", int(0, 100), "40", &["Average guard morale that earns that bonus.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.golem-bonus", int(0, 25), "5", &["Safety points for a golem when there are no guards.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.attack-penalty", int(0, 25), "5", &["Safety points lost per attack on a villager in the last days.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.attack-penalty-cap", int(0, 25), "10", &["Most safety points attacks can cost.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.attack-days", int(1, 30), "2", &["Days an attack counts.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.mourn-penalty", int(0, 25), "5", &["Safety points lost per mourning.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.mourn-penalty-cap", int(0, 25), "10", &["Most safety points mourning can cost.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-bell", int(0, 25), "5", &["Leisure points when the bell is reachable.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-homes", int(0, 25), "6", &["Leisure points for well-decorated homes (times their share).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-jukebox", int(0, 25), "4", &["Leisure points for a jukebox that played in the last day.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-garden", int(0, 25), "4", &["Leisure points for a garden near the bell.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.garden-flowers", int(1, 256), "8", &["Flowers that make a garden.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.garden-radius", int(1, 64), "16", &["Blocks around the bell in which flowers count.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-family", int(0, 25), "1", &["Leisure points per family.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-family-cap", int(0, 25), "3", &["Most leisure points families can give.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-nitwit", int(0, 25), "3", &["Leisure points per nitwit at the bell (alpha 2).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.leisure-nitwit-cap", int(0, 25), "9", &["Most leisure points nitwits can give (alpha 2).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.stock-base", float(0.0, 10.0), "0.75", &["Stock multiplier at happiness 0.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.stock-slope", float(0.0, 10.0), "0.75", &["Added to the stock multiplier at happiness 100.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.price-base", float(0.0, 10.0), "1.1", &["Price multiplier at happiness 0.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.price-slope", float(0.0, 10.0), "0.3", &["Taken off the price multiplier at happiness 100.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.rare-base", float(0.0, 1.0), "0.05", &["Chance of a rare offer at happiness 0.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Village happiness", "happy.rare-slope", float(0.0, 1.0), "0.2", &["Added to the rare chance at happiness 100.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "economy.cycle-days", int(1, 30), "2", &["Days between two re-rolls of the offers.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "economy.offers-per-level", int(1, 8), "2", &["Offers per unlocked level.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "economy.librarian-l5-offers", int(1, 8), "3", &["Offers of a Master librarian.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "size.free-adults", int(0, 1000), "10", &["Adults a village has before its size raises prices.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "size.per-adult", float(0.0, 1.0), "0.02", &["Price rise per adult above that.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "size.cap", float(0.0, 10.0), "0.5", &["Most the village size can raise prices.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "price.min", float(0.01, 10.0), "0.7", &["Lowest price multiplier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "price.max", float(0.01, 10.0), "1.65", &["Highest price multiplier.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "price.stranger-fee", float(0.0, 10.0), "0.5", &["Extra price (0.5 is +50 %) that a player who is not a member of the village pays; a village without a Ledger treats everyone as a stranger.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "price.level-factor-4", float(0.01, 100.0), "1.5", &["Price factor of Expert sell offers.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "price.level-factor-5", float(0.01, 100.0), "2.5", &["Price factor of Master sell offers.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Economy and prices", "price.block-threshold", int(9, 1000), "64", &["Emerald price above which emerald blocks are used.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.price-base", int(0, 1000), "120", &["Emerald price of a vanilla-maximum-level book (the top of the price ladder); a rare enchantment costs more.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.price-per-level", int(1, 100), "2", &["Each book level below the maximum divides the price by this (2: every level doubles the price, so two lower books never beat buying the higher one).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.rare-multiplier", int(1, 100), "2", &["Price factor of a rare enchantment.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.rare-from-level", int(1, 5), "4", &["Villager level from which rare enchantments are offered.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.stock-low", int(1, 64), "3", &["Stock of a book at levels 1 to 3.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.stock-l4", int(1, 64), "2", &["Stock of a book at level 4.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Librarian books", "books.stock-l5", int(1, 64), "1", &["Stock of a book at level 5.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Mourning", "mourn.days", int(1, 365), "7", &["Days a mourning lasts.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Mourning", "mourn.penalty", float(0.0, 1.0), "0.3", &["Production lost per mourning.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Mourning", "mourn.max-entries", int(1, 10), "2", &["Mournings that stack.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.inventory-slots", int(1, 27), "8", &["Slots of a villager's inventory.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.pickup-radius", int(1, 16), "4", &["Blocks from which a villager picks up food.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.wheat-per-bread", int(1, 64), "3", &["Wheat that makes one bread in the inventory.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.points-bread", int(0, 64), "4", &["Food points of bread.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.points-carrot", int(0, 64), "1", &["Food points of a carrot.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.points-potato", int(0, 64), "1", &["Food points of a potato.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.points-baked-potato", int(0, 64), "1", &["Food points of a baked potato.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.share-give", int(0, 1000), "24", &["Food points above which a villager shares food.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.share-take", int(0, 1000), "12", &["Food points below which a villager is given food.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "food.share-wheat", int(0, 1000), "32", &["Wheat above which a farmer shares wheat.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "breed.spare-points", int(0, 1000), "12", &["Spare food points above tonight's ration that two adults need to breed.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "breed.cost", int(0, 1000), "12", &["Food points each parent pays for a baby.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Food and breeding", "breed.bed-radius", int(8, 128), "48", &["Blocks in which a free bed must exist for a baby.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.health.1", int(1, 1000), "20", &["Guard health at level 1.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.health.2", int(1, 1000), "24", &["Guard health at level 2.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.health.3", int(1, 1000), "28", &["Guard health at level 3.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.health.4", int(1, 1000), "32", &["Guard health at level 4.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.health.5", int(1, 1000), "40", &["Guard health at level 5.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.damage", int(0, 100), "3", &["Base melee damage of a guard (plus weapon, plus level - 1).", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.hunt-radius", int(1, 64), "16", &["Blocks within which a guard attacks hostile mobs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.hunt-radius-active", int(1, 64), "24", &["The same while hunting.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.patrol-start", int(0, 24000), "13000", &["Time of day at which guards start to patrol.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.patrol-end", int(0, 24000), "23000", &["Time of day at which guards come home.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.patrol-interval", int(20, 24000), "400", &["Ticks between two hunting spots.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.ring-margin", int(1, 128), "24", &["Blocks outside the village radius in which hunting spots lie.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.light-max", int(0, 15), "8", &["Highest block light of a hunting spot.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.path-max", int(8, 256), "48", &["Longest path to a hunting spot.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.hunt-spot-radius", int(1, 64), "12", &["Blocks around the spot in which a guard hunts.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.go-home-distance", int(1, 256), "32", &["Blocks beyond the village radius at which a guard goes home.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.go-home-health", float(0.0, 1.0), "0.4", &["Health fraction below which a guard goes home.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "morale.start", int(0, 100), "50", &["Morale of a new guard.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "morale.kill", int(0, 100), "10", &["Morale gained per hostile kill.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "morale.dawn-loss", int(0, 100), "15", &["Morale lost at each dawn.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "morale.low", int(0, 100), "30", &["Morale below which a guard does not patrol and hits weaker.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "morale.high", int(0, 100), "70", &["Morale from which a guard hits harder and moves faster.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.damage-low", float(0.0, 10.0), "0.8", &["Damage factor at low morale.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.damage-high", float(0.0, 10.0), "1.15", &["Damage factor at high morale.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "guard.speed-high", float(0.0, 10.0), "1.1", &["Speed factor at high morale.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "gear.chain-iron", int(0, 1000), "8", &["Iron of the village supply a chain set costs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "gear.iron-iron", int(0, 1000), "24", &["Iron an iron set costs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "gear.diamond-diamonds", int(0, 1000), "24", &["Diamonds a diamond set costs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "gear.iron-sword-iron", int(0, 1000), "2", &["Iron an iron sword costs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Guards", "gear.diamond-sword-diamonds", int(0, 1000), "2", &["Diamonds a diamond sword costs.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    add("Performance", "dawn.reads-per-tick", int(64, 1000000), "4096", &["Block reads per tick the dawn evaluation may use.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
    v
}

/// The cross-field rules of the loader (`VoxConfig::validate`), over the values as text.
pub fn cross_check(get: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    let int = |k: &str| get(k).trim().parse::<i64>().ok();
    let num = |k: &str| get(k).trim().parse::<f64>().ok();
    let mut out = Vec::new();
    if let (Some(a), Some(b)) = (num("price.min"), num("price.max")) {
        if a > b {
            out.push(("price.min".to_string(), format!("{a} is above price.max ({b})")));
        }
    }
    if let (Some(a), Some(b), Some(c), Some(d)) = (int("schedule.work-start"), int("schedule.gather-start"), int("schedule.meal-start"), int("schedule.sleep-start")) {
        if !(a < b && b < c && c < d) {
            out.push(("schedule.work-start".to_string(), "the schedule must run work < gather < meal < sleep".to_string()));
        }
    }
    if let (Some(a), Some(b)) = (int("food.share-take"), int("food.share-give")) {
        if a > b {
            out.push(("food.share-take".to_string(), format!("{a} is above food.share-give ({b})")));
        }
    }
    if let (Some(a), Some(b)) = (int("morale.low"), int("morale.high")) {
        if a > b {
            out.push(("morale.low".to_string(), format!("{a} is above morale.high ({b})")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext;

    #[test]
    fn every_key_has_a_tooltip_a_valid_default_and_is_listed_once() {
        let keys = keys();
        assert_eq!(keys.len(), 163);
        let mut seen = std::collections::BTreeSet::new();
        for k in &keys {
            assert!(seen.insert(k.key.clone()), "{} twice", k.key);
            assert!(!k.tooltip().trim().is_empty() && k.comment.len() >= 2, "{}", k.key);
            assert!(k.comment[0].ends_with('.'), "{}: the first line is a sentence: {}", k.key, k.comment[0]);
            assert_eq!(k.kind.check(&k.default), Ok(()), "{}: default {}", k.key, k.default);
        }
    }

    #[test]
    fn the_defaults_pass_the_cross_field_rules() {
        let keys = keys();
        let get = |k: &str| keys.iter().find(|e| e.key == k).map(|e| e.default.clone()).unwrap_or_default();
        assert_eq!(cross_check(&get), vec![]);
    }

    #[test]
    fn the_written_file_reads_back_with_every_key() {
        let keys = keys();
        let text = ext::default_text(HEADER, &keys);
        let back = ext::parse_commented(&text);
        assert_eq!(back.len(), keys.len());
        for (a, b) in keys.iter().zip(&back) {
            assert_eq!((&a.section, &a.key, &a.default), (&b.section, &b.key, &b.default));
        }
    }
}
