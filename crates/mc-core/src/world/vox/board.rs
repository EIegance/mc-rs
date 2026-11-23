//! VOX-FIGHT-RB23: the village threat board (combat rebuild slice 3; `vox-combat-review.md` 4.1 / 4.2, spec in `docs/extensions/villagers/COMBAT-BENCH.md`
//! "Threat board"). Overhaul only (`self.vox` is `None` otherwise, nothing here is reached); no setting.
//!
//! One board per loaded village with a monster in its box, rebuilt every [`super::menace::SCAN_EVERY`] ticks from the menace scan's own monster query (one more
//! query, for the village's villagers, only when there is a monster): the threats (where, what, whom they hunt, whether they are at the villagers, whether a swordsman
//! found no way to them: `BowOnly`), the village's guards, and one assignment of guards to threats, greedy by urgency and arrival:
//!
//! 1. a guard with its target at its feet (the `Contact` rule) keeps it;
//! 2. the threats at the villagers first, the one nearest a villager first; then the others, the one nearest a guard first;
//! 3. round one gives each threat its nearest able guard (a guard's current target is [`ASSIGN_HYST`] blocks nearer), round two fills the shares (`combat::caps`);
//! 4. a creeper or a `BowOnly` threat only goes to a guard with a bow kit, and pulls the nearest one of the village whatever its distance (user 2026-11-23).
//!
//! The guards read it in their choice (`combat.rs`): the assigned threat is [`ASSIGNED_BONUS`] blocks cheaper, the shares are counted from the board (only guards
//! within [`ARRIVE_COUNT`] of a threat fill it), and the spread check hands a target over when the board assigns another one. No Random draw.

use super::combat::{caps, CONTACT_DY, CONTACT_HOLD, GUARD_RADIUS, UNREACH_MON_MOVE};
use super::*;
use crate::vox_ext::types::{duty, flag};

/// Blocks a guard's current target is nearer in the assignment (it changes only for a clear gain).
pub const ASSIGN_HYST: f64 = 8.0;
/// Blocks the assigned threat is cheaper in the guard's own choice (a monster at its feet that is after it, `combat::CONTACT_BONUS`, still comes first).
pub const ASSIGNED_BONUS: f64 = 40.0;
/// A guard fills a threat's share only within this many blocks of it (a far guard is no help yet: review R3).
pub const ARRIVE_COUNT: f64 = 20.0;

/// One monster of a village's box.
#[derive(Clone, Debug, PartialEq)]
pub struct Threat {
    pub id: u64,
    pub pos: [f64; 3],
    pub kind: MobKind,
    /// Its own target.
    pub hunts: Option<u64>,
    pub near_villager: bool,
    pub near_child: bool,
    /// Blocks (flat) to the nearest villager (`f64::MAX` with none).
    pub vill_d: f64,
    /// A swordsman's path search found no way to it (`combat.unreach`, valid while it stays put): only a bow reaches it.
    pub bow_only: bool,
}

/// One guard of the village.
#[derive(Clone, Debug, PartialEq)]
pub struct BGuard {
    pub id: u64,
    pub pos: [f64; 3],
    /// A bow kit in its post store (`flag::ARCHER`): it may take creepers and `BowOnly` threats.
    pub kit: bool,
    /// The bow in its hand now (it fills the archers' share).
    pub bow: bool,
    pub target: Option<u64>,
    /// Its detection range.
    pub range: f64,
}

/// The board of one village (`rec`: its VOX record).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub rec: usize,
    pub threats: Vec<Threat>,
    pub guards: Vec<BGuard>,
    /// (guard, threat).
    pub assign: Vec<(u64, u64)>,
}

impl Board {
    /// The threat assigned to guard `g`.
    pub fn assigned(&self, g: u64) -> Option<u64> {
        self.assign.iter().find(|a| a.0 == g).map(|a| a.1)
    }

    /// The guards other than `me` on threat `t` (assigned to it, or with it as target and no assignment) within [`ARRIVE_COUNT`] of it: (swordsmen, bows).
    pub fn on(&self, t: &Threat, me: u64) -> (u32, u32) {
        let mut c = (0, 0);
        for g in self.guards.iter().filter(|g| g.id != me) {
            let on = match self.assigned(g.id) {
                Some(a) => a == t.id,
                None => g.target == Some(t.id),
            };
            if on && flat(g.pos, t.pos) <= ARRIVE_COUNT && (g.pos[1] - t.pos[1]).abs() <= ARRIVE_COUNT {
                if g.bow {
                    c.1 += 1;
                } else {
                    c.0 += 1;
                }
            }
        }
        c
    }
}

fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// The assignment of a board (its threats and guards filled): see the file's head. `unreach(g, t)`: guard `g` found no path to `t`.
pub fn assign(threats: &[Threat], guards: &[BGuard], unreach: impl Fn(u64, u64) -> bool) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    let mut free: Vec<usize> = Vec::new();
    // 1. the target at its feet
    for (i, g) in guards.iter().enumerate() {
        let feet = g.target.and_then(|t| threats.iter().find(|x| x.id == t)).filter(|t| flat(g.pos, t.pos) <= CONTACT_HOLD && (g.pos[1] - t.pos[1]).abs() < CONTACT_DY);
        match feet {
            Some(t) => out.push((g.id, t.id)),
            None => free.push(i),
        }
    }
    // 2. the order: at the villagers first (the nearest to one first), then the nearest to a guard
    let near_guard = |t: &Threat| guards.iter().map(|g| flat(g.pos, t.pos)).fold(f64::MAX, f64::min);
    let mut order: Vec<(bool, f64, u64, usize)> = threats.iter().enumerate().map(|(i, t)| {
        let urgent = t.near_villager || t.near_child;
        (!urgent, if urgent { t.vill_d } else { near_guard(t) }, t.id, i)
    }).collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let able = |g: &BGuard, t: &Threat| {
        let bow_only = t.kind == MobKind::Creeper || t.bow_only;
        if bow_only {
            // (a creeper or a monster only a bow reaches: a guard with a kit, at any distance in the board, no path needed: the nearest is pulled)
            return g.kit;
        }
        let d = flat(g.pos, t.pos);
        d <= g.range && !unreach(g.id, t.id)
    };
    let share = |t: &Threat| {
        let c = caps(t.kind);
        (c.0 + c.1) as usize
    };
    let count = |out: &[(u64, u64)], t: u64| out.iter().filter(|a| a.1 == t).count();
    // 3. round one: each threat its nearest able guard; round two: the shares
    for round in 0..2 {
        for &(_, _, tid, ti) in &order {
            let t = &threats[ti];
            let want = if round == 0 { 1 } else { share(t) };
            while count(&out, tid) < want {
                let best = free
                    .iter()
                    .enumerate()
                    .filter(|(_, &gi)| able(&guards[gi], t))
                    .map(|(k, &gi)| {
                        let g = &guards[gi];
                        let cost = flat(g.pos, t.pos) - if g.target == Some(tid) { ASSIGN_HYST } else { 0.0 };
                        (cost, g.id, k)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let Some((_, gid, k)) = best else { break };
                free.remove(k);
                out.push((gid, tid));
            }
        }
    }
    out
}

impl World {
    /// The VOX record of a villager's village: the vanilla lookup's, else the record around its post or bell (`combat.rs` `vox_guard_rec`).
    pub(in crate::world) fn vox_rec_of_villager(&self, vil: &crate::village::VillagerState) -> Option<usize> {
        if let Some(ri) = vil.village.and_then(|a| self.vox_rec_of_arena(a)) {
            return Some(ri);
        }
        let v = vil.vox.as_deref().filter(|v| v.prof == Prof::Guard)?;
        let p = v.job.or(v.bell)?;
        let vox = self.vox.as_ref()?;
        vox.villages.iter().position(|r| {
            let (dx, dz) = (i64::from(p[0] - r.center.0), i64::from(p[2] - r.center.2));
            let lim = i64::from(r.radius + 16);
            dx * dx + dz * dz <= lim * lim
        })
    }

    /// The boards (the menace scan, every `SCAN_EVERY` ticks): `mons` holds each village's monsters from the scan's query (arena index, box, monsters).
    pub(in crate::world) fn vox_board_build(&mut self, mons: Vec<(usize, Aabb, Vec<(u64, [f64; 3], MobKind, Option<u64>)>)>) {
        let now = self.time;
        let mut boards: Vec<Board> = Vec::new();
        for (a, b, ms) in mons {
            let Some(rec) = self.vox_rec_of_arena(a) else { continue };
            if ms.is_empty() || boards.iter().any(|x| x.rec == rec) {
                continue;
            }
            let Some(vox) = self.vox.as_ref() else { return };
            let cfg = vox.cfg.clone();
            let mut guards: Vec<BGuard> = Vec::new();
            let mut folk: Vec<(u64, [f64; 3], bool)> = Vec::new();
            let mut cands: Vec<(u64, [f64; 3], bool, bool, Option<u64>, f64, bool)> = Vec::new();
            self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
                let Entity::PathMob(o) = en else { return };
                if o.base.removed || o.living.health <= 0.0 || o.kind != MobKind::Villager {
                    return;
                }
                let p = [o.base.x, o.base.y, o.base.z];
                match o.vil.vox.as_deref() {
                    Some(v) if v.prof == Prof::Guard && !v.bandit => {
                        // (a guard on duty or fighting; one out on its patrol is its leader's)
                        if v.duty == duty::ON || o.mob.attack_target.is_some() {
                            let bow = o.living.equipment[0].as_ref().is_some_and(|s| s.id == super::fletcher::BOW);
                            cands.push((id, p, v.flags & flag::ARCHER != 0, bow, o.mob.attack_target, o.living.follow_range(), self.vox_out_on_patrol(&cfg, v)));
                        }
                    }
                    Some(v) if v.bandit => {}
                    _ => folk.push((id, p, o.age < 0)),
                }
            });
            let vox = self.vox.as_ref().expect("vox");
            for (id, p, kit, bow, target, range, patrol) in cands {
                if patrol || vox.rt.assign.contains_key(&id) {
                    continue;
                }
                let mine = match self.entity_map.get(&id) {
                    Some(Entity::PathMob(o)) => self.vox_rec_of_villager(&o.vil) == Some(rec),
                    _ => false,
                };
                if mine {
                    guards.push(BGuard { id, pos: p, kit, bow, target, range });
                }
            }
            if guards.is_empty() {
                continue;
            }
            let combat = &vox.rt.combat;
            let r2 = GUARD_RADIUS * GUARD_RADIUS;
            let threats: Vec<Threat> = ms
                .into_iter()
                .map(|(id, p, kind, hunts)| {
                    let near = |child: bool| folk.iter().any(|(f, q, c)| (!child || *c) && (Some(*f) == hunts || ((q[0] - p[0]).powi(2) + (q[2] - p[2]).powi(2) <= r2 && (q[1] - p[1]).abs() < 3.0)));
                    let vill_d = folk.iter().map(|(_, q, _)| flat(*q, p)).fold(f64::MAX, f64::min);
                    let bow_only = combat.unreach.iter().any(|((_, m), u)| *m == id && u.0 > now && (u.1[0] - p[0]).powi(2) + (u.1[1] - p[1]).powi(2) + (u.1[2] - p[2]).powi(2) <= UNREACH_MON_MOVE * UNREACH_MON_MOVE);
                    Threat {
                        id,
                        pos: p,
                        kind,
                        hunts,
                        near_villager: near(false) || combat.hit_villager.get(&id).is_some_and(|u| *u > now),
                        near_child: near(true) || vox.rt.menace.house_mobs.contains(&id),
                        vill_d,
                        bow_only,
                    }
                })
                .collect();
            let unreach = |g: u64, t: u64| combat.unreach.get(&(g, t)).is_some_and(|u| u.0 > now);
            let assign = assign(&threats, &guards, unreach);
            boards.push(Board { rec, threats, guards, assign });
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.combat.boards = boards;
        }
    }

    /// The board guard `id` is on.
    pub(in crate::world) fn vox_board_of(&self, id: u64) -> Option<&Board> {
        if !super::combat::ab::on(super::combat::ab::BOARD) {
            return None;
        }
        self.vox.as_ref()?.rt.combat.boards.iter().find(|b| b.guards.iter().any(|g| g.id == id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u64, x: f64, vill_d: f64) -> Threat {
        Threat { id, pos: [x, 61.0, 0.0], kind: MobKind::Zombie, hunts: None, near_villager: vill_d < 99.0, near_child: false, vill_d, bow_only: false }
    }

    fn g(id: u64, x: f64) -> BGuard {
        BGuard { id, pos: [x, 61.0, 0.0], kit: false, bow: false, target: None, range: 44.0 }
    }

    #[test]
    fn the_threat_nearest_the_villagers_gets_the_first_guard_and_every_threat_one_before_any_gets_two() {
        // guards on the east side, zombies 15 east (far from the folk) and 28 west (13 from the folk)
        let threats = [t(10, 21.5, 30.0), t(11, -21.5, 13.0), t(12, -22.5, 14.0)];
        let guards = [g(1, 6.5), g(2, 6.0), g(3, 7.0)];
        let a = assign(&threats, &guards, |_, _| false);
        let of = |th: u64| a.iter().filter(|x| x.1 == th).count();
        assert_eq!((of(10), of(11), of(12)), (1, 1, 1), "one each: {a:?}");
        // the west zombie nearest the folk took the guard nearest to it
        assert_eq!(a.iter().find(|x| x.1 == 11).map(|x| x.0), Some(2));
    }

    #[test]
    fn a_guard_keeps_the_monster_at_its_feet_and_its_target_against_a_small_gain() {
        let threats = [t(10, 3.0, 99.0), t(11, -10.0, 99.0)];
        let mut a1 = g(1, 0.0);
        a1.target = Some(11);
        let mut a2 = g(2, -2.0);
        a2.target = Some(10);
        // guard 1 is 3 blocks from 10 and 10 from 11 (its target): 11 - 8 = 2 < 3, it keeps 11; guard 2 is 5 from 10 (its target)
        let a = assign(&threats, &[a1.clone(), a2.clone()], |_, _| false);
        assert!(a.contains(&(1, 11)) && a.contains(&(2, 10)), "{a:?}");
        // at its feet (3 blocks): kept whatever else
        let mut a3 = g(3, 0.5);
        a3.target = Some(10);
        let a = assign(&threats, &[a3], |_, _| false);
        assert_eq!(a, vec![(3, 10)]);
    }

    #[test]
    fn a_creeper_or_a_monster_only_a_bow_reaches_pulls_the_nearest_bow_guard_from_afar() {
        let mut sk = t(10, 0.0, 99.0);
        sk.bow_only = true;
        let mut far_bow = g(2, 60.0);
        far_bow.kit = true;
        let near_sword = g(1, 3.0);
        let a = assign(&[sk.clone()], &[near_sword.clone(), far_bow.clone()], |_, _| false);
        assert_eq!(a, vec![(2, 10)], "the bow guard 60 blocks off is pulled, the swordsman is not sent");
        let mut cr = t(11, 0.0, 99.0);
        cr.kind = MobKind::Creeper;
        let a = assign(&[cr], &[near_sword], |_, _| false);
        assert!(a.is_empty(), "no swordsman on a creeper");
        // a guard that found no path to a zombie is not sent to it
        let a = assign(&[t(12, 5.0, 99.0)], &[g(1, 0.0)], |g, t| (g, t) == (1, 12));
        assert!(a.is_empty());
    }
}
