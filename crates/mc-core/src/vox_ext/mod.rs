//! VOX, the Balanced Villager Overhaul (an extension, not vanilla; the master switch `villager-overhaul`, default on). Design and build plan:
//! `docs/extensions/villagers/PLAN.md`. Pure data and rules here (the config, the types; the rules of WP-A follow); `world/vox/` applies them to
//! a world. With the extension off `World.vox` is `None` and nothing in here is reached.

pub mod beats;
pub mod books;
pub mod chronicle;
pub mod cleric;
pub mod config;
pub mod events;
pub mod explain;
pub mod fishing;
pub mod forge;
pub mod frame;
pub mod happiness;
pub mod home_score;
pub mod hostile;
pub mod kids;
pub mod ledger;
pub mod levels;
pub mod moments;
pub mod needs;
pub mod prof;
pub mod station;
pub mod ranks;
pub mod threat;
pub mod trades;
pub mod types;
pub mod view;
pub mod work;

pub use config::{VoxConfig, VoxParts};
pub use types::{act, rank, tier, Kingdom, KingdomId, Mourning, Need, NeedReport, NeedState, Patrol, Prof, VoxGuardState, VoxOffer, VoxVillage, VoxVillager};

use std::sync::Arc;

/// One point of interest the index lists: a bed head, a bell or a workstation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poi {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub id: u16,
}

/// The POI index (plan section 3): per-chunk lists, built lazily on the first query, kept up to date by the block-change hook, never saved.
#[derive(Clone, Debug, Default)]
pub struct PoiIndex {
    pub chunks: crate::pos_hash::ChunkMap<Vec<Poi>>,
}

/// The world's VOX runtime (`World.vox`): the parameters and the villages' VOX records. `None` on the world is vanilla.
#[derive(Clone, Debug)]
pub struct VoxWorld {
    pub cfg: Arc<VoxConfig>,
    pub villages: Vec<VoxVillage>,
    pub kingdoms: Vec<Kingdom>,
    /// The POI index (runtime).
    pub poi: PoiIndex,
    /// Alpha 5 (A5-0): the villager-only stores of the workstations, by position (`mcrs_villages.dat` `Stores`; `world/vox/stores.rs`).
    pub stores: crate::pos_hash::PosMap<[i32; 3], work::Store>,
    /// The last `Vox` of each villager the AI ran (by network id), so a death can hand it to the zombie villager it becomes (runtime).
    pub snap: std::collections::HashMap<i32, Arc<VoxVillager>>,
    /// The `Vox` of a villager that just died (network id, state, village record index): the zombie that replaces it takes it.
    pub dead: Option<(i32, Arc<VoxVillager>)>,
    /// The world day last seen, and the day a time jump over a night was seen on (sleeping through the night counts as slept).
    pub last_day_time: i64,
    pub skipped_night_day: i64,
    /// The next village-level pass (world time), and the day of the last daily pass.
    pub next_pass: i64,
    pub last_pass_day: i64,
    /// The runtime fields of the villages (guard watch, porters, production loss) were rebuilt since the load (a mid-day load has no dawn pass to do it).
    pub rt_synced: bool,
    /// Monsters killed by a mob since its last tick (by entity id): a guard's morale reads and clears its entry.
    pub kills: std::collections::HashMap<u64, i32>,
    /// The chest found near a bell (by bell position): (day looked, chest).
    pub chests: std::collections::HashMap<[i32; 3], (i64, Option<[i32; 3]>)>,
    /// Alpha 2 runtime state of the packages (never saved).
    pub rt: VoxRuntime,
}

/// A title to send: (kind 0 tier-up / 1 conquest, tier, village name, bell position).
pub type VoxTitle = (u8, u8, String, (i32, i32, i32));

/// A4-5: the monsters of the world at one tick: (tick, entity count, positions).
pub type HostileList = (i64, usize, Vec<(f64, f64, f64)>);

/// A3-2a: the progress of one villager's walk (never saved): the target cell, the closest it got (squared), the world time of its last progress and of the last
/// call, and whether it gave up (`walk.giveup` ticks without getting closer).
#[derive(Clone, Debug, Default)]
pub struct VoxWalk {
    pub to: (i32, i32, i32),
    pub best: f64,
    pub since: i64,
    pub seen: i64,
    /// No new path search before this world time (a failed search backs off 20 ticks).
    pub retry: i64,
    /// VOX-LIFE F10: the failed path searches in a row (each doubles the back-off; the 4th gives the target up), the world time of the last search, and when the walker
    /// first stood at the end of its path within 2 blocks of the target (0: not).
    pub fails: u8,
    pub searched: i64,
    pub near_since: i64,
    /// VOX-LIFE F10: the searches in a row that started with the walker at the end of its path and no closer to the target (each doubles the wait before the next).
    pub stuck: u8,
    pub gave_up: bool,
    /// AI-1: a path of this walk is running (a walk keeps it until it ends or the walker stops moving), and where the walker stood at the last check.
    pub has_path: bool,
    pub at: (f64, f64),
    /// AI-1: the last search of this walk was a sidestep (the next one is a plain one), and a ring of the step cells whose path ended short of them.
    pub sidestepped: bool,
    pub failed: [(i32, i32, i32); 4],
    pub failed_n: u8,
    /// AI-5 (M6): the walker gives way (steps aside, waits) until this world time (0: it does not); the villager it nudged at its last stuck check.
    pub yield_until: i64,
    pub nudged: u64,
    /// Balcony: the dead ends the walker was stuck in (the cells it stood in at a detour; no step is taken to a cell near one), the detour route (the waypoints
    /// of the walkable way to the cell nearest the target, in order) with the world time it expires, and the detours of this walk so far (`vox/detour.rs`).
    pub dead: Vec<(i32, i32, i32)>,
    pub route: Vec<(i32, i32, i32)>,
    pub route_until: i64,
    pub route_fails: u8,
    pub detours: u8,
}

/// H4 (F8): what a patrol remembers of itself (runtime; `VoxRuntime::squads`, by (the vanilla village arena index of its guards, patrol id)): its leader
/// (entity id and UUID; kept while it is alive and out tonight, else the election of the whole patrol by rank), the way it marches (degrees, Minecraft
/// yaw: from the leader's movement, never from where it looks), where the leader stood when the heading was last taken, the patrol's members around the
/// leader (entity ids, sorted: the one villager query of a step, read by every member) and the world time that list was built. Cleared per village at the
/// muster; a load starts empty (the first step elects again).
#[derive(Clone, Debug, Default)]
pub struct SquadRt {
    pub leader: u64,
    pub leader_uuid: (i64, i64),
    pub heading: f32,
    pub last: (f64, f64),
    pub members: Vec<u64>,
    pub built: i64,
}

/// The runtime state of the alpha-2 packages, one field group per package so none of them edits this file (all keyed by the VOX village id).
#[derive(Clone, Debug, Default)]
pub struct VoxRuntime {
    /// E1: the chunks (cx, cz) inside the inner band of a covered sector tonight; `World::vox_patrols_spawn_refused` reads it. Filled at dusk, cleared at dawn.
    pub covered_chunks: std::collections::HashSet<(i32, i32)>,
    /// E1: the chunks each village (record index) flagged tonight; `covered_chunks` is their union (a village removes exactly what it added).
    pub covered_by: std::collections::HashMap<usize, Vec<(i32, i32)>>,
    /// VOX-CLERIC-SUMMON: the live minions and the clerics' casts and cooldowns (`world/vox/minions.rs`; never saved).
    pub minions: crate::world::vox::minions::MinionRt,
    /// E2: the world time each cleric (entity id) may splash again.
    pub cleric_cd: std::collections::HashMap<u64, i64>,
    /// A5 audit: the world time before which a producer or porter (entity id) whose delivery pick found nothing to carry does not look again.
    pub deliver_cd: std::collections::HashMap<u64, i64>,
    /// E4: the alarm of a village (village id -> (ends at, may ring again from)); the running show (village id -> (kind, ends at); kind 0 none, 1 funeral,
    /// 2 promotion, 3 feast, 4 festival, 5 alarm); the tolls and fireworks already done of the show (village id -> count).
    pub alarm: std::collections::HashMap<i32, (i64, i64)>,
    pub show: std::collections::HashMap<i32, (u8, i64)>,
    pub show_step: std::collections::HashMap<i32, i32>,
    /// E5: villages whose bandits already surrendered while unloaded ones wait for their chunk (village id -> pending count).
    pub surrender_pending: std::collections::HashMap<i32, i32>,
    /// A3-0: the patrol assignments, member (entity id) -> target (entity id of the hostile it was sent after). Empty with `vox_patrols` off.
    pub assign: std::collections::HashMap<u64, u64>,
    /// The leader (entity id) that made each assignment of `assign` (member -> leader): a leader's scan prunes only its own. A member without an entry
    /// belongs to whoever scans next.
    pub assign_owner: std::collections::HashMap<u64, u64>,
    /// The target (entity id) the leash check last passed for a patrol member (member -> hostile): a target that is new to the member is checked at once.
    /// The tick each bell (position) last ran the alarm look of a ring: a ring runs it at most every 10 ticks per bell.
    pub bell_look: std::collections::HashMap<(i32, i32, i32), i64>,
    pub leash_ok: std::collections::HashMap<u64, u64>,
    /// A3-2a: the walk each villager (entity id) is on, for the give-up (`world/vox/walk.rs`).
    pub walks: std::collections::HashMap<u64, VoxWalk>,
    /// AI-1: the targets a villager (entity id) gave up, per target kind (`world/vox/walk.rs` `unreach`): the world time each is tried again (0 = not given up).
    pub unreach: std::collections::HashMap<u64, [i64; crate::world::vox::walk::unreach::N]>,
    /// AI-1 (P2-6): how often the villager gave up a target of each kind since the dawn (the retry wait doubles with each repeat); cleared with `unreach`.
    pub unreach_n: std::collections::HashMap<u64, [u8; crate::world::vox::walk::unreach::N]>,
    /// A4-5: the path budget of each village (`world/vox/walk.rs`).
    pub path_budget: crate::world::vox::walk::PathBudgets,
    /// A4-5: the hostile mobs of the world for the night look of the alarm (`world/vox/events.rs`): the tick and entity count they were listed at, and their positions.
    pub hostiles: Option<HostileList>,
    /// The tick `walks` was last pruned.
    pub walks_pruned: i64,
    /// AI-3 (M3: per villager): the tick and the `goto` of the pick that replaced a running schedule goal: the goal's stop keeps the path when the next goal walks to the same cell.
    pub next_goto: std::collections::HashMap<u64, (i64, (i32, i32, i32))>,
    /// A3-6: the beats of the villagers (`world/vox/beats.rs`): caches rebuilt on use, never saved.
    pub beats: beats::BeatRt,
    /// E4 / E5: titles to send to the players near a village (kind 0 tier-up, 1 conquest; tier; village name; position of the bell); the server drains it.
    pub titles: Vec<VoxTitle>,
    /// A3-3: the dawn queue (read budget, the villages' dawn walks).
    pub dawn: crate::world::vox::scan::DawnState,
    /// H3: the village aggressor list: (player entity id, village centre) of the players that hit a villager and are not on the village's Ledger. The value is the world time of the last hit (the grudge ends `archers::AGGRESSOR_FORGIVE` ticks later). Runtime only.
    pub aggressors: std::collections::HashMap<(u64, (i32, i32, i32)), i64>,
    /// A4-6: the spawn points of the online players of this world (rebuilt every 100 ticks; a bed slept in is added at once), the spawn points of the saved
    /// players (pushed by the server from `players/*.dat`), and the tick of the last rebuild. A villager never claims a bed that is one of them.
    pub spawn_online: std::collections::HashSet<[i32; 3]>,
    pub spawn_saved: std::collections::HashSet<[i32; 3]>,
    pub spawn_at: Option<i64>,
    /// A4-2: the weddings' pairs and the birth visits.
    pub moments: chronicle::MomentRt,
    /// Alpha 5 (A5-0): the meeting area of each village (by village id) and the farmland list of each farmer (by entity id); runtime, never saved.
    pub plazas: std::collections::HashMap<i32, crate::world::vox::plaza::Plaza>,
    pub fields: std::collections::HashMap<u64, crate::world::vox::farm::Fields>,
    /// H1: the farmland cell a farmer is on its way to (cell -> (farmer entity id, world time the claim ends)); another farmer skips it.
    pub field_claims: std::collections::HashMap<[i32; 3], (u64, i64)>,
    /// H3: a guard's chase of its target (guard entity id -> (target entity id, the closest it got, the world time it last got closer)): a chase that stalls
    /// for `STALL_TICKS` is a target out of reach on foot (`world/vox/archers.rs`).
    pub bow_stall: std::collections::HashMap<u64, (u64, f64, i64)>,
    /// G2: the world time a guard last swapped bow and sword (guard entity id -> time): the swap waits `archers::WEAPON_HOLD` ticks.
    pub weapon_swap: std::collections::HashMap<u64, i64>,
    /// H4: the patrols' leaders, headings and member lists (`world/vox/patrols.rs`), and the villager queries made for those lists (a counter for the
    /// tests and benches, like `path_budget.searches`).
    /// Keyed by (the VOX village id, the patrol id; user 2026-11-17).
    pub squads: std::collections::HashMap<(i32, u8), SquadRt>,
    pub squad_queries: u64,
    /// H4: the VOX village id each guard (entity id) marches for: filled at the muster of its village, or once at its first step after a reload.
    pub squad_home: std::collections::HashMap<u64, i32>,
    /// A5-5: the animal each butcher (entity id) walks to for a visible cull (victim entity id).
    pub cull: std::collections::HashMap<u64, u64>,
    /// VOX fisher: each fisherman's (entity id) fishing spots and the stage of its throw (`world/vox/fisher.rs`); runtime, never saved.
    pub fishing: std::collections::HashMap<u64, crate::world::vox::fisher::Fishing>,
    /// AI-7: the fence gates villagers opened, closed again by `World::vox_gates_close` (behind the opener) and before a save or an unload.
    pub gates: Vec<crate::world::vox::gates::OpenGate>,
    /// K2/K3 (children): the chase targets, the play cap, the bed jumps and the held tokens (`kids::KidsRt`; caches, never saved).
    pub kids: kids::KidsRt,
    /// VOX-TACTICS hook: the guards' fight stances (`world/vox/tactics.rs`), runtime only.
    pub tactics: crate::world::vox::tactics::TacticsRt,
    /// VOX-THREATS: the live threats, their mobs, the awareness, the masons' claims (`world/vox/threat.rs`; never saved).
    pub threat: crate::world::vox::threat::ThreatRt,
    /// VOX-MOMENTS: the due village-life moments, the rain and harvest marks (`world/vox/moments.rs`; never saved).
    pub life: moments::LifeRt,
    /// Playtest 0.7.16 item 5: the one post each patrol (village id, patrol id) puts its gear on at, picked at the muster (`world/vox/patrols.rs`); runtime, never saved
    /// (a guard without an entry gears up at its own post).
    pub patrol_post: std::collections::HashMap<(i32, u8), [i32; 3]>,
    /// Playtest 0.7.16 item 6: the guards' alert of a village (village id -> (ends at, the cell of the attack)): an attack on a villager, a siege, a monster inside
    /// the village wake and arm the guards (`world/vox/guards.rs`); runtime, never saved.
    pub guard_alert: std::collections::HashMap<i32, (i64, (i32, i32, i32))>,
    /// VOX places (`world/vox/places.rs`): the seats of the meeting areas, held by the villagers; runtime, never saved.
    pub places: crate::world::vox::places::PlacesRt,
    /// AI-5 (M6): the stand cells the villagers claimed and the giving way (`world/vox/stand.rs`).
    pub stand: crate::world::vox::stand::StandRt,
    /// VOX-COMBAT (playtest 0.7.17): the gear commitment, the alert's sides, the door queue, the leash's shunned targets (`world/vox/combat.rs`; never saved).
    pub combat: crate::world::vox::combat::CombatRt,
    /// VOX-GUARD-DEFEND-2: the creepers and the infested houses of the villages, the retreats and the blast being recorded (`world/vox/menace.rs`; never saved).
    pub menace: crate::world::vox::menace::MenaceRt,
    /// VOX-DOOR-WARDEN: the guards holding the doors of houses with children during an alarm (`world/vox/warden.rs`; never saved).
    pub warden: crate::world::vox::warden::WardenRt,
    /// VOX-RALLY: the guards that joined a standing guard, the victory poses and the kills waiting for one (`world/vox/rally.rs`; never saved).
    pub rally: crate::world::vox::rally::RallyRt,
    /// VOX-GUARD-TACTICS: the archers' walks to a line of sight, the swordsmen's cover (`world/vox/vantage.rs`; never saved).
    pub vantage: crate::world::vox::vantage::VantageRt,
}

impl VoxRuntime {
    /// `covered_chunks` as the union of what every village flagged.
    pub fn rebuild_covered(&mut self) {
        self.covered_chunks = self.covered_by.values().flatten().copied().collect();
    }

    /// Tonight's coverage ends everywhere (the clock passed `guard.patrol-end`: a village whose dawn slot did not run leaves nothing behind).
    pub fn clear_covered(&mut self) {
        if !self.covered_by.is_empty() || !self.covered_chunks.is_empty() {
            self.covered_by.clear();
            self.covered_chunks.clear();
        }
    }
}

impl VoxWorld {
    pub fn new(cfg: Arc<VoxConfig>) -> Self {
        VoxWorld {
            cfg,
            villages: Vec::new(),
            kingdoms: Vec::new(),
            poi: PoiIndex::default(),
            stores: Default::default(),
            snap: Default::default(),
            dead: None,
            last_day_time: 0,
            skipped_night_day: -1,
            next_pass: 0,
            last_pass_day: -1,
            rt_synced: false,
            kills: Default::default(),
            chests: Default::default(),
            rt: VoxRuntime::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profession_table_matches_the_plan() {
        for p in Prof::ALL {
            assert_eq!(Prof::from_id(p.id()), Some(p));
        }
        // ids 0..=15 are the plan's table in order; 16 is the alpha-2 bandit; the Consul is 17
        for i in 0..18u8 {
            assert_eq!(Prof::ALL[i as usize].id(), i);
        }
        assert_eq!((Prof::from_id(16), Prof::from_id(17), Prof::from_id(18)), (Some(Prof::Bandit), Some(Prof::Consul), None));
        assert_eq!(Prof::Consul.workstation(), Some(218));
        assert_eq!(Prof::Librarian.workstation(), Some(116));
        assert_eq!((Prof::Butcher.workstation(), Prof::Mason.workstation()), (Some(209), Some(200)));
        assert_eq!(Prof::Guard.workstation(), Some(217));
        assert_eq!(Prof::for_workstation(208), Some(Prof::Armorer));
        assert_eq!(Prof::for_workstation(1), None);
        assert_eq!((Prof::Mason.family(), Prof::Nitwit.family(), Prof::Cleric.family()), (3, 5, 2));
        // every job site is the workstation of exactly one profession
        let mut seen = std::collections::BTreeSet::new();
        for p in Prof::ALL {
            if let Some(b) = p.workstation() {
                assert!(seen.insert(b), "{p:?}");
            }
        }
    }

    #[test]
    fn a_fresh_villager_is_an_unemployed_novice() {
        let v = VoxVillager::fresh(1);
        assert_eq!((v.prof, v.level, v.family, v.version), (Prof::Unemployed, 1, 1, crate::world::vox::nbt::VERSION as u8));
        assert!(v.offers.is_empty() && v.job.is_none());
    }
}
