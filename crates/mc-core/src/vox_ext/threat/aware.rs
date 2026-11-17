//! Who knows about a threat, and who rings the bell (pure). `docs/extensions/villagers/THREATS.md` section 3.
//!
//! Status: NOT compiled, NOT run.
//!
//! User 2026-11-17 (final): the alarm is not automatic.
//! * Only the CONSUL rings the bell, and the PLAYER. Nobody else: not a guard, not a villager. No Consul (dead, away, cut off, asleep and nobody
//!   came for him) = no bell until the player rings it; the village learns house by house, when the threat is at each door.
//! * A villager that SEES a threat (or is hit) runs to safety by itself: home, indoors, the vanilla panic. It rings nothing and fetches nobody.
//! * A guard fights what it sees. ONE guard, the first to spot a threat that is still far, runs to the Consul instead (to his door at night) and
//!   then back to the fight: that is how a sleeping Consul learns. Guards never ring.
//! * Spotting is by sight only. There is no sound and no text.

/// How long the rung alarm lasts without a new ring (ticks), and the look-around after a false ring.
pub const ALARM_TICKS: i64 = 2400;
pub const LOOK_TICKS: i64 = 160;
/// How far a watcher sees a threat's anchor: from a high post (3+ above the ground around), on the ground, and both at night.
pub const RANGE_HIGH: i32 = 48;
pub const RANGE_GROUND: i32 = 24;
pub const NIGHT_PCT: i32 = 60;
/// How near a monster must be for a civilian to notice it by itself (with line of sight); a hit always counts.
pub const CIVILIAN_RANGE: i32 = 10;
/// A guard fetches the Consul only when the enemy is still at least this far (else it fights), and the Consul is at most this far.
pub const FETCH_MIN_ENEMY: f64 = 12.0;
pub const FETCH_MAX_CONSUL: f64 = 64.0;
/// The watchers' look: every this many ticks, staggered by the guard's hash, and only while a threat anchor exists within `ANCHOR_RANGE` of the
/// village's edge. No anchor = no look = zero cost.
pub const LOOK_EVERY: i64 = 40;
pub const ANCHOR_RANGE: i32 = 64;

/// The village's awareness (runtime: `VoxRuntime`; a reload starts Quiet, and a threat that is still there is simply spotted again).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Aware {
    /// Nobody of note knows. Villagers keep their schedule; each reacts for itself to what it sees.
    #[default]
    Quiet,
    /// The Consul knows (he saw it, was hit, or a guard reached him) and is on his way to the bell. `fetcher`: the guard (entity id) that went
    /// for him, 0 if none was needed.
    Spotted { since: i64, fetcher: u64 },
    /// The bell rang: today's alarm behaviour for everyone (home, doors shut, the guards to the wall on the threat's side).
    Rung { until: i64, side: u8 },
}

/// The range (blocks) at which a watcher sees an anchor.
pub fn spot_range(high_post: bool, night: bool) -> i32 {
    let r = if high_post { RANGE_HIGH } else { RANGE_GROUND };
    if night {
        r * NIGHT_PCT / 100
    } else {
        r
    }
}

/// Whether the watcher sees it: in range, and the line of sight (asked only when in range: `los` is the expensive part).
pub fn sees(dist2: f64, range: i32, los: impl FnOnce() -> bool) -> bool {
    dist2 <= (range as f64) * (range as f64) && los()
}

/// What a guard that has just spotted a threat does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardMove {
    /// The attack goal and the tactics, as before.
    Fight,
    /// Run to the Consul (his bed's door at night), then `Fight`.
    Fetch,
}

/// `enemy_dist`: to the nearest threat mob or the anchor. `consul_dist`: `None` when the village has no living, loaded Consul.
/// `consul_knows`: the awareness is already `Spotted` or `Rung`. `fetch_taken`: another guard is already on the way.
pub fn guard_move(enemy_dist: f64, consul_dist: Option<f64>, consul_knows: bool, fetch_taken: bool, on_wall: bool) -> GuardMove {
    let far = enemy_dist >= FETCH_MIN_ENEMY;
    match consul_dist {
        Some(d) if far && !consul_knows && !fetch_taken && !on_wall && d <= FETCH_MAX_CONSUL => GuardMove::Fetch,
        _ => GuardMove::Fight,
    }
}

/// What the Consul does about a threat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsulStep {
    /// He does not know: his day goes on (asleep, at the Ledger, at the gathering).
    Unaware,
    /// Run to the bell (the alarm pace; a class-0 pick that cuts into anything, sleep included).
    ToBell,
    /// At the rope: ring (the arm on the rope, the bell swings; the awareness becomes `Rung`).
    Ring,
    /// He knows and cannot get there (the walk gave up: walled off, monsters between) or is hurt: he runs home like anyone. No bell.
    Hide,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ConsulFacts {
    pub knows: bool,
    /// Distance to the bell's stand cell; `None`: no bell.
    pub bell_dist: Option<f64>,
    /// The walk to the bell was given up (`walk::unreach`), and his health is below 35 %.
    pub unreachable: bool,
    pub wounded: bool,
    pub already_rung: bool,
}

pub fn consul_step(f: &ConsulFacts) -> ConsulStep {
    if !f.knows || f.already_rung {
        return ConsulStep::Unaware;
    }
    match f.bell_dist {
        None => ConsulStep::Hide,
        Some(_) if f.unreachable || f.wounded => ConsulStep::Hide,
        Some(d) if d <= 2.0 => ConsulStep::Ring,
        Some(_) => ConsulStep::ToBell,
    }
}

/// What a ring of the bell does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    /// The full alarm.
    Alarm,
    /// A player rang with nothing there: villagers near the bell stop and look around for `LOOK_TICKS`, then go on. Guards come once a day.
    LookAround,
    /// A second false ring the same day: nobody turns a head.
    Ignored,
    /// Not a ring that counts (a villager's morning bell, a child): today's bell behaviour, no alarm.
    Plain,
}

/// `threat_near`: a threat is in its Tell or Strike with its anchor within `ANCHOR_RANGE`, or any monster is inside the radius (the ordinary
/// night zombie: the same rule, so there is one alarm). `false_rings_today`: by players.
pub fn ring(by_player: bool, by_consul_alarm: bool, threat_near: bool, false_rings_today: u8) -> Ring {
    if by_consul_alarm || (by_player && threat_near) {
        Ring::Alarm
    } else if !by_player {
        Ring::Plain
    } else if false_rings_today == 0 {
        Ring::LookAround
    } else {
        Ring::Ignored
    }
}

/// The awareness after a tick's facts. `consul_learned`: he saw it, was hit, or the fetcher reached him this tick.
pub fn step(a: Aware, now: i64, consul_learned: bool, rang: Option<u8>, fetcher: u64) -> Aware {
    if let Some(side) = rang {
        return Aware::Rung { until: now + ALARM_TICKS, side };
    }
    match a {
        Aware::Quiet if consul_learned => Aware::Spotted { since: now, fetcher },
        Aware::Rung { until, .. } if now >= until => Aware::Quiet,
        // a Consul who knew and hid: after an alarm's length the village is "quiet" again and may spot afresh
        Aware::Spotted { since, .. } if now - since >= ALARM_TICKS => Aware::Quiet,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_consul_and_the_player_ring() {
        assert_eq!(ring(false, true, true, 0), Ring::Alarm);
        assert_eq!(ring(true, false, true, 3), Ring::Alarm);
        assert_eq!(ring(false, false, true, 0), Ring::Plain, "a villager at the rope during a siege is not an alarm");
        assert_eq!(ring(true, false, false, 0), Ring::LookAround);
        assert_eq!(ring(true, false, false, 1), Ring::Ignored);
    }

    #[test]
    fn the_consul_rings_only_if_he_knows_and_can_reach() {
        let f = ConsulFacts { knows: true, bell_dist: Some(30.0), ..Default::default() };
        assert_eq!(consul_step(&ConsulFacts { knows: false, ..f }), ConsulStep::Unaware);
        assert_eq!(consul_step(&f), ConsulStep::ToBell);
        assert_eq!(consul_step(&ConsulFacts { bell_dist: Some(1.5), ..f }), ConsulStep::Ring);
        assert_eq!(consul_step(&ConsulFacts { unreachable: true, ..f }), ConsulStep::Hide);
        assert_eq!(consul_step(&ConsulFacts { wounded: true, ..f }), ConsulStep::Hide);
        assert_eq!(consul_step(&ConsulFacts { bell_dist: None, ..f }), ConsulStep::Hide);
        assert_eq!(consul_step(&ConsulFacts { already_rung: true, ..f }), ConsulStep::Unaware);
    }

    #[test]
    fn one_guard_fetches_and_only_when_it_makes_sense() {
        assert_eq!(guard_move(30.0, Some(20.0), false, false, false), GuardMove::Fetch);
        assert_eq!(guard_move(30.0, Some(20.0), false, true, false), GuardMove::Fight, "one fetcher");
        assert_eq!(guard_move(30.0, Some(20.0), true, false, false), GuardMove::Fight, "he knows already");
        assert_eq!(guard_move(6.0, Some(20.0), false, false, false), GuardMove::Fight, "the enemy is here");
        assert_eq!(guard_move(30.0, None, false, false, false), GuardMove::Fight, "no Consul: no bell");
        assert_eq!(guard_move(30.0, Some(20.0), false, false, true), GuardMove::Fight, "a wall archer stays on the wall");
        assert_eq!(guard_move(30.0, Some(90.0), false, false, false), GuardMove::Fight);
    }

    #[test]
    fn sight() {
        assert_eq!((spot_range(true, false), spot_range(false, false), spot_range(true, true), spot_range(false, true)), (48, 24, 28, 14));
        assert!(sees(100.0, 24, || true) && !sees(100.0, 24, || false));
        assert!(!sees(900.0, 24, || panic!("the line of sight is not asked out of range")));
    }

    #[test]
    fn the_state_machine() {
        let a = step(Aware::Quiet, 100, false, None, 0);
        assert_eq!(a, Aware::Quiet);
        let a = step(a, 120, true, None, 7);
        assert_eq!(a, Aware::Spotted { since: 120, fetcher: 7 });
        let a = step(a, 300, false, Some(3), 0);
        assert_eq!(a, Aware::Rung { until: 300 + ALARM_TICKS, side: 3 });
        assert_eq!(step(a, 300 + ALARM_TICKS, false, None, 0), Aware::Quiet);
        // the player rings from Quiet
        assert!(matches!(step(Aware::Quiet, 5, false, Some(0), 0), Aware::Rung { .. }));
        // a Consul who hid
        assert_eq!(step(Aware::Spotted { since: 0, fetcher: 0 }, ALARM_TICKS, false, None, 0), Aware::Quiet);
    }
}
