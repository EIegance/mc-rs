//! VOX alpha 4, package A4-2 "Moments": the village chronicle (the Ledger's History tab), and the runtime state of the weddings and the birth visits.
//! Pure data and rules (no world access); `world/vox/events.rs` fills them. Spec: `U:/mcwt/reports/vox-alpha4-proposal.md` A4-2.
//!
//! A row is `{day, kind, arg, arg2}` (the wire form of `MCRS|Vox` History): no names, so nothing in it is private. [`kind`] says what happened; `arg` is the
//! profession id or the tier; `arg2` is the death cause (low 4 bits, [`cause`]) with the level 1..=5 in the high 4 bits for a death, and the level for a
//! level change. The village's heart (the gathering block) is never named in a row: the text of a wedding or a feast does not say where.

use super::config::VoxConfig;
use std::collections::HashMap;

/// The most rows a village keeps (the oldest go first).
pub const CAP: usize = 64;

/// A level change only gets a row from this level on (Journeyman): every villager's first steps would drown the rest of the history.
pub const LEVEL_ROW_MIN: i32 = 3;

/// The neighbours of a newborn: villagers whose bed is within this many blocks of the parents' home visit it.
pub const VISIT_RADIUS: i32 = 16;

/// `Row.kind` (the same values as `mc_net::vox_channel::history`; a test in `mc-server` keeps them equal).
pub mod kind {
    pub const DEATH: u8 = 0;
    pub const TIER: u8 = 1;
    pub const WEDDING: u8 = 2;
    pub const BIRTH: u8 = 3;
    pub const LEVEL_UP: u8 = 4;
    pub const LEVEL_DOWN: u8 = 5;
    pub const FUNERAL: u8 = 6;
    pub const FEAST: u8 = 7;
    pub const FESTIVAL: u8 = 8;
    pub const CONQUEST: u8 = 9;
}

/// The death causes (low 4 bits of `arg2` of a death row).
pub mod cause {
    pub const OTHER: u8 = 0;
    pub const ZOMBIE: u8 = 1;
    pub const PLAYER: u8 = 2;
    pub const FALL: u8 = 3;
    pub const FIRE: u8 = 4;
    pub const DROWNING: u8 = 5;
}

/// One line of a village's chronicle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub day: i32,
    pub kind: u8,
    pub arg: u8,
    pub arg2: u8,
}

/// Adds a row, dropping the oldest ones above [`CAP`].
pub fn push(rows: &mut Vec<Row>, row: Row) {
    rows.push(row);
    if rows.len() > CAP {
        let drop = rows.len() - CAP;
        rows.drain(..drop);
    }
}

/// The row of a death: profession id, level (1..=5; 0 unknown) and [`cause`].
pub fn death_row(day: i64, prof: u8, level: i32, cause: u8) -> Row {
    Row { day: day as i32, kind: kind::DEATH, arg: prof, arg2: (cause & 0x0F) | ((level.clamp(0, 5) as u8) << 4) }
}

/// The cause of a death row.
pub fn death_cause(r: &Row) -> u8 {
    r.arg2 & 0x0F
}

/// The level of a death row (0: unknown).
pub fn death_level(r: &Row) -> u8 {
    r.arg2 >> 4
}

/// The row of a level change to `level` (up) or from `level` (down), if the level is high enough to be worth one.
pub fn level_row(day: i64, up: bool, prof: u8, level: i32) -> Option<Row> {
    (level >= LEVEL_ROW_MIN).then_some(Row { day: day as i32, kind: if up { kind::LEVEL_UP } else { kind::LEVEL_DOWN }, arg: prof, arg2: level.clamp(0, 5) as u8 })
}

/// A row of a kind with no arguments (wedding, birth, feast, festival, funeral).
pub fn plain_row(day: i64, k: u8) -> Row {
    Row { day: day as i32, kind: k, arg: 0, arg2: 0 }
}

/// The save form: two ints per row (`day`, `kind << 16 | arg << 8 | arg2`).
pub fn pack(rows: &[Row]) -> Vec<i32> {
    rows.iter().flat_map(|r| [r.day, (i32::from(r.kind) << 16) | (i32::from(r.arg) << 8) | i32::from(r.arg2)]).collect()
}

/// The rows of a save (a broken tail is dropped; at most [`CAP`], the newest).
pub fn unpack(a: &[i32]) -> Vec<Row> {
    let mut rows: Vec<Row> = a.as_chunks::<2>().0.iter().map(|c| Row { day: c[0], kind: ((c[1] >> 16) & 0xFF) as u8, arg: ((c[1] >> 8) & 0xFF) as u8, arg2: (c[1] & 0xFF) as u8 }).collect();
    if rows.len() > CAP {
        rows.drain(..rows.len() - CAP);
    }
    rows
}

/// The newborn a village's neighbours visit at the next gather: the parents' home (their bed), and the world times the visit runs between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Birth {
    pub vid: i32,
    pub home: [i32; 3],
    pub from: i64,
    pub until: i64,
}

/// The runtime state of the moments (never saved: a reload forgets a visit and the names of a wedding's pair, not the wedding itself).
#[derive(Clone, Debug, Default)]
pub struct MomentRt {
    /// The visits to come or running.
    pub births: Vec<Birth>,
    /// The pair (entity ids) of the village's coming wedding: they stand in front and get the hearts.
    pub pairs: HashMap<i32, [u64; 2]>,
}

/// The first gather window that is not over at `now` (`tod` is the time of day): the visit's `[from, until)` in world time. A birth inside a running gather
/// is visited at once.
pub fn visit_window(now: i64, tod: i32, cfg: &VoxConfig) -> (i64, i64) {
    let day0 = now - i64::from(tod);
    let (mut from, mut until) = (day0 + i64::from(cfg.schedule_gather_start), day0 + i64::from(cfg.schedule_meal_start));
    if now >= until {
        from += 24_000;
        until += 24_000;
    }
    (from.max(now), until)
}

/// Whether a villager whose bed is at `bed` is a neighbour of the home (a horizontal distance of [`VISIT_RADIUS`] blocks, any height within 8).
pub fn is_neighbour(bed: [i32; 3], home: [i32; 3]) -> bool {
    let (dx, dy, dz) = (i64::from(bed[0] - home[0]), i64::from(bed[1] - home[1]), i64::from(bed[2] - home[2]));
    dx * dx + dz * dz <= i64::from(VISIT_RADIUS * VISIT_RADIUS) && dy.abs() <= 8
}

impl MomentRt {
    /// A birth to visit. At most 4 are kept per village (the newest).
    pub fn add_birth(&mut self, b: Birth) {
        self.births.push(b);
        let mut n = 0;
        for i in (0..self.births.len()).rev() {
            if self.births[i].vid == b.vid {
                n += 1;
                if n > 4 {
                    self.births.remove(i);
                }
            }
        }
    }

    /// The home to visit in the village `vid` now (the oldest visit that is running).
    pub fn visit_home(&self, vid: i32, now: i64) -> Option<[i32; 3]> {
        self.births.iter().find(|b| b.vid == vid && b.from <= now && now < b.until).map(|b| b.home)
    }

    /// Whether any visit is waiting or running (a villager's pick looks no further when none is).
    pub fn has_visits(&self) -> bool {
        !self.births.is_empty()
    }

    /// Drops the visits that are over.
    pub fn prune(&mut self, now: i64) {
        self.births.retain(|b| b.until > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chronicle_keeps_the_newest_64_rows() {
        let mut rows = Vec::new();
        for d in 0..70 {
            push(&mut rows, plain_row(d, kind::FEAST));
        }
        assert_eq!(rows.len(), CAP);
        assert_eq!((rows[0].day, rows[CAP - 1].day), (6, 69));
    }

    #[test]
    fn rows_round_trip_through_the_save_form_and_a_broken_tail_is_dropped() {
        let rows = vec![death_row(41, 1, 3, cause::ZOMBIE), plain_row(44, kind::WEDDING), level_row(50, true, 4, 5).unwrap()];
        assert_eq!(unpack(&pack(&rows)), rows);
        let mut a = pack(&rows);
        a.push(9);
        assert_eq!(unpack(&a), rows);
        assert!(unpack(&[]).is_empty());
        let d = death_row(41, 1, 3, cause::FIRE);
        assert_eq!((death_cause(&d), death_level(&d)), (cause::FIRE, 3));
    }

    #[test]
    fn only_high_levels_get_a_row() {
        assert!(level_row(1, true, 1, 2).is_none());
        assert_eq!(level_row(1, false, 1, 3).map(|r| r.kind), Some(kind::LEVEL_DOWN));
    }

    #[test]
    fn a_visit_runs_in_the_next_gather_window_and_asks_the_neighbours_only() {
        let c = VoxConfig::default();
        // born in the morning: today's gather; born after it: tomorrow's
        let (f, u) = visit_window(24_000 * 3 + 1_000, 1_000, &c);
        assert_eq!((f, u), (24_000 * 3 + c.schedule_gather_start as i64, 24_000 * 3 + c.schedule_meal_start as i64));
        let (f2, _) = visit_window(24_000 * 3 + 12_000, 12_000, &c);
        assert_eq!(f2, 24_000 * 4 + c.schedule_gather_start as i64);
        // born inside the window: at once
        let mid = 24_000 * 3 + c.schedule_gather_start as i64 + 50;
        assert_eq!(visit_window(mid, c.schedule_gather_start + 50, &c).0, mid);
        assert!(is_neighbour([10, 64, 10], [20, 64, 20]));
        assert!(!is_neighbour([10, 64, 10], [40, 64, 10]));
        assert!(!is_neighbour([10, 90, 10], [12, 64, 10]));
    }

    #[test]
    fn visits_expire_and_a_village_keeps_four() {
        let mut rt = MomentRt::default();
        for i in 0..6 {
            rt.add_birth(Birth { vid: 1, home: [i, 64, 0], from: 100, until: 200 });
        }
        rt.add_birth(Birth { vid: 2, home: [0, 64, 0], from: 100, until: 150 });
        assert_eq!(rt.births.iter().filter(|b| b.vid == 1).count(), 4);
        assert_eq!(rt.visit_home(1, 99), None);
        assert_eq!(rt.visit_home(2, 120), Some([0, 64, 0]));
        rt.prune(160);
        assert_eq!(rt.visit_home(2, 120), None);
        assert!(rt.has_visits());
        rt.prune(300);
        assert!(!rt.has_visits());
    }
}
