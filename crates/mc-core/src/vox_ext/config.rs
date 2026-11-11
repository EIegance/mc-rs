//! VOX (the Balanced Villager Overhaul, `docs/extensions/villagers/PLAN.md`): the parameters of `villagers.properties`. GENERATED from the
//! key table of WP-0 (every number of plan section 1); `mc_settings::ext_vox` carries the same table with the comments, and
//! `crates/mc-server/tests/ext_schema.rs` pins the two to each other (same keys, same defaults).
//!
//! The per-part switches (`vox-levels`, `vox-economy`, `vox-happiness`, `vox-guards`) are not file keys: they are server settings, carried in
//! [`VoxParts`].

use std::collections::BTreeSet;
use std::fmt;

/// The switches under the master switch (`villager-overhaul`): which parts of the overhaul run. All on by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxParts {
    /// `vox-levels`: needs, levels, decay.
    pub levels: bool,
    /// `vox-economy`: the bi-daily re-roll, stock, size and happiness prices.
    pub economy: bool,
    /// `vox-happiness`: village happiness and mourning.
    pub happiness: bool,
    /// `vox-guards`: the guard profession, the guard post, the smiths' gear.
    pub guards: bool,
}

impl Default for VoxParts {
    fn default() -> Self {
        VoxParts { levels: true, economy: true, happiness: true, guards: true }
    }
}

impl VoxParts {
    /// The bits the `MCRS|Vox` Hello carries (bit 0 levels, 1 economy, 2 happiness, 3 guards).
    pub fn bits(self) -> u8 {
        (self.levels as u8) | (self.economy as u8) << 1 | (self.happiness as u8) << 2 | (self.guards as u8) << 3
    }

    pub fn from_bits(b: u8) -> Self {
        VoxParts { levels: b & 1 != 0, economy: b & 2 != 0, happiness: b & 4 != 0, guards: b & 8 != 0 }
    }
}

/// The parameters of the overhaul.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxConfig {
    /// The part switches (server settings, not file keys).
    pub parts: VoxParts,
    pub jobs_claim_interval: i32,
    pub jobs_search_radius: i32,
    pub jobs_search_vertical: i32,
    pub jobs_release_seconds: i32,
    pub jobs_final_distance: i32,
    pub jobs_nitwit_one_in: i32,
    pub beds_search_radius: i32,
    pub schedule_work_start: i32,
    pub schedule_gather_start: i32,
    pub schedule_meal_start: i32,
    pub schedule_sleep_start: i32,
    pub schedule_child_play1_start: i32,
    pub schedule_child_play1_end: i32,
    pub schedule_child_play2_start: i32,
    pub schedule_child_play2_end: i32,
    pub needs_home_min_space: f64,
    pub needs_home_flood_cap: i32,
    pub needs_home_cover_height: i32,
    pub needs_home_two_high_weight: f64,
    pub needs_home_decor_min: i32,
    pub needs_home_decor_well: i32,
    pub needs_food_adult: i32,
    pub needs_food_child: i32,
    pub needs_food_nitwit: i32,
    pub needs_social_villagers: i32,
    pub needs_social_radius: i32,
    pub needs_social_beds: i32,
    pub needs_social_beds_radius: i32,
    pub needs_freedom_min_cells: i32,
    pub graph_cap: i32,
    pub graph_margin: i32,
    pub graph_vertical: i32,
    pub graph_bed_cap: i32,
    pub role_small_radius: i32,
    pub role_large_radius: i32,
    pub role_animal_radius: i32,
    pub role_animal_vertical: i32,
    pub role_farmer_farmland: i32,
    pub role_farmer_planted: i32,
    pub role_farmer_farmland_adv: i32,
    pub role_farmer_crop_kinds_adv: i32,
    pub role_fisherman_water: i32,
    pub role_fisherman_water_adv: i32,
    pub role_shepherd_sheep: i32,
    pub role_shepherd_sheep_adv: i32,
    pub role_shepherd_colours_adv: i32,
    pub role_fletcher_chickens: i32,
    pub role_fletcher_chickens_adv: i32,
    pub role_librarian_shelves: i32,
    pub role_librarian_shelves_adv: i32,
    pub role_cartographer_frames: i32,
    pub role_cartographer_frames_adv: i32,
    pub role_cleric_wart_adv: i32,
    pub role_smith_furnaces_adv: i32,
    pub role_butcher_animals: i32,
    pub role_butcher_animals_adv: i32,
    pub role_butcher_kinds_adv: i32,
    pub role_leatherworker_animals: i32,
    pub role_leatherworker_animals_adv: i32,
    pub role_mason_furnaces_adv: i32,
    pub role_guard_morale: i32,
    pub role_guard_morale_adv: i32,
    pub levels_days_2: i32,
    pub levels_days_3: i32,
    pub levels_days_4: i32,
    pub levels_days_5: i32,
    pub levels_bad_days: i32,
    pub levels_happiness_l5: i32,
    pub levels_bad_day_halves: bool,
    pub happy_needs_max: i32,
    pub happy_safety_base: i32,
    pub happy_safety_guards: i32,
    pub happy_guards_per_villagers: i32,
    pub happy_guard_morale_bonus: i32,
    pub happy_guard_morale_min: i32,
    pub happy_golem_bonus: i32,
    pub happy_attack_penalty: i32,
    pub happy_attack_penalty_cap: i32,
    pub happy_attack_days: i32,
    pub happy_mourn_penalty: i32,
    pub happy_mourn_penalty_cap: i32,
    pub happy_leisure_bell: i32,
    pub happy_leisure_homes: i32,
    pub happy_leisure_jukebox: i32,
    pub happy_leisure_garden: i32,
    pub happy_garden_flowers: i32,
    pub happy_garden_radius: i32,
    pub happy_leisure_family: i32,
    pub happy_leisure_family_cap: i32,
    pub happy_leisure_nitwit: i32,
    pub happy_leisure_nitwit_cap: i32,
    pub happy_stock_base: f64,
    pub happy_stock_slope: f64,
    pub happy_price_base: f64,
    pub happy_price_slope: f64,
    pub happy_rare_base: f64,
    pub happy_rare_slope: f64,
    pub economy_cycle_days: i32,
    pub economy_offers_per_level: i32,
    pub economy_librarian_l5_offers: i32,
    pub size_free_adults: i32,
    pub size_per_adult: f64,
    pub size_cap: f64,
    pub price_min: f64,
    pub price_max: f64,
    pub price_stranger_fee: f64,
    pub price_level_factor_4: f64,
    pub price_level_factor_5: f64,
    pub price_block_threshold: i32,
    pub books_price_base: i32,
    pub books_price_per_level: i32,
    pub books_rare_multiplier: i32,
    pub books_rare_from_level: i32,
    pub books_stock_low: i32,
    pub books_stock_l4: i32,
    pub books_stock_l5: i32,
    pub mourn_days: i32,
    pub mourn_penalty: f64,
    pub mourn_max_entries: i32,
    pub food_inventory_slots: i32,
    pub food_pickup_radius: i32,
    pub food_wheat_per_bread: i32,
    pub food_points_bread: i32,
    pub food_points_carrot: i32,
    pub food_points_potato: i32,
    pub food_points_baked_potato: i32,
    pub food_share_give: i32,
    pub food_share_take: i32,
    pub food_share_wheat: i32,
    pub breed_spare_points: i32,
    pub breed_cost: i32,
    pub breed_bed_radius: i32,
    pub guard_health_1: i32,
    pub guard_health_2: i32,
    pub guard_health_3: i32,
    pub guard_health_4: i32,
    pub guard_health_5: i32,
    pub guard_damage: i32,
    pub guard_hunt_radius: i32,
    pub guard_hunt_radius_active: i32,
    pub guard_patrol_start: i32,
    pub guard_patrol_end: i32,
    pub guard_patrol_interval: i32,
    pub guard_ring_margin: i32,
    pub guard_light_max: i32,
    pub guard_path_max: i32,
    pub guard_hunt_spot_radius: i32,
    pub guard_go_home_distance: i32,
    pub guard_go_home_health: f64,
    pub morale_start: i32,
    pub morale_kill: i32,
    pub morale_dawn_loss: i32,
    pub morale_low: i32,
    pub morale_high: i32,
    pub guard_damage_low: f64,
    pub guard_damage_high: f64,
    pub guard_speed_high: f64,
    pub gear_chain_iron: i32,
    pub gear_iron_iron: i32,
    pub gear_diamond_diamonds: i32,
    pub gear_iron_sword_iron: i32,
    pub gear_diamond_sword_diamonds: i32,
    pub dawn_reads_per_tick: i32,
}

impl Default for VoxConfig {
    fn default() -> Self {
        VoxConfig {
            parts: VoxParts::default(),
            jobs_claim_interval: 100,
            jobs_search_radius: 48,
            jobs_search_vertical: 8,
            jobs_release_seconds: 60,
            jobs_final_distance: 2,
            jobs_nitwit_one_in: 12,
            beds_search_radius: 48,
            schedule_work_start: 2000,
            schedule_gather_start: 9000,
            schedule_meal_start: 11000,
            schedule_sleep_start: 12000,
            schedule_child_play1_start: 3000,
            schedule_child_play1_end: 6000,
            schedule_child_play2_start: 10000,
            schedule_child_play2_end: 12000,
            needs_home_min_space: 12.0,
            needs_home_flood_cap: 256,
            needs_home_cover_height: 8,
            needs_home_two_high_weight: 0.5,
            needs_home_decor_min: 2,
            needs_home_decor_well: 4,
            needs_food_adult: 4,
            needs_food_child: 2,
            needs_food_nitwit: 8,
            needs_social_villagers: 2,
            needs_social_radius: 6,
            needs_social_beds: 2,
            needs_social_beds_radius: 32,
            needs_freedom_min_cells: 64,
            graph_cap: 32768,
            graph_margin: 16,
            graph_vertical: 12,
            graph_bed_cap: 512,
            role_small_radius: 5,
            role_large_radius: 8,
            role_animal_radius: 16,
            role_animal_vertical: 4,
            role_farmer_farmland: 24,
            role_farmer_planted: 16,
            role_farmer_farmland_adv: 48,
            role_farmer_crop_kinds_adv: 2,
            role_fisherman_water: 32,
            role_fisherman_water_adv: 96,
            role_shepherd_sheep: 4,
            role_shepherd_sheep_adv: 8,
            role_shepherd_colours_adv: 3,
            role_fletcher_chickens: 4,
            role_fletcher_chickens_adv: 8,
            role_librarian_shelves: 10,
            role_librarian_shelves_adv: 20,
            role_cartographer_frames: 1,
            role_cartographer_frames_adv: 4,
            role_cleric_wart_adv: 4,
            role_smith_furnaces_adv: 3,
            role_butcher_animals: 4,
            role_butcher_animals_adv: 8,
            role_butcher_kinds_adv: 2,
            role_leatherworker_animals: 4,
            role_leatherworker_animals_adv: 8,
            role_mason_furnaces_adv: 3,
            role_guard_morale: 30,
            role_guard_morale_adv: 60,
            levels_days_2: 1,
            levels_days_3: 2,
            levels_days_4: 3,
            levels_days_5: 5,
            levels_bad_days: 3,
            levels_happiness_l5: 60,
            levels_bad_day_halves: true,
            happy_needs_max: 50,
            happy_safety_base: 10,
            happy_safety_guards: 10,
            happy_guards_per_villagers: 8,
            happy_guard_morale_bonus: 5,
            happy_guard_morale_min: 40,
            happy_golem_bonus: 5,
            happy_attack_penalty: 5,
            happy_attack_penalty_cap: 10,
            happy_attack_days: 2,
            happy_mourn_penalty: 5,
            happy_mourn_penalty_cap: 10,
            happy_leisure_bell: 5,
            happy_leisure_homes: 6,
            happy_leisure_jukebox: 4,
            happy_leisure_garden: 4,
            happy_garden_flowers: 8,
            happy_garden_radius: 16,
            happy_leisure_family: 1,
            happy_leisure_family_cap: 3,
            happy_leisure_nitwit: 3,
            happy_leisure_nitwit_cap: 9,
            happy_stock_base: 0.75,
            happy_stock_slope: 0.75,
            happy_price_base: 1.1,
            happy_price_slope: 0.3,
            happy_rare_base: 0.05,
            happy_rare_slope: 0.2,
            economy_cycle_days: 2,
            economy_offers_per_level: 2,
            economy_librarian_l5_offers: 3,
            size_free_adults: 10,
            size_per_adult: 0.02,
            size_cap: 0.5,
            price_min: 0.7,
            price_max: 1.65,
            price_stranger_fee: 0.5,
            price_level_factor_4: 1.5,
            price_level_factor_5: 2.5,
            price_block_threshold: 64,
            books_price_base: 6,
            books_price_per_level: 8,
            books_rare_multiplier: 2,
            books_rare_from_level: 4,
            books_stock_low: 3,
            books_stock_l4: 2,
            books_stock_l5: 1,
            mourn_days: 7,
            mourn_penalty: 0.3,
            mourn_max_entries: 2,
            food_inventory_slots: 8,
            food_pickup_radius: 4,
            food_wheat_per_bread: 3,
            food_points_bread: 4,
            food_points_carrot: 1,
            food_points_potato: 1,
            food_points_baked_potato: 1,
            food_share_give: 24,
            food_share_take: 12,
            food_share_wheat: 32,
            breed_spare_points: 12,
            breed_cost: 12,
            breed_bed_radius: 48,
            guard_health_1: 20,
            guard_health_2: 24,
            guard_health_3: 28,
            guard_health_4: 32,
            guard_health_5: 40,
            guard_damage: 3,
            guard_hunt_radius: 16,
            guard_hunt_radius_active: 24,
            guard_patrol_start: 13000,
            guard_patrol_end: 23000,
            guard_patrol_interval: 400,
            guard_ring_margin: 24,
            guard_light_max: 8,
            guard_path_max: 48,
            guard_hunt_spot_radius: 12,
            guard_go_home_distance: 32,
            guard_go_home_health: 0.4,
            morale_start: 50,
            morale_kill: 10,
            morale_dawn_loss: 15,
            morale_low: 30,
            morale_high: 70,
            guard_damage_low: 0.8,
            guard_damage_high: 1.15,
            guard_speed_high: 1.1,
            gear_chain_iron: 8,
            gear_iron_iron: 24,
            gear_diamond_diamonds: 24,
            gear_iron_sword_iron: 2,
            gear_diamond_sword_diamonds: 2,
            dawn_reads_per_tick: 4096,
        }
    }
}

/// One problem of a config text. `line` is 1-based; 0 for a problem of the whole (a cross-field rule).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub key: String,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}: {}", self.line, self.key, self.message)
        } else {
            write!(f, "{}: {}", self.key, self.message)
        }
    }
}

/// A successfully parsed text: the config, the keys ignored as unknown (line, key) and the keys the text did not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub config: VoxConfig,
    pub unknown: Vec<(usize, String)>,
    pub missing: Vec<String>,
}

fn parse_int(v: &str, lo: i32, hi: i32) -> Result<i32, String> {
    let n: i32 = v.parse().map_err(|_| format!("'{v}' is not an integer"))?;
    if (lo..=hi).contains(&n) {
        Ok(n)
    } else {
        Err(format!("{n} is outside {lo}..={hi}"))
    }
}

fn parse_float(v: &str, lo: f64, hi: f64) -> Result<f64, String> {
    let x: f64 = v.parse().map_err(|_| format!("'{v}' is not a number"))?;
    if !x.is_finite() {
        return Err(format!("'{v}' is not a finite number"));
    }
    if (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err(format!("{x:?} is outside {lo:?}..={hi:?}"))
    }
}

fn parse_bool(v: &str) -> Result<bool, String> {
    if v.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if v.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        Err(format!("'{v}' is not true or false"))
    }
}

fn fl(x: f64) -> String {
    format!("{x:?}")
}

impl VoxConfig {
    /// Sets one key from its text. `Ok(false)`: not a key of this config (nothing changed).
    fn set(&mut self, key: &str, v: &str) -> Result<bool, String> {
        match key {
            "jobs.claim-interval" => self.jobs_claim_interval = parse_int(v, 1, 24000)?,
            "jobs.search-radius" => self.jobs_search_radius = parse_int(v, 8, 128)?,
            "jobs.search-vertical" => self.jobs_search_vertical = parse_int(v, 1, 32)?,
            "jobs.release-seconds" => self.jobs_release_seconds = parse_int(v, 5, 3600)?,
            "jobs.final-distance" => self.jobs_final_distance = parse_int(v, 1, 8)?,
            "jobs.nitwit-one-in" => self.jobs_nitwit_one_in = parse_int(v, 0, 1000)?,
            "beds.search-radius" => self.beds_search_radius = parse_int(v, 8, 128)?,
            "schedule.work-start" => self.schedule_work_start = parse_int(v, 0, 24000)?,
            "schedule.gather-start" => self.schedule_gather_start = parse_int(v, 0, 24000)?,
            "schedule.meal-start" => self.schedule_meal_start = parse_int(v, 0, 24000)?,
            "schedule.sleep-start" => self.schedule_sleep_start = parse_int(v, 0, 24000)?,
            "schedule.child-play1-start" => self.schedule_child_play1_start = parse_int(v, 0, 24000)?,
            "schedule.child-play1-end" => self.schedule_child_play1_end = parse_int(v, 0, 24000)?,
            "schedule.child-play2-start" => self.schedule_child_play2_start = parse_int(v, 0, 24000)?,
            "schedule.child-play2-end" => self.schedule_child_play2_end = parse_int(v, 0, 24000)?,
            "needs.home.min-space" => self.needs_home_min_space = parse_float(v, 1.0, 256.0)?,
            "needs.home.flood-cap" => self.needs_home_flood_cap = parse_int(v, 16, 4096)?,
            "needs.home.cover-height" => self.needs_home_cover_height = parse_int(v, 1, 32)?,
            "needs.home.two-high-weight" => self.needs_home_two_high_weight = parse_float(v, 0.0, 1.0)?,
            "needs.home.decor-min" => self.needs_home_decor_min = parse_int(v, 1, 7)?,
            "needs.home.decor-well" => self.needs_home_decor_well = parse_int(v, 1, 7)?,
            "needs.food.adult" => self.needs_food_adult = parse_int(v, 0, 64)?,
            "needs.food.child" => self.needs_food_child = parse_int(v, 0, 64)?,
            "needs.food.nitwit" => self.needs_food_nitwit = parse_int(v, 0, 64)?,
            "needs.social.villagers" => self.needs_social_villagers = parse_int(v, 0, 16)?,
            "needs.social.radius" => self.needs_social_radius = parse_int(v, 1, 32)?,
            "needs.social.beds" => self.needs_social_beds = parse_int(v, 0, 32)?,
            "needs.social.beds-radius" => self.needs_social_beds_radius = parse_int(v, 4, 128)?,
            "needs.freedom.min-cells" => self.needs_freedom_min_cells = parse_int(v, 1, 4096)?,
            "graph.cap" => self.graph_cap = parse_int(v, 256, 1000000)?,
            "graph.margin" => self.graph_margin = parse_int(v, 0, 64)?,
            "graph.vertical" => self.graph_vertical = parse_int(v, 1, 64)?,
            "graph.bed-cap" => self.graph_bed_cap = parse_int(v, 16, 32768)?,
            "role.small-radius" => self.role_small_radius = parse_int(v, 1, 16)?,
            "role.large-radius" => self.role_large_radius = parse_int(v, 1, 32)?,
            "role.animal-radius" => self.role_animal_radius = parse_int(v, 4, 64)?,
            "role.animal-vertical" => self.role_animal_vertical = parse_int(v, 1, 16)?,
            "role.farmer.farmland" => self.role_farmer_farmland = parse_int(v, 0, 1000)?,
            "role.farmer.planted" => self.role_farmer_planted = parse_int(v, 0, 1000)?,
            "role.farmer.farmland-adv" => self.role_farmer_farmland_adv = parse_int(v, 0, 1000)?,
            "role.farmer.crop-kinds-adv" => self.role_farmer_crop_kinds_adv = parse_int(v, 0, 8)?,
            "role.fisherman.water" => self.role_fisherman_water = parse_int(v, 0, 10000)?,
            "role.fisherman.water-adv" => self.role_fisherman_water_adv = parse_int(v, 0, 10000)?,
            "role.shepherd.sheep" => self.role_shepherd_sheep = parse_int(v, 0, 200)?,
            "role.shepherd.sheep-adv" => self.role_shepherd_sheep_adv = parse_int(v, 0, 200)?,
            "role.shepherd.colours-adv" => self.role_shepherd_colours_adv = parse_int(v, 0, 16)?,
            "role.fletcher.chickens" => self.role_fletcher_chickens = parse_int(v, 0, 200)?,
            "role.fletcher.chickens-adv" => self.role_fletcher_chickens_adv = parse_int(v, 0, 200)?,
            "role.librarian.shelves" => self.role_librarian_shelves = parse_int(v, 0, 200)?,
            "role.librarian.shelves-adv" => self.role_librarian_shelves_adv = parse_int(v, 0, 200)?,
            "role.cartographer.frames" => self.role_cartographer_frames = parse_int(v, 0, 64)?,
            "role.cartographer.frames-adv" => self.role_cartographer_frames_adv = parse_int(v, 0, 64)?,
            "role.cleric.wart-adv" => self.role_cleric_wart_adv = parse_int(v, 0, 256)?,
            "role.smith.furnaces-adv" => self.role_smith_furnaces_adv = parse_int(v, 0, 64)?,
            "role.butcher.animals" => self.role_butcher_animals = parse_int(v, 0, 200)?,
            "role.butcher.animals-adv" => self.role_butcher_animals_adv = parse_int(v, 0, 200)?,
            "role.butcher.kinds-adv" => self.role_butcher_kinds_adv = parse_int(v, 0, 8)?,
            "role.leatherworker.animals" => self.role_leatherworker_animals = parse_int(v, 0, 200)?,
            "role.leatherworker.animals-adv" => self.role_leatherworker_animals_adv = parse_int(v, 0, 200)?,
            "role.mason.furnaces-adv" => self.role_mason_furnaces_adv = parse_int(v, 0, 64)?,
            "role.guard.morale" => self.role_guard_morale = parse_int(v, 0, 100)?,
            "role.guard.morale-adv" => self.role_guard_morale_adv = parse_int(v, 0, 100)?,
            "levels.days.2" => self.levels_days_2 = parse_int(v, 1, 60)?,
            "levels.days.3" => self.levels_days_3 = parse_int(v, 1, 60)?,
            "levels.days.4" => self.levels_days_4 = parse_int(v, 1, 60)?,
            "levels.days.5" => self.levels_days_5 = parse_int(v, 1, 60)?,
            "levels.bad-days" => self.levels_bad_days = parse_int(v, 1, 60)?,
            "levels.happiness-l5" => self.levels_happiness_l5 = parse_int(v, 0, 100)?,
            "levels.bad-day-halves" => self.levels_bad_day_halves = parse_bool(v)?,
            "happy.needs-max" => self.happy_needs_max = parse_int(v, 0, 100)?,
            "happy.safety-base" => self.happy_safety_base = parse_int(v, 0, 25)?,
            "happy.safety-guards" => self.happy_safety_guards = parse_int(v, 0, 25)?,
            "happy.guards-per-villagers" => self.happy_guards_per_villagers = parse_int(v, 1, 100)?,
            "happy.guard-morale-bonus" => self.happy_guard_morale_bonus = parse_int(v, 0, 25)?,
            "happy.guard-morale-min" => self.happy_guard_morale_min = parse_int(v, 0, 100)?,
            "happy.golem-bonus" => self.happy_golem_bonus = parse_int(v, 0, 25)?,
            "happy.attack-penalty" => self.happy_attack_penalty = parse_int(v, 0, 25)?,
            "happy.attack-penalty-cap" => self.happy_attack_penalty_cap = parse_int(v, 0, 25)?,
            "happy.attack-days" => self.happy_attack_days = parse_int(v, 1, 30)?,
            "happy.mourn-penalty" => self.happy_mourn_penalty = parse_int(v, 0, 25)?,
            "happy.mourn-penalty-cap" => self.happy_mourn_penalty_cap = parse_int(v, 0, 25)?,
            "happy.leisure-bell" => self.happy_leisure_bell = parse_int(v, 0, 25)?,
            "happy.leisure-homes" => self.happy_leisure_homes = parse_int(v, 0, 25)?,
            "happy.leisure-jukebox" => self.happy_leisure_jukebox = parse_int(v, 0, 25)?,
            "happy.leisure-garden" => self.happy_leisure_garden = parse_int(v, 0, 25)?,
            "happy.garden-flowers" => self.happy_garden_flowers = parse_int(v, 1, 256)?,
            "happy.garden-radius" => self.happy_garden_radius = parse_int(v, 1, 64)?,
            "happy.leisure-family" => self.happy_leisure_family = parse_int(v, 0, 25)?,
            "happy.leisure-family-cap" => self.happy_leisure_family_cap = parse_int(v, 0, 25)?,
            "happy.leisure-nitwit" => self.happy_leisure_nitwit = parse_int(v, 0, 25)?,
            "happy.leisure-nitwit-cap" => self.happy_leisure_nitwit_cap = parse_int(v, 0, 25)?,
            "happy.stock-base" => self.happy_stock_base = parse_float(v, 0.0, 10.0)?,
            "happy.stock-slope" => self.happy_stock_slope = parse_float(v, 0.0, 10.0)?,
            "happy.price-base" => self.happy_price_base = parse_float(v, 0.0, 10.0)?,
            "happy.price-slope" => self.happy_price_slope = parse_float(v, 0.0, 10.0)?,
            "happy.rare-base" => self.happy_rare_base = parse_float(v, 0.0, 1.0)?,
            "happy.rare-slope" => self.happy_rare_slope = parse_float(v, 0.0, 1.0)?,
            "economy.cycle-days" => self.economy_cycle_days = parse_int(v, 1, 30)?,
            "economy.offers-per-level" => self.economy_offers_per_level = parse_int(v, 1, 8)?,
            "economy.librarian-l5-offers" => self.economy_librarian_l5_offers = parse_int(v, 1, 8)?,
            "size.free-adults" => self.size_free_adults = parse_int(v, 0, 1000)?,
            "size.per-adult" => self.size_per_adult = parse_float(v, 0.0, 1.0)?,
            "size.cap" => self.size_cap = parse_float(v, 0.0, 10.0)?,
            "price.min" => self.price_min = parse_float(v, 0.01, 10.0)?,
            "price.max" => self.price_max = parse_float(v, 0.01, 10.0)?,
            "price.stranger-fee" => self.price_stranger_fee = parse_float(v, 0.0, 10.0)?,
            "price.level-factor-4" => self.price_level_factor_4 = parse_float(v, 0.01, 100.0)?,
            "price.level-factor-5" => self.price_level_factor_5 = parse_float(v, 0.01, 100.0)?,
            "price.block-threshold" => self.price_block_threshold = parse_int(v, 9, 1000)?,
            "books.price-base" => self.books_price_base = parse_int(v, 0, 1000)?,
            "books.price-per-level" => self.books_price_per_level = parse_int(v, 0, 1000)?,
            "books.rare-multiplier" => self.books_rare_multiplier = parse_int(v, 1, 100)?,
            "books.rare-from-level" => self.books_rare_from_level = parse_int(v, 1, 5)?,
            "books.stock-low" => self.books_stock_low = parse_int(v, 1, 64)?,
            "books.stock-l4" => self.books_stock_l4 = parse_int(v, 1, 64)?,
            "books.stock-l5" => self.books_stock_l5 = parse_int(v, 1, 64)?,
            "mourn.days" => self.mourn_days = parse_int(v, 1, 365)?,
            "mourn.penalty" => self.mourn_penalty = parse_float(v, 0.0, 1.0)?,
            "mourn.max-entries" => self.mourn_max_entries = parse_int(v, 1, 10)?,
            "food.inventory-slots" => self.food_inventory_slots = parse_int(v, 1, 27)?,
            "food.pickup-radius" => self.food_pickup_radius = parse_int(v, 1, 16)?,
            "food.wheat-per-bread" => self.food_wheat_per_bread = parse_int(v, 1, 64)?,
            "food.points-bread" => self.food_points_bread = parse_int(v, 0, 64)?,
            "food.points-carrot" => self.food_points_carrot = parse_int(v, 0, 64)?,
            "food.points-potato" => self.food_points_potato = parse_int(v, 0, 64)?,
            "food.points-baked-potato" => self.food_points_baked_potato = parse_int(v, 0, 64)?,
            "food.share-give" => self.food_share_give = parse_int(v, 0, 1000)?,
            "food.share-take" => self.food_share_take = parse_int(v, 0, 1000)?,
            "food.share-wheat" => self.food_share_wheat = parse_int(v, 0, 1000)?,
            "breed.spare-points" => self.breed_spare_points = parse_int(v, 0, 1000)?,
            "breed.cost" => self.breed_cost = parse_int(v, 0, 1000)?,
            "breed.bed-radius" => self.breed_bed_radius = parse_int(v, 8, 128)?,
            "guard.health.1" => self.guard_health_1 = parse_int(v, 1, 1000)?,
            "guard.health.2" => self.guard_health_2 = parse_int(v, 1, 1000)?,
            "guard.health.3" => self.guard_health_3 = parse_int(v, 1, 1000)?,
            "guard.health.4" => self.guard_health_4 = parse_int(v, 1, 1000)?,
            "guard.health.5" => self.guard_health_5 = parse_int(v, 1, 1000)?,
            "guard.damage" => self.guard_damage = parse_int(v, 0, 100)?,
            "guard.hunt-radius" => self.guard_hunt_radius = parse_int(v, 1, 64)?,
            "guard.hunt-radius-active" => self.guard_hunt_radius_active = parse_int(v, 1, 64)?,
            "guard.patrol-start" => self.guard_patrol_start = parse_int(v, 0, 24000)?,
            "guard.patrol-end" => self.guard_patrol_end = parse_int(v, 0, 24000)?,
            "guard.patrol-interval" => self.guard_patrol_interval = parse_int(v, 20, 24000)?,
            "guard.ring-margin" => self.guard_ring_margin = parse_int(v, 1, 128)?,
            "guard.light-max" => self.guard_light_max = parse_int(v, 0, 15)?,
            "guard.path-max" => self.guard_path_max = parse_int(v, 8, 256)?,
            "guard.hunt-spot-radius" => self.guard_hunt_spot_radius = parse_int(v, 1, 64)?,
            "guard.go-home-distance" => self.guard_go_home_distance = parse_int(v, 1, 256)?,
            "guard.go-home-health" => self.guard_go_home_health = parse_float(v, 0.0, 1.0)?,
            "morale.start" => self.morale_start = parse_int(v, 0, 100)?,
            "morale.kill" => self.morale_kill = parse_int(v, 0, 100)?,
            "morale.dawn-loss" => self.morale_dawn_loss = parse_int(v, 0, 100)?,
            "morale.low" => self.morale_low = parse_int(v, 0, 100)?,
            "morale.high" => self.morale_high = parse_int(v, 0, 100)?,
            "guard.damage-low" => self.guard_damage_low = parse_float(v, 0.0, 10.0)?,
            "guard.damage-high" => self.guard_damage_high = parse_float(v, 0.0, 10.0)?,
            "guard.speed-high" => self.guard_speed_high = parse_float(v, 0.0, 10.0)?,
            "gear.chain-iron" => self.gear_chain_iron = parse_int(v, 0, 1000)?,
            "gear.iron-iron" => self.gear_iron_iron = parse_int(v, 0, 1000)?,
            "gear.diamond-diamonds" => self.gear_diamond_diamonds = parse_int(v, 0, 1000)?,
            "gear.iron-sword-iron" => self.gear_iron_sword_iron = parse_int(v, 0, 1000)?,
            "gear.diamond-sword-diamonds" => self.gear_diamond_sword_diamonds = parse_int(v, 0, 1000)?,
            "dawn.reads-per-tick" => self.dawn_reads_per_tick = parse_int(v, 64, 1000000)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Every file key with its canonical value text, in the table's order.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        vec![
        ("jobs.claim-interval", self.jobs_claim_interval.to_string()),
        ("jobs.search-radius", self.jobs_search_radius.to_string()),
        ("jobs.search-vertical", self.jobs_search_vertical.to_string()),
        ("jobs.release-seconds", self.jobs_release_seconds.to_string()),
        ("jobs.final-distance", self.jobs_final_distance.to_string()),
        ("jobs.nitwit-one-in", self.jobs_nitwit_one_in.to_string()),
        ("beds.search-radius", self.beds_search_radius.to_string()),
        ("schedule.work-start", self.schedule_work_start.to_string()),
        ("schedule.gather-start", self.schedule_gather_start.to_string()),
        ("schedule.meal-start", self.schedule_meal_start.to_string()),
        ("schedule.sleep-start", self.schedule_sleep_start.to_string()),
        ("schedule.child-play1-start", self.schedule_child_play1_start.to_string()),
        ("schedule.child-play1-end", self.schedule_child_play1_end.to_string()),
        ("schedule.child-play2-start", self.schedule_child_play2_start.to_string()),
        ("schedule.child-play2-end", self.schedule_child_play2_end.to_string()),
        ("needs.home.min-space", fl(self.needs_home_min_space)),
        ("needs.home.flood-cap", self.needs_home_flood_cap.to_string()),
        ("needs.home.cover-height", self.needs_home_cover_height.to_string()),
        ("needs.home.two-high-weight", fl(self.needs_home_two_high_weight)),
        ("needs.home.decor-min", self.needs_home_decor_min.to_string()),
        ("needs.home.decor-well", self.needs_home_decor_well.to_string()),
        ("needs.food.adult", self.needs_food_adult.to_string()),
        ("needs.food.child", self.needs_food_child.to_string()),
        ("needs.food.nitwit", self.needs_food_nitwit.to_string()),
        ("needs.social.villagers", self.needs_social_villagers.to_string()),
        ("needs.social.radius", self.needs_social_radius.to_string()),
        ("needs.social.beds", self.needs_social_beds.to_string()),
        ("needs.social.beds-radius", self.needs_social_beds_radius.to_string()),
        ("needs.freedom.min-cells", self.needs_freedom_min_cells.to_string()),
        ("graph.cap", self.graph_cap.to_string()),
        ("graph.margin", self.graph_margin.to_string()),
        ("graph.vertical", self.graph_vertical.to_string()),
        ("graph.bed-cap", self.graph_bed_cap.to_string()),
        ("role.small-radius", self.role_small_radius.to_string()),
        ("role.large-radius", self.role_large_radius.to_string()),
        ("role.animal-radius", self.role_animal_radius.to_string()),
        ("role.animal-vertical", self.role_animal_vertical.to_string()),
        ("role.farmer.farmland", self.role_farmer_farmland.to_string()),
        ("role.farmer.planted", self.role_farmer_planted.to_string()),
        ("role.farmer.farmland-adv", self.role_farmer_farmland_adv.to_string()),
        ("role.farmer.crop-kinds-adv", self.role_farmer_crop_kinds_adv.to_string()),
        ("role.fisherman.water", self.role_fisherman_water.to_string()),
        ("role.fisherman.water-adv", self.role_fisherman_water_adv.to_string()),
        ("role.shepherd.sheep", self.role_shepherd_sheep.to_string()),
        ("role.shepherd.sheep-adv", self.role_shepherd_sheep_adv.to_string()),
        ("role.shepherd.colours-adv", self.role_shepherd_colours_adv.to_string()),
        ("role.fletcher.chickens", self.role_fletcher_chickens.to_string()),
        ("role.fletcher.chickens-adv", self.role_fletcher_chickens_adv.to_string()),
        ("role.librarian.shelves", self.role_librarian_shelves.to_string()),
        ("role.librarian.shelves-adv", self.role_librarian_shelves_adv.to_string()),
        ("role.cartographer.frames", self.role_cartographer_frames.to_string()),
        ("role.cartographer.frames-adv", self.role_cartographer_frames_adv.to_string()),
        ("role.cleric.wart-adv", self.role_cleric_wart_adv.to_string()),
        ("role.smith.furnaces-adv", self.role_smith_furnaces_adv.to_string()),
        ("role.butcher.animals", self.role_butcher_animals.to_string()),
        ("role.butcher.animals-adv", self.role_butcher_animals_adv.to_string()),
        ("role.butcher.kinds-adv", self.role_butcher_kinds_adv.to_string()),
        ("role.leatherworker.animals", self.role_leatherworker_animals.to_string()),
        ("role.leatherworker.animals-adv", self.role_leatherworker_animals_adv.to_string()),
        ("role.mason.furnaces-adv", self.role_mason_furnaces_adv.to_string()),
        ("role.guard.morale", self.role_guard_morale.to_string()),
        ("role.guard.morale-adv", self.role_guard_morale_adv.to_string()),
        ("levels.days.2", self.levels_days_2.to_string()),
        ("levels.days.3", self.levels_days_3.to_string()),
        ("levels.days.4", self.levels_days_4.to_string()),
        ("levels.days.5", self.levels_days_5.to_string()),
        ("levels.bad-days", self.levels_bad_days.to_string()),
        ("levels.happiness-l5", self.levels_happiness_l5.to_string()),
        ("levels.bad-day-halves", self.levels_bad_day_halves.to_string()),
        ("happy.needs-max", self.happy_needs_max.to_string()),
        ("happy.safety-base", self.happy_safety_base.to_string()),
        ("happy.safety-guards", self.happy_safety_guards.to_string()),
        ("happy.guards-per-villagers", self.happy_guards_per_villagers.to_string()),
        ("happy.guard-morale-bonus", self.happy_guard_morale_bonus.to_string()),
        ("happy.guard-morale-min", self.happy_guard_morale_min.to_string()),
        ("happy.golem-bonus", self.happy_golem_bonus.to_string()),
        ("happy.attack-penalty", self.happy_attack_penalty.to_string()),
        ("happy.attack-penalty-cap", self.happy_attack_penalty_cap.to_string()),
        ("happy.attack-days", self.happy_attack_days.to_string()),
        ("happy.mourn-penalty", self.happy_mourn_penalty.to_string()),
        ("happy.mourn-penalty-cap", self.happy_mourn_penalty_cap.to_string()),
        ("happy.leisure-bell", self.happy_leisure_bell.to_string()),
        ("happy.leisure-homes", self.happy_leisure_homes.to_string()),
        ("happy.leisure-jukebox", self.happy_leisure_jukebox.to_string()),
        ("happy.leisure-garden", self.happy_leisure_garden.to_string()),
        ("happy.garden-flowers", self.happy_garden_flowers.to_string()),
        ("happy.garden-radius", self.happy_garden_radius.to_string()),
        ("happy.leisure-family", self.happy_leisure_family.to_string()),
        ("happy.leisure-family-cap", self.happy_leisure_family_cap.to_string()),
        ("happy.leisure-nitwit", self.happy_leisure_nitwit.to_string()),
        ("happy.leisure-nitwit-cap", self.happy_leisure_nitwit_cap.to_string()),
        ("happy.stock-base", fl(self.happy_stock_base)),
        ("happy.stock-slope", fl(self.happy_stock_slope)),
        ("happy.price-base", fl(self.happy_price_base)),
        ("happy.price-slope", fl(self.happy_price_slope)),
        ("happy.rare-base", fl(self.happy_rare_base)),
        ("happy.rare-slope", fl(self.happy_rare_slope)),
        ("economy.cycle-days", self.economy_cycle_days.to_string()),
        ("economy.offers-per-level", self.economy_offers_per_level.to_string()),
        ("economy.librarian-l5-offers", self.economy_librarian_l5_offers.to_string()),
        ("size.free-adults", self.size_free_adults.to_string()),
        ("size.per-adult", fl(self.size_per_adult)),
        ("size.cap", fl(self.size_cap)),
        ("price.min", fl(self.price_min)),
        ("price.max", fl(self.price_max)),
        ("price.stranger-fee", fl(self.price_stranger_fee)),
        ("price.level-factor-4", fl(self.price_level_factor_4)),
        ("price.level-factor-5", fl(self.price_level_factor_5)),
        ("price.block-threshold", self.price_block_threshold.to_string()),
        ("books.price-base", self.books_price_base.to_string()),
        ("books.price-per-level", self.books_price_per_level.to_string()),
        ("books.rare-multiplier", self.books_rare_multiplier.to_string()),
        ("books.rare-from-level", self.books_rare_from_level.to_string()),
        ("books.stock-low", self.books_stock_low.to_string()),
        ("books.stock-l4", self.books_stock_l4.to_string()),
        ("books.stock-l5", self.books_stock_l5.to_string()),
        ("mourn.days", self.mourn_days.to_string()),
        ("mourn.penalty", fl(self.mourn_penalty)),
        ("mourn.max-entries", self.mourn_max_entries.to_string()),
        ("food.inventory-slots", self.food_inventory_slots.to_string()),
        ("food.pickup-radius", self.food_pickup_radius.to_string()),
        ("food.wheat-per-bread", self.food_wheat_per_bread.to_string()),
        ("food.points-bread", self.food_points_bread.to_string()),
        ("food.points-carrot", self.food_points_carrot.to_string()),
        ("food.points-potato", self.food_points_potato.to_string()),
        ("food.points-baked-potato", self.food_points_baked_potato.to_string()),
        ("food.share-give", self.food_share_give.to_string()),
        ("food.share-take", self.food_share_take.to_string()),
        ("food.share-wheat", self.food_share_wheat.to_string()),
        ("breed.spare-points", self.breed_spare_points.to_string()),
        ("breed.cost", self.breed_cost.to_string()),
        ("breed.bed-radius", self.breed_bed_radius.to_string()),
        ("guard.health.1", self.guard_health_1.to_string()),
        ("guard.health.2", self.guard_health_2.to_string()),
        ("guard.health.3", self.guard_health_3.to_string()),
        ("guard.health.4", self.guard_health_4.to_string()),
        ("guard.health.5", self.guard_health_5.to_string()),
        ("guard.damage", self.guard_damage.to_string()),
        ("guard.hunt-radius", self.guard_hunt_radius.to_string()),
        ("guard.hunt-radius-active", self.guard_hunt_radius_active.to_string()),
        ("guard.patrol-start", self.guard_patrol_start.to_string()),
        ("guard.patrol-end", self.guard_patrol_end.to_string()),
        ("guard.patrol-interval", self.guard_patrol_interval.to_string()),
        ("guard.ring-margin", self.guard_ring_margin.to_string()),
        ("guard.light-max", self.guard_light_max.to_string()),
        ("guard.path-max", self.guard_path_max.to_string()),
        ("guard.hunt-spot-radius", self.guard_hunt_spot_radius.to_string()),
        ("guard.go-home-distance", self.guard_go_home_distance.to_string()),
        ("guard.go-home-health", fl(self.guard_go_home_health)),
        ("morale.start", self.morale_start.to_string()),
        ("morale.kill", self.morale_kill.to_string()),
        ("morale.dawn-loss", self.morale_dawn_loss.to_string()),
        ("morale.low", self.morale_low.to_string()),
        ("morale.high", self.morale_high.to_string()),
        ("guard.damage-low", fl(self.guard_damage_low)),
        ("guard.damage-high", fl(self.guard_damage_high)),
        ("guard.speed-high", fl(self.guard_speed_high)),
        ("gear.chain-iron", self.gear_chain_iron.to_string()),
        ("gear.iron-iron", self.gear_iron_iron.to_string()),
        ("gear.diamond-diamonds", self.gear_diamond_diamonds.to_string()),
        ("gear.iron-sword-iron", self.gear_iron_sword_iron.to_string()),
        ("gear.diamond-sword-diamonds", self.gear_diamond_sword_diamonds.to_string()),
        ("dawn.reads-per-tick", self.dawn_reads_per_tick.to_string()),
        ]
    }

    /// The cross-field rules. Empty when the config is sound.
    pub fn validate(&self) -> Vec<ConfigError> {
        let mut errs = Vec::new();
        let mut bad = |key: &str, message: String| errs.push(ConfigError { line: 0, key: key.to_string(), message });
        if self.price_min > self.price_max {
            bad("price.min", format!("{} is above price.max ({})", self.price_min, self.price_max));
        }
        if !(self.schedule_work_start < self.schedule_gather_start
            && self.schedule_gather_start < self.schedule_meal_start
            && self.schedule_meal_start < self.schedule_sleep_start)
        {
            bad("schedule.work-start", "the schedule must run work < gather < meal < sleep".to_string());
        }
        if self.food_share_take > self.food_share_give {
            bad("food.share-take", format!("{} is above food.share-give ({})", self.food_share_take, self.food_share_give));
        }
        if self.morale_low > self.morale_high {
            bad("morale.low", format!("{} is above morale.high ({})", self.morale_low, self.morale_high));
        }
        errs
    }

    /// Parses the text and reports what it ignored and what it lacked. A value that does not parse or breaks a rule is an error (all of them
    /// are collected); an unknown key is not (listed in [`Parsed::unknown`]); a missing key keeps its default (listed in [`Parsed::missing`],
    /// so the caller can write it back). Java-properties style lines `key=value` (or `key:value`), `#` / `!` comments; the last of a repeated
    /// key wins. The part switches are not read here.
    pub fn parse_report(text: &str) -> Result<Parsed, Vec<ConfigError>> {
        let mut cfg = VoxConfig::default();
        let mut errors = Vec::new();
        let mut unknown = Vec::new();
        let mut present: BTreeSet<String> = BTreeSet::new();
        for (n, raw) in text.lines().enumerate() {
            let line_no = n + 1;
            let line = raw.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let (key, value) = match line.find(['=', ':']) {
                Some(p) => (line[..p].trim(), line[p + 1..].trim()),
                None => (line, ""),
            };
            match cfg.set(key, value) {
                Ok(true) => {
                    present.insert(key.to_string());
                }
                Ok(false) => unknown.push((line_no, key.to_string())),
                Err(message) => errors.push(ConfigError { line: line_no, key: key.to_string(), message }),
            }
        }
        if errors.is_empty() {
            errors = cfg.validate();
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let missing = VoxConfig::default().entries().into_iter().map(|(k, _)| k.to_string()).filter(|k| !present.contains(k)).collect();
        Ok(Parsed { config: cfg, unknown, missing })
    }

    /// [`parse_report`](Self::parse_report) without the report.
    pub fn parse(text: &str) -> Result<VoxConfig, Vec<ConfigError>> {
        Self::parse_report(text).map(|p| p.config)
    }

    /// Good days needed to reach `level` (2..=5) from the level below; 0 for other levels.
    pub fn days_for_level(&self, level: i32) -> i32 {
        match level {
            2 => self.levels_days_2,
            3 => self.levels_days_3,
            4 => self.levels_days_4,
            5 => self.levels_days_5,
            _ => 0,
        }
    }

    /// A guard's maximum health at `level` (1..=5, clamped).
    pub fn guard_health_for_level(&self, level: i32) -> i32 {
        match level.clamp(1, 5) {
            1 => self.guard_health_1,
            2 => self.guard_health_2,
            3 => self.guard_health_3,
            4 => self.guard_health_4,
            _ => self.guard_health_5,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_parse_back_and_pass_the_rules() {
        let c = VoxConfig::default();
        assert!(c.validate().is_empty());
        let text: String = c.entries().iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let p = VoxConfig::parse_report(&text).unwrap();
        assert_eq!(p.config, c);
        assert!(p.unknown.is_empty() && p.missing.is_empty());
        assert_eq!(c.days_for_level(5), 5);
        assert_eq!(c.guard_health_for_level(9), 40);
        assert_eq!(VoxParts::from_bits(VoxParts::default().bits()), VoxParts::default());
    }

    #[test]
    fn a_bad_value_names_its_line_and_an_unknown_key_is_ignored() {
        let e = VoxConfig::parse("jobs.claim-interval=0\n").unwrap_err();
        assert_eq!((e[0].line, e[0].key.as_str()), (1, "jobs.claim-interval"));
        let p = VoxConfig::parse_report("nope=1\n").unwrap();
        assert_eq!(p.unknown, vec![(1, "nope".to_string())]);
        assert!(!p.missing.is_empty());
    }
}
