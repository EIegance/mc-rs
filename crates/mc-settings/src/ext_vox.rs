//! The schema of `villagers.properties` (VOX WP-0): every key with its section, kind, range, default and the explanation written above it in the
//! file and shown as the Server Manager's tooltip. GENERATED with `mc_core::vox_ext::config::VoxConfig` from one table; the loader stays the
//! authority on what the server accepts and `crates/mc-server/tests/ext_schema.rs` pins this table to it (same keys, same defaults).

use crate::ext::{ExtKey, ExtKind};

pub const FILE_NAME: &str = "villagers.properties";

/// The defaults version a new file is written with (`# defaults-version=N`); raise it with each entry added to [`OLD_DEFAULTS`].
pub const DEFAULTS_VERSION: u32 = 2;

/// Keys whose default changed: `(key, old default, defaults version that introduced the new one)`. A file whose recorded version is lower
/// and whose value still equals the old default gets the new default on load (a value the user changed stays).
pub const OLD_DEFAULTS: &[(&str, &str, u32)] = &[
    ("guard.go-home-health", "0.4", 2), // 533542ddf: the user's retreat thresholds
    ("rank.aura-retreat", "0.25", 2),   // 533542ddf
    ("growth.baby-ticks", "48000", 2),  // 6336d8b01
];

/// The default of `key` in the current schema.
pub fn default_of(key: &str) -> Option<String> {
    keys().into_iter().find(|k| k.key == key).map(|k| k.default)
}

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
    let mut v: Vec<ExtKey> = Vec::with_capacity(290);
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
add("Schedule", "schedule.offset", int(0, 6000), "600", &["Ticks either side of each schedule time over which villagers' departures are spread (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-alpha3-audit.md."]);
add("Schedule", "walk.giveup", int(60, 24000), "600", &["Ticks without progress before a villager gives up a walk for the day (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-alpha3-audit.md."]);
add("Schedule", "bell.call-ticks", int(20, 24000), "600", &["Ticks a bell call keeps the villagers gathering after it rings (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-alpha3-audit.md."]);
add("Schedule", "beats.player-range", int(0, 256), "64", &["Blocks within which a player must be for villagers to act out beats (work visits, nitwit life, children's play and bed, friends at the bell); 0 turns every beat off. With no player near the plain schedule runs and nothing extra is computed (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.slot-ticks", int(200, 6000), "1200", &["Length of one beat slot: the day's work window is cut into slots and each slot may hold one beat (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.min-ticks", int(20, 12000), "400", &["Shortest beat (a visit to another workstation, a sit at the bell), in ticks (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.max-ticks", int(20, 12000), "1200", &["Longest beat in ticks; never longer than the slot (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.work-chance", int(0, 100), "40", &["Percent of work slots in which a villager that has worked today walks to another workstation (fisherman, shepherd, librarian, cartographer, mason, toolsmith) (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.nitwit-chance", int(0, 100), "70", &["Percent of day slots in which a nitwit sits at the bell or watches others work (else it wanders as in 1.6.4) (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.friend-chance", int(0, 100), "70", &["Percent of villagers that meet a friend at the bell in the gather window (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.free-chance", int(0, 100), "50", &["Percent of free-time slots (the morning and a job-less villager's work hours) in which a villager with a player near stands at its own door, sits near the bell, watches a friend work or visits a friend's door (else it wanders as in 1.6.4) (AI-6).", "Part of the villager overhaul AI-6; see docs/decisions/pending/vox-ai-6-free-time.md."]);
add("Schedule", "beats.child-hop-ticks", int(20, 2400), "200", &["Ticks between the running targets of the children's play (tag near the bell or the homes) (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.family-bed-radius", int(4, 128), "24", &["Blocks around a child in which it looks for the bed of an adult to sleep with (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Schedule", "beats.points-radius", int(8, 128), "32", &["Blocks around the bell whose workstations a village's beats may visit (looked up once a day from the POI index) (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-a3-6-beats.md."]);
add("Village UI", "ui.happy-parts", ExtKind::Bool, "true", &["The Ledger shows the village happiness split into needs, safety and leisure, with what each part is made of (alpha 4).", "Part of the villager overhaul alpha 4; see docs/extensions/villagers/PLAN.md (A4-1)."]);
add("Village UI", "ui.need-hints", ExtKind::Bool, "true", &["Hovering a need mark in the Ledger and the trade screen says what is missing and how to fix it (alpha 4).", "Part of the villager overhaul alpha 4; see docs/extensions/villagers/PLAN.md (A4-1)."]);
add("Village UI", "ui.price-breakdown", ExtKind::Bool, "true", &["Hovering the price of a trade shows how it is made up: base, village size, happiness, reputation, stranger fee (alpha 4).", "Part of the villager overhaul alpha 4; see docs/extensions/villagers/PLAN.md (A4-1)."]);
add("Schedule", "life.carry", ExtKind::Bool, "true", &["A villager on a work visit carries its trade's goods in its hands: fish, wool, bricks, a book, leather, arrows (alpha 4).", "Part of the villager overhaul alpha 4; see docs/decisions/pending/vox-a4-4-daily-life.md."]);
add("Schedule", "life.rain", ExtKind::Bool, "true", &["In rain the villagers' outdoor beats and wandering become a walk home to the bed; in thunder the gathering at the bell is cancelled (alpha 4).", "Part of the villager overhaul alpha 4; see docs/decisions/pending/vox-a4-4-daily-life.md."]);
add("Schedule", "life.chatter", ExtKind::Bool, "true", &["Friends standing together at the bell chatter now and then (a villager sound, at most once per pair per 200 ticks) (alpha 4).", "Part of the villager overhaul alpha 4; see docs/decisions/pending/vox-a4-4-daily-life.md."]);
add("Schedule", "life.friends-home", ExtKind::Bool, "true", &["After the evening meal friends walk to the home of one of them together before each goes to its own bed (alpha 4).", "Part of the villager overhaul alpha 4; see docs/decisions/pending/vox-a4-4-daily-life.md."]);
add("Schedule", "life.dusk-watch", ExtKind::Bool, "true", &["Children stay up to see the dusk patrol off: they stand at the bell and wave while the guards march out (alpha 4).", "Part of the villager overhaul alpha 4; see docs/decisions/pending/vox-a4-4-daily-life.md."]);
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
    add("Guards", "guard.go-home-health", float(0.0, 1.0), "0.25", &["Health fraction below which a guard goes home.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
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
    add("Patrols and ranks", "patrol.group-min", int(2, 12), "3", &["Guards from which patrol groups form (fewer: one solo patrol each, as in alpha 1).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.size-min", int(1, 12), "3", &["Fewest guards of a patrol group.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.size-max", int(2, 24), "6", &["Most guards of a patrol group; a village fields ceil(guards / size-max) patrols.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.morale-min", int(0, 100), "30", &["Morale a guard needs to be sent on a patrol.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.muster-start", int(0, 24000), "12000", &["Time of day at which patrols muster at the bell.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.sleep-start", int(0, 24000), "23500", &["Time of day at which patrolling guards go to bed.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.sleep-end", int(0, 24000), "5000", &["Time of day at which the guards' sleep ends.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.leader-scan", int(5, 200), "20", &["Ticks between two target scans of a patrol leader.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.slot-slack", int(1, 16), "3", &["Blocks a follower may stand off its slot before it repaths.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.regroup-distance", int(8, 64), "24", &["Blocks from the leader at which a follower paths straight to the leader.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.leash", int(4, 64), "12", &["Blocks around the leader in which patrol members fight.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.path-max-optio", int(8, 256), "64", &["Longest path to a hunting spot while an Optio is alive (guard.path-max otherwise).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.sectors", int(2, 16), "4", &["Ring sectors of a village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.sectors-large", int(2, 32), "8", &["Ring sectors of a large village (radius from patrol.large-radius).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.large-radius", int(16, 256), "48", &["Village radius from which patrol.sectors-large applies.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.band-width", int(4, 64), "16", &["Width of the band outside the village radius in which a covered sector refuses spawns.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "patrol.spawn-refuse", int(0, 100), "50", &["Percent of hostile spawn attempts refused in the band of a covered sector.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.optio-health", int(0, 100), "2", &["Extra maximum health of an Optio.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.optio-damage", float(0.0, 10.0), "0.5", &["Extra melee damage of an Optio.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.centurion-health", int(0, 100), "4", &["Extra maximum health of a Centurion.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.centurion-damage", float(0.0, 10.0), "1.0", &["Extra melee damage of a Centurion.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.aura-radius", int(1, 64), "12", &["Blocks around its Centurion in which members get the aura.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.aura-damage", float(1.0, 10.0), "1.1", &["Damage factor of a member inside its Centurion's aura.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.aura-retreat", float(0.0, 1.0), "0.15", &["Health fraction below which an aura member retreats (otherwise guard.go-home-health).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "rank.overtake-margin", int(1, 100), "2", &["Form (kills of the last 3 nights) a lower rank needs over the holder to swap places.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "merit.kill", int(0, 100), "1", &["Merit per hostile kill.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "merit.witch-kill", int(0, 100), "2", &["Merit per witch kill.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "merit.group-radius", int(1, 64), "16", &["Blocks within which patrol members share the merit and morale of a kill.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "merit.night", int(0, 100), "1", &["Merit for a night patrolled and returned alive.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "morale.group-kill", int(0, 100), "5", &["Morale a patrol member gains from a kill of another member within merit.group-radius.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "morale.night-cap", int(0, 1000), "30", &["Most morale a guard can gain in one night.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Patrols and ranks", "morale.dry-nights", int(1, 30), "2", &["A guard loses morale.dawn-loss after this many dawns in a row without a kill (a kill starts the count again; 1 = at every dawn).", "Part of the villager overhaul alpha 3 (the user's decision); see docs/decisions/pending/vox-a3-2b-patrols.md."]);
    add("Cleric magic", "cleric.day-range", int(1, 64), "10", &["Blocks around a cleric in which it defends the village by day.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.day-min-level", int(1, 5), "2", &["Cleric level from which the day magic works.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.day-cooldown", int(1, 24000), "200", &["Ticks between two day splashes on a hostile mob (before the level discount).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.heal-cooldown", int(1, 24000), "400", &["Ticks between two day regeneration splashes (before the level discount).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.heal-below", float(0.0, 1.0), "0.75", &["Health fraction below which a villager gets regeneration by day.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.cooldown-per-level", float(0.0, 0.5), "0.1", &["Cooldown discount per level above 1 (0.1: 10 % shorter per level).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-min-level", int(1, 5), "4", &["Cleric level from which it supports a patrol at night.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-cooldown", int(1, 24000), "40", &["Ticks between any two splashes of a night cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-heal-below", float(0.0, 1.0), "0.5", &["Health fraction below which a patrol member gets instant health.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-regen-below", float(0.0, 1.0), "0.8", &["Health fraction below which a patrol member without regeneration gets it.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-heal-cooldown-4", int(1, 24000), "300", &["Instant health cooldown of a level 4 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-heal-cooldown-5", int(1, 24000), "200", &["Instant health cooldown of a level 5 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-regen-cooldown-4", int(1, 24000), "600", &["Regeneration cooldown of a level 4 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-regen-cooldown-5", int(1, 24000), "400", &["Regeneration cooldown of a level 5 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-strength-cooldown-4", int(1, 24000), "1200", &["Strength cooldown of a level 4 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-strength-cooldown-5", int(1, 24000), "800", &["Strength cooldown of a level 5 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-speed-cooldown-4", int(1, 24000), "1200", &["Speed cooldown of a level 4 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-speed-cooldown-5", int(1, 24000), "800", &["Speed cooldown of a level 5 cleric.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Cleric magic", "cleric.night-speed-distance", int(4, 128), "24", &["Blocks the patrol must move from the cleric to get a speed splash.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Forge and barracks", "forge.q2-furnaces", int(1, 32), "3", &["Furnaces and kilns a quality 2 forge needs (plus an anvil and a water source).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Forge and barracks", "forge.q3-furnaces", int(1, 64), "6", &["Furnaces and kilns a quality 3 forge needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Forge and barracks", "forge.q3-kilns", int(0, 64), "2", &["Kilns among them for quality 3.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Forge and barracks", "barracks.min-beds", int(1, 64), "4", &["Beds a barracks needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Forge and barracks", "barracks.floor-per-bed", int(1, 64), "8", &["Effective floor cells per bed a barracks needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Forge and barracks", "barracks.flood-cap", int(64, 4096), "512", &["Cells of the room flood of a barracks.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "chest.radius", int(1, 32), "8", &["Horizontal blocks around the bell in which a chest or barrel is the bell chest.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "chest.vertical", int(0, 16), "3", &["Vertical blocks around the bell for the bell chest.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "chest.max", int(1, 8), "2", &["Bell chests per village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "chest.deposit-start", int(0, 24000), "9000", &["Time of day at which villagers deposit food in the bell chest.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "chest.farmer-keep", int(0, 256), "24", &["Food points a farmer keeps; the rest goes to the bell chest.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "chest.fisher-base", int(0, 64), "1", &["Cooked fish a working fisherman deposits per day, plus its level.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "food.points-fish", int(0, 64), "2", &["Food points of cooked fish.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "food.points-chicken", int(0, 64), "3", &["Food points of cooked chicken.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "food.points-pork", int(0, 64), "4", &["Food points of cooked porkchop.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "food.points-steak", int(0, 64), "4", &["Food points of steak.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.target-butcher", int(1, 64), "4", &["Animals of each kind a butcher keeps.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.target-shepherd", int(1, 64), "8", &["Sheep a shepherd keeps.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.target-fletcher", int(1, 64), "8", &["Chickens a fletcher keeps.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.target-leatherworker", int(1, 64), "8", &["Cows a leatherworker keeps.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.over-target", int(0, 16), "2", &["Animals above the target at which breeding stops.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.min-kept", int(1, 16), "4", &["Animals of a kind a butcher never slaughters below.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.love-ticks", int(20, 24000), "600", &["Ticks of love a breeding villager gives its animals.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "pens.path-max", int(4, 64), "16", &["Longest path to the animals a breeding villager walks to.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "moving.candidates", int(1, 16), "4", &["Free beds compared per village per dawn when a villager considers moving.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "moving.cooldown-days", int(1, 30), "2", &["Days between two moves of a villager.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "moving.radius", int(8, 128), "48", &["Blocks in which a villager looks for a better home.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "moving.space-score", int(0, 100), "10", &["Score of a home that has enough space (decor categories add up to moving.decor-cap).", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "moving.decor-cap", int(0, 7), "4", &["Decor categories that count towards a home's score.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.show-range", int(8, 256), "64", &["Blocks around the bell within which a player must be for shows and alarms.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.funeral-tolls", int(1, 20), "3", &["Bell tolls of a funeral.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.funeral-saved-days", int(0, 7), "1", &["Days a funeral with a cleric takes off the mourning.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.feast-food", int(1, 1000), "60", &["Food points in the bell chest a feast needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.feast-kinds", int(1, 10), "3", &["Kinds of food in the bell chest a feast needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.feast-interval", int(1, 100), "8", &["Days between two feasts.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.feast-take", float(0.0, 1.0), "0.25", &["Share of the bell chest food a feast eats.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.feast-leisure-days", int(1, 10), "2", &["Days the feast's leisure bonus lasts.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.festival-happiness", int(0, 100), "75", &["Happiness a village needs on three dawns in a row for a festival.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.festival-streak", int(1, 10), "3", &["Dawns in a row at festival happiness.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.festival-interval", int(1, 100), "16", &["Days between two festivals.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.alarm-cooldown", int(0, 24000), "1200", &["Ticks between two alarm bells of a village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.alarm-end", int(20, 24000), "200", &["Ticks after the last hostile mob at which the alarm ends.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.alarm-rings", int(1, 20), "3", &["Rings of the alarm bell.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.alarm-range", int(4, 128), "32", &["Blocks from the bell within which a villager runs to ring it.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "events.moments", ExtKind::Bool, "true", &["Villagers show their milestones: a happy burst and a chime when one reaches a level (a frown when one loses it), a wedding at the village square after a birth, and the neighbours' visit to a newborn (alpha 4).", "Part of the villager overhaul alpha 4; see docs/extensions/villagers/PLAN.md (A4-2)."]);
    add("Village life", "events.chronicle", ExtKind::Bool, "true", &["Each village keeps a chronicle of its last 64 events (deaths, tiers, weddings, births, feasts, high levels) that the Ledger shows on a History tab (alpha 4).", "Part of the villager overhaul alpha 4; see docs/extensions/villagers/PLAN.md (A4-2)."]);
    add("Village life", "tier.village-adults", int(2, 1000), "10", &["Adults from which a settlement is a Village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.town-adults", int(2, 1000), "20", &["Adults from which a settlement is a Town.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.town-professions", int(1, 16), "6", &["Professions a Town needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.town-happiness", int(0, 100), "50", &["Happiness a Town needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.city-adults", int(2, 1000), "35", &["Adults from which a settlement is a City.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.city-professions", int(1, 16), "10", &["Professions a City needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.city-patrols", int(0, 32), "2", &["Patrols a City needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.city-happiness", int(0, 100), "70", &["Happiness a City needs.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "tier.down-dawns", int(1, 30), "3", &["Dawns below a tier's needs before the village drops a tier.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "happy.safety-coverage", int(0, 25), "5", &["Safety points of full patrol coverage.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "happy.leisure-clothing", int(0, 25), "2", &["Leisure points per level of the best leatherworker.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "happy.leisure-clothing-cap", int(0, 25), "8", &["Most leisure points clothing gives.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "happy.leisure-feast", int(0, 25), "3", &["Leisure points while a feast is remembered.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "clothing.health-per-level", int(0, 10), "1", &["Maximum health a leatherworker level adds to every villager and guard of the village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "clothing.armour-l3", int(0, 10), "1", &["Armour points from leatherworker level 3.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Village life", "clothing.armour-l5", int(0, 10), "2", &["Armour points from leatherworker level 5.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.one-in", int(1, 1000), "20", &["One in this many new villages is held by bandits.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.vault-min", int(4, 64), "8", &["Nearest distance of the vault from the well.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.vault-max", int(4, 96), "24", &["Farthest distance of the vault from the well.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.guard-one-in", int(1, 100), "3", &["One in this many villagers of a hostile village is a bandit guard.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.guards-min", int(1, 20), "2", &["Fewest bandit guards of a hostile village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.guards-max", int(1, 20), "6", &["Most bandit guards of a hostile village.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.bandit-health", int(1, 200), "20", &["Health of a bandit.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.attack-range", int(1, 64), "8", &["Blocks within which a bandit attacks a player in the village bounds.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.guard-hunt", int(1, 64), "16", &["Blocks within which a bandit guard hunts players by day.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.guard-hunt-night", int(1, 64), "24", &["The same at night.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "hostile.cure-ticks", int(20, 24000), "1200", &["Ticks a weakened bandit fed a golden apple needs to turn passive.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "vault.emerald-min", int(0, 64), "6", &["Fewest emerald blocks in the vault.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "vault.emerald-max", int(0, 64), "10", &["Most emerald blocks in the vault.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "vault.books", int(0, 27), "3", &["Enchanted books in the vault.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "vault.gear-level", int(1, 50), "30", &["Enchantment level of the vault's diamond piece.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "vault.iron-min", int(0, 64), "8", &["Fewest iron ingots in the vault.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Hostile villages", "vault.iron-max", int(0, 64), "16", &["Most iron ingots in the vault.", "Part of the villager overhaul alpha 2; see docs/extensions/villagers/ALPHA2.md."]);
    add("Performance", "dawn.reads-per-tick", int(64, 1000000), "4096", &["Block reads per tick the dawn evaluation may use.", "Part of the villager overhaul; see docs/extensions/villagers/PLAN.md."]);
add("Performance", "dawn.read-budget", int(64, 1000000), "4096", &["Block reads per tick the dawn queue may use (alpha 3).", "Part of the villager overhaul alpha 3; see docs/decisions/pending/vox-alpha3-audit.md."]);
    add("Village work", "plaza.radius", int(1, 32), "10", &["Blocks around the heart block within which the open ground counts as the meeting area (A5-4).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "plaza.vertical", int(0, 8), "2", &["Blocks up and down the meeting area's ground may differ from the heart block's.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "plaza.max-cells", int(16, 4096), "400", &["Most cells the meeting area's flood reads (the dawn read budget pays for it).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "plaza.max-spots", int(1, 64), "24", &["Most standing spots picked from the meeting area.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "plaza.spot-spacing", int(1, 16), "3", &["Least distance between two spots.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "plaza.group-size", int(2, 8), "3", &["Villagers per group at the gathering (groups form of 2 to 4 around this).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "plaza.mingle-ticks", int(100, 24000), "600", &["Ticks after which a group moves on to the next spot.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "handout.carry", int(1, 64), "8", &["Food items a farmer, butcher or fisherman takes from its store to hand out at the gathering.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "handout.range", int(1, 32), "6", &["Blocks within which a food giver hands food to a hungry villager.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "handout.period", int(5, 1200), "40", &["Ticks between two hand-outs of one giver.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "stores.slots", int(1, 27), "9", &["Stacks a workstation's villager-only store holds (players can look, not take).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "farm.max-cells", int(8, 1024), "128", &["Farmland cells a farmer remembers from the dawn scan.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "farm.cells-per-check", int(1, 64), "8", &["Cells a farmer checks per work check.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "farm.check-ticks", int(5, 400), "20", &["Ticks between two work checks of a farmer.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "farm.keep-seeds", int(0, 64), "16", &["Seeds a farmer keeps for planting; the rest goes to the composter.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "farm.compost-chance", int(0, 100), "30", &["Percent chance a composted seed raises the composter's fill.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "smith.pieces-low", int(0, 9), "1", &["Gear pieces a smith makes per work day at levels 1 and 2.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "smith.pieces-mid", int(0, 9), "2", &["Gear pieces a smith makes per work day at levels 3 and 4.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "smith.pieces-high", int(0, 9), "3", &["Gear pieces a smith makes per work day at level 5.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "fletcher.bows", int(0, 9), "1", &["Bows a fletcher makes per work day, while its store holds fewer than two.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "fletcher.arrows", int(0, 64), "32", &["Arrows a fletcher makes per work day, while its store holds fewer than 128.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "deliver.give-up", int(200, 24000), "2400", &["Ticks a carrier may be on its way before it puts the item back in its store.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "porter.max-per-village", int(0, 64), "4", &["Unemployed villagers (never nitwits) a village uses as porters; 0: none.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "elder.work-end", int(0, 24000), "7000", &["Time of day at which a Master (an elder) stops working.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "hours.early-start", int(0, 12000), "500", &["Time of day at which a fisherman starts work; its whole day moves with it.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "hours.late-start", int(0, 12000), "3000", &["Time of day at which a librarian, cartographer or nitwit starts the day.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Village work", "growth.baby-ticks", int(24000, 720000), "54000", &["Ticks a baby villager takes to grow up at the full pace of a fed child in a good village (most mobs take 24000).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.day-watch-share", int(0, 100), "33", &["Percent of the guards on duty by day (the rest are off duty, arms folded).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.night-watch-share", int(0, 100), "67", &["Percent of the guards on duty at night; never below the day share.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.full-moon-share", int(0, 100), "100", &["Percent of the guards on duty on a full-moon night; never below the night share.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.min-guards-for-rota", int(1, 16), "3", &["A village with fewer guards has no rota: every guard is on duty as before.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.gear-range", int(1, 128), "24", &["Blocks within which an off-duty guard runs to its post to gear up at an alarm.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.gear-ticks", int(5, 200), "20", &["Ticks a guard spends at its post putting its gear on or off.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "duty.round-ticks", int(40, 6000), "400", &["Ticks between two waypoints of a day-watch guard's round.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "guard.unarmed-damage", int(0, 20), "2", &["Damage of an unarmed guard at level 1 (plus 1 per level above).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "gear.durability", int(10, 10000), "100", &["Wear points of a piece of guard gear in full condition.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "gear.wear-night", int(0, 1000), "6", &["Wear points a piece loses per night on duty.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "bow.wear-shot", int(0, 100), "2", &["Wear points a guard's bow loses per arrow it shoots.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "gear.wear-hurt", int(0, 100), "1", &["Wear points a piece loses per hit its guard takes or deals.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "gear.repair-below", int(0, 100), "30", &["Percent of condition below which a piece goes back to the smith for repair.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Guard duty", "gear.repair-per-day", int(1, 1000), "40", &["Wear points a smith restores per work day.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.trade-xp", ExtKind::Bool, "true", &["Trades give the villager XP; building unlocks each level (needs the villager overhaul's levels part).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.xp-2", int(1, 100000), "10", &["Total XP at which level 2 can be reached.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.xp-3", int(1, 100000), "70", &["Total XP at which level 3 can be reached.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.xp-4", int(1, 100000), "150", &["Total XP at which level 4 can be reached.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.xp-5", int(1, 100000), "250", &["Total XP at which level 5 can be reached.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.trade-xp-1", int(0, 1000), "2", &["XP a trade of tier 1 gives.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.trade-xp-2", int(0, 1000), "5", &["XP a trade of tier 2 gives.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.trade-xp-3", int(0, 1000), "10", &["XP a trade of tier 3 gives.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.trade-xp-4", int(0, 1000), "15", &["XP a trade of tier 4 gives.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.trade-xp-5", int(0, 1000), "20", &["XP a trade of tier 5 gives.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.xp-per-kill", int(0, 1000), "3", &["XP a guard gets for killing a hostile mob.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Levels from trading", "levels.xp-per-kill-witch", int(0, 1000), "6", &["XP a guard gets for killing a witch.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Moon week", "moon.rest-day", ExtKind::Bool, "true", &["The day of the new moon is a rest day: work ends early, the gathering is long.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Moon week", "moon.rest-work-end", int(0, 24000), "6000", &["Time of day at which work ends on a rest day.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Moon week", "moon.full-watch", ExtKind::Bool, "true", &["On a full-moon night every guard with morale is on duty and the villagers go home early.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Moon week", "moon.full-early-home", int(0, 6000), "1000", &["Ticks before the usual time that villagers go home on a full-moon night.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Moon week", "moon.full-sleep-until", int(0, 24000), "7000", &["Time of day until which the guards sleep after a full-moon night.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Essential roles", "essentials.food-loss", int(0, 100), "40", &["Percent of the village's production lost while it is unfed (the biggest link).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Essential roles", "essentials.guard-loss", int(0, 100), "20", &["Percent of the village's production lost while it has no guards.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Essential roles", "essentials.mason-loss", int(0, 100), "3", &["Percent of the village's production lost while it has no mason (a minor link).", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Essential roles", "essentials.other-loss", int(0, 100), "8", &["Percent lost per other missing profession.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
    add("Essential roles", "essentials.max-loss", int(0, 100), "70", &["The most percent of production all missing roles together cost.", "Part of the villager overhaul alpha 5; see docs/extensions/villagers/ALPHA5.md."]);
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
    if let (Some(a), Some(b)) = (int("patrol.size-min"), int("patrol.size-max")) {
        if a > b {
            out.push(("patrol.size-min".to_string(), format!("{a} is above patrol.size-max ({b})")));
        }
    }
    if let (Some(a), Some(b)) = (int("hostile.guards-min"), int("hostile.guards-max")) {
        if a > b {
            out.push(("hostile.guards-min".to_string(), format!("{a} is above hostile.guards-max ({b})")));
        }
    }
    if let (Some(a), Some(b)) = (int("hostile.vault-min"), int("hostile.vault-max")) {
        if a > b {
            out.push(("hostile.vault-min".to_string(), format!("{a} is above hostile.vault-max ({b})")));
        }
    }
    if let (Some(a), Some(b), Some(c)) = (int("tier.village-adults"), int("tier.town-adults"), int("tier.city-adults")) {
        if a > b || b > c {
            out.push(("tier.village-adults".to_string(), "the tiers must grow: village <= town <= city adults".to_string()));
        }
    }
    if let (Some(a), Some(b)) = (int("morale.low"), int("morale.high")) {
        if a > b {
            out.push(("morale.low".to_string(), format!("{a} is above morale.high ({b})")));
        }
    }
    if let (Some(a), Some(b), Some(c)) = (int("duty.day-watch-share"), int("duty.night-watch-share"), int("duty.full-moon-share")) {
        if a > b || b > c {
            out.push(("duty.day-watch-share".to_string(), "the watches must grow: day <= night <= full-moon share".to_string()));
        }
    }
    if let (Some(a), Some(b), Some(c), Some(d)) = (int("levels.xp-2"), int("levels.xp-3"), int("levels.xp-4"), int("levels.xp-5")) {
        if !(a < b && b < c && c < d) {
            out.push(("levels.xp-2".to_string(), "the XP thresholds must grow: levels.xp-2 < 3 < 4 < 5".to_string()));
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
        assert_eq!(keys.len(), 379);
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
