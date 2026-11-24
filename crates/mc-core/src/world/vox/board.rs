//! VOX-FIGHT-RB23: the village threat board (combat rebuild slice 3; `vox-combat-review.md` 4.1 / 4.2, spec in `docs/extensions/villagers/COMBAT-BENCH.md`
//! "Threat board"). Overhaul only (`self.vox` is `None` otherwise, nothing here is reached); no setting.
//!
//! One board per loaded village with a monster in its box, rebuilt every [`super::menace::SCAN_EVERY`] ticks from the menace scan's own monster query (one more
//! query, for the village's villagers, only when there is a monster): the threats (where, what, whom they hunt, whether they are at the villagers, whether a swordsman
//! found no way to them: `BowOnly`), the village's guards, and one assignment of guards to threats, greedy by urgency and arrival:
//!
//! 1. a guard keeps the threat it fights: the assignment changes only where a threat has nobody (few target switches);
//! 2. the order: the threats only a bow reaches, then by the way to the villagers (the one nearest a villager first), then the others (nearest a guard first);
//! 3. round one gives each threat with nobody its nearest able guard: a free one, or ([`DONOR_COST`] blocks dearer) one that is not at its own threat's feet and
//!    whose threat has a second guard, or is [`DONOR_GAIN`] blocks further from the villagers; round two lets the free guards fill the shares (`combat::caps`);
//! 4. a creeper or a `BowOnly` threat only goes to a guard with a bow kit, and pulls the nearest one of the village whatever its distance and whatever (not at its
//!    feet) it fights (user 2026-11-23).
//!
//! The guards read it in their choice (`combat.rs`): the assigned threat is [`ASSIGNED_BONUS`] blocks cheaper, the shares are counted from the board (only guards
//! within [`ARRIVE_COUNT`] of a threat fill it), and the spread check hands a target over when the board assigns another one. No Random draw.

use super::combat::{caps, CONTACT_DY, CONTACT_HOLD, GUARD_RADIUS, HOME_MARGIN, LEASH_SLACK, UNREACH_MON_MOVE};
use super::*;
use crate::vox_ext::types::{duty, flag};

/// Blocks a guard already on a threat is dearer than a free one when a threat with nobody takes a guard.
pub const DONOR_COST: f64 = 4.0;
/// A guard alone on its threat leaves it for a threat with nobody only when that one is this many blocks nearer the villagers.
pub const DONOR_GAIN: f64 = 8.0;
/// Blocks the assigned threat is cheaper in the guard's own choice (a monster at its feet that is after it, `combat::CONTACT_BONUS`, still comes first).
pub const ASSIGNED_BONUS: f64 = 40.0;
/// A guard fills a threat's share only within this many blocks of it (a far guard is no help yet: review R3).
pub const ARRIVE_COUNT: f64 = 20.0;
/// VOX-FIGHT-RB23B: a failed path search makes a monster `bow_only` only when the guard searched from within this many blocks (flat) of it: a far search fails
/// on its node budget, not on the ground (A4: zombies 28 blocks off on flat ground counted as out of a sword's reach, and the board moved guards off them).
pub const BOW_ONLY_NEAR: f64 = 16.0;

/// One monster of the scan: (id, feet, kind, its own target).
pub type Mon = (u64, [f64; 3], MobKind, Option<u64>);
/// One village's monsters from the scan: (arena index, box, monsters).
pub type VillageMons = (usize, Aabb, Vec<Mon>);
/// A guard found in a board's box: (id, feet, kit, bow in hand, target, range, out on patrol).
type GuardRow = (u64, [f64; 3], bool, bool, Option<u64>, f64, bool);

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
    /// VOX-FIGHT-RB23B: blocks (flat) it stands beyond the guards' leash of a new target (`combat::HOME_MARGIN` past the village record's radius; 0 or less: within).
    /// The board gives no guard a threat its pick may not take (a siege wave still outside drew guards to it and off again); a kept one has `LEASH_SLACK` more.
    pub leash_out: f64,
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

/// The assignment of a board (its threats and guards filled): see the file's head. `unreach(g, t)`: guard `g` found no path to `t`. `prev`: the assignment of the
/// board before (VOX-FIGHT-RB23B, the commitment: a guard keeps the threat the board gave it while it still may take it, though its target is still the old one).
pub fn assign(threats: &[Threat], guards: &[BGuard], prev: &[(u64, u64)], unreach: impl Fn(u64, u64) -> bool) -> Vec<(u64, u64)> {
    let bow_need = |t: &Threat| t.kind == MobKind::Creeper || t.bow_only;
    let able = |g: &BGuard, t: &Threat| {
        if t.leash_out > 0.0 {
            return false;
        }
        if bow_need(t) {
            // (a creeper or a monster only a bow reaches: a guard with a kit, no path needed: the nearest is pulled. Review 1124 #2: within its detection range -
            // beyond it the pick took it and the target goal dropped it again every 3 ticks, a path search each time)
            return g.kit && flat(g.pos, t.pos) <= g.range;
        }
        flat(g.pos, t.pos) <= g.range && !unreach(g.id, t.id)
    };
    let at_feet = |g: &BGuard, t: &Threat| flat(g.pos, t.pos) <= CONTACT_HOLD && (g.pos[1] - t.pos[1]).abs() < CONTACT_DY;
    // 1. a guard keeps the threat it fights (the assignment changes only where a threat has nobody; its own pick found the way, whatever another search said)
    // (VOX-FIGHT-RB23B: the board's own assignment before holds - the guard hands its old target over at its next spread check - unless the target is at its feet)
    let mut on: Vec<Option<usize>> = guards
        .iter()
        .map(|g| {
            // (review 1124 #7: a bow-only verdict is another guard's search: a swordsman that did not fail its own keeps its target; a creeper never)
            let tgt = g.target.and_then(|t| threats.iter().position(|x| x.id == t)).filter(|&ti| {
                let x = &threats[ti];
                g.kit || x.kind != MobKind::Creeper && (!x.bow_only || !unreach(g.id, x.id))
            });
            if tgt.is_some_and(|ti| at_feet(g, &threats[ti])) {
                return tgt;
            }
            let kept = prev.iter().find(|a| a.0 == g.id).and_then(|a| threats.iter().position(|x| x.id == a.1)).filter(|&ti| {
                let t = &threats[ti];
                t.leash_out <= f64::from(LEASH_SLACK) && able(g, &Threat { leash_out: 0.0, ..t.clone() })
            });
            kept.or(tgt)
        })
        .collect();
    // 2. the order: what only a bow reaches first, then the nearest to a villager, then (no villager in the box) the nearest to a guard
    let near_guard = |t: &Threat| guards.iter().map(|g| flat(g.pos, t.pos)).fold(f64::MAX, f64::min);
    let mut order: Vec<(u8, f64, u64, usize)> = threats
        .iter()
        .enumerate()
        .map(|(i, t)| {
            // (the urgency of a threat is its way to the villagers: the nearest to one first, wherever it is now headed; with no villager near, the nearest to a guard)
            let rank = if bow_need(t) { 0 } else if t.vill_d < f64::MAX { 1 } else { 2 };
            (rank, if rank == 1 { t.vill_d } else { near_guard(t) }, t.id, i)
        })
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let count = |on: &[Option<usize>], ti: usize| on.iter().filter(|o| **o == Some(ti)).count();
    // 3. round one: a threat with nobody takes its nearest able guard: a free one, or one that is not at its own threat's feet and whose threat has another guard,
    // is `DONOR_GAIN` further from the villagers, or (for a bow guard) is no bow-only threat while this one is ([`DONOR_COST`] blocks dearer)
    for &(_, _, _, ti) in &order {
        let t = &threats[ti];
        if count(&on, ti) > 0 {
            continue;
        }
        let best = guards
            .iter()
            .enumerate()
            .filter(|(_, g)| able(g, t))
            .filter_map(|(gi, g)| {
                let cost = flat(g.pos, t.pos);
                match on[gi] {
                    None => Some((cost, g.id, gi)),
                    Some(cur) => {
                        let c = &threats[cur];
                        // (one of two on a threat moves only while it is still on its way: not engaged yet. VOX-FIGHT-RB23B: so does one alone on its threat: an
                        // engaged guard pulled off left its threat with nobody, which took the next guard at the next board: a chain of switches)
                        let engaged = flat(g.pos, c.pos) <= 2.0 * CONTACT_HOLD;
                        let pair = count(&on, cur) >= 2;
                        // (a bow guard is pulled to what only a bow reaches whatever it fights but the monster at its feet: user 2026-11-23)
                        let donor = (!engaged && (pair || (t.vill_d + DONOR_GAIN < c.vill_d && !bow_need(c)))) || (bow_need(t) && !bow_need(c) && !at_feet(g, c));
                        donor.then_some((cost + DONOR_COST, g.id, gi))
                    }
                }
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((_, _, gi)) = best {
            on[gi] = Some(ti);
        }
    }
    // 4. round two: the free guards fill the shares (2 swords + 1 bow, a witch twice), in the same order
    for &(_, _, _, ti) in &order {
        let t = &threats[ti];
        let c = caps(t.kind);
        while count(&on, ti) < (c.0 + c.1) as usize {
            let best = guards.iter().enumerate().filter(|(gi, g)| on[*gi].is_none() && able(g, t)).map(|(gi, g)| (flat(g.pos, t.pos), g.id, gi)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let Some((_, _, gi)) = best else { break };
            on[gi] = Some(ti);
        }
    }
    guards.iter().zip(on).filter_map(|(g, o)| o.map(|ti| (g.id, threats[ti].id))).collect()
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

    /// The boards (the menace scan, every `SCAN_EVERY` ticks): `mons` holds each village's monsters from the scan's query (arena index, box, monsters). `me`: the
    /// guard being ticked and its detection range, when its pick builds the boards (its attribute modifiers are out of the entity map during its tick: SP15).
    pub(in crate::world) fn vox_board_build(&mut self, mons: Vec<VillageMons>, me: Option<(u64, f64)>) {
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
            let mut cands: Vec<GuardRow> = Vec::new();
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
                            // (VOX-FIGHT-POLISH: the range the guard's tick sets - `vox_guard_range` - read from its record: a board built before that tick, as
                            // the first one of a fresh guard, gave the vanilla 16 blocks and sent the guards to the near side first)
                            let range = if !super::combat::ab::on(super::combat::ab::RANGE) {
                                match me {
                                    Some((m, r)) if m == id => r,
                                    _ => o.living.follow_range(),
                                }
                            } else if super::duty::duty_applies(&cfg, v) && v.duty != duty::ON {
                                super::guards::OFF_DUTY_RANGE
                            } else {
                                super::combat::detect_range(v.level)
                            };
                            cands.push((id, p, v.flags & flag::ARCHER != 0, bow, o.mob.attack_target, range, self.vox_out_on_patrol(&cfg, v)));
                        }
                    }
                    Some(v) if v.bandit => {}
                    _ => folk.push((id, p, o.age < 0)),
                }
            });
            let vox = self.vox.as_ref().expect("vox");
            for (id, p, kit, bow, target, range, patrol) in cands {
                // (a door warden holds its door: it fights what comes to it through its own pick, never a board slot; cleric minions are no villagers and
                // no MONSTER-class entities, so they are neither guards nor threats here)
                if patrol || vox.rt.assign.contains_key(&id) || self.vox_is_warden(id) {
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
            let prev: Vec<(u64, u64)> = combat.boards.iter().find(|x| x.rec == rec).map(|x| x.assign.clone()).unwrap_or_default();
            let leash = vox.villages.get(rec).map(|r| ((f64::from(r.center.0), f64::from(r.center.2)), f64::from(r.radius + HOME_MARGIN)));
            let r2 = GUARD_RADIUS * GUARD_RADIUS;
            let threats: Vec<Threat> = ms
                .into_iter()
                .map(|(id, p, kind, hunts)| {
                    let near = |child: bool| folk.iter().any(|(f, q, c)| (!child || *c) && (Some(*f) == hunts || ((q[0] - p[0]).powi(2) + (q[2] - p[2]).powi(2) <= r2 && (q[1] - p[1]).abs() < 3.0)));
                    let vill_d = folk.iter().map(|(_, q, _)| flat(*q, p)).fold(f64::MAX, f64::min);
                    let bow_only = combat.unreach.iter().any(|((_, m), u)| {
                        *m == id && u.0 > now && (u.1[0] - p[0]).powi(2) + (u.1[1] - p[1]).powi(2) + (u.1[2] - p[2]).powi(2) <= UNREACH_MON_MOVE * UNREACH_MON_MOVE && flat(u.1, u.2) <= BOW_ONLY_NEAR
                    });
                    Threat {
                        id,
                        pos: p,
                        kind,
                        hunts,
                        near_villager: near(false) || combat.hit_villager.get(&id).is_some_and(|u| *u > now),
                        near_child: near(true) || vox.rt.menace.house_mobs.contains(&id),
                        vill_d,
                        bow_only,
                        // (the pick's leash reads the block the monster stands in)
                        leash_out: leash.map_or(0.0, |(c, lim)| (p[0].floor() - c.0).hypot(p[2].floor() - c.1) - lim),
                    }
                })
                .collect();
            let unreach = |g: u64, t: u64| combat.unreach.get(&(g, t)).is_some_and(|u| u.0 > now);
            let assign = assign(&threats, &guards, &prev, unreach);
            boards.push(Board { rec, threats, guards, assign });
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.combat.boards = boards;
            v.rt.combat.boards_at = now;
        }
    }

    /// The boards built now, outside the menace scan (a guard's pick found itself on none): the same box per village, monsters only. `me`: the picking guard
    /// and its detection range.
    pub(in crate::world) fn vox_board_refresh(&mut self, me: (u64, f64)) {
        // (review 1124 #6: no menace scan, no boards)
        if !self.vox_menace_on() {
            return;
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.combat.refreshes += 1;
        }
        let mut mons: Vec<VillageMons> = Vec::new();
        for &a in &self.villages.list {
            let v = &self.villages.arena[a];
            let (c, r) = (v.center, f64::from(v.radius.max(16)));
            if !self.is_chunk_loaded_at(c.0 >> 4, c.2 >> 4) {
                continue;
            }
            let (cx, cy, cz, rr) = (f64::from(c.0), f64::from(c.1), f64::from(c.2), r + super::combat::DETECT_MAX);
            let b = Aabb::new(cx - rr, cy - 24.0, cz - rr, cx + rr, cy + 24.0, cz + rr);
            let mut bm: Vec<Mon> = Vec::new();
            self.for_each_in_box_of(&b, section_class::MONSTER, |id, en| {
                let Entity::PathMob(m) = en else { return };
                if m.base.removed || m.living.health <= 0.0 || !super::super::targets::is_monster_kind(m.kind) || m.kind == MobKind::Enderman {
                    return;
                }
                bm.push((id, [m.base.x, m.base.y, m.base.z], m.kind, m.mob.attack_target));
            });
            if !bm.is_empty() {
                mons.push((a, b, bm));
            }
        }
        self.vox_board_build(mons, Some(me));
    }

    /// The board guard `id` is on.
    pub(in crate::world) fn vox_board_of(&self, id: u64) -> Option<&Board> {
        if !super::combat::ab::on(super::combat::ab::BOARD) {
            return None;
        }
        let c = &self.vox.as_ref()?.rt.combat;
        // (review 1124 #6: a board older than a scan period is no board: the scan stopped - the guards part switched off live)
        if self.time - c.boards_at > super::menace::SCAN_EVERY {
            return None;
        }
        c.boards.iter().find(|b| b.guards.iter().any(|g| g.id == id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u64, x: f64, vill_d: f64) -> Threat {
        Threat { id, pos: [x, 61.0, 0.0], kind: MobKind::Zombie, hunts: None, near_villager: vill_d < 99.0, near_child: false, vill_d, bow_only: false, leash_out: 0.0 }
    }

    fn g(id: u64, x: f64) -> BGuard {
        BGuard { id, pos: [x, 61.0, 0.0], kit: false, bow: false, target: None, range: 44.0 }
    }

    #[test]
    fn the_threat_nearest_the_villagers_gets_the_first_guard_and_every_threat_one_before_any_gets_two() {
        // guards on the east side, zombies 15 east (far from the folk) and 28 west (13 from the folk)
        let threats = [t(10, 21.5, 30.0), t(11, -21.5, 13.0), t(12, -22.5, 14.0)];
        let guards = [g(1, 6.5), g(2, 6.0), g(3, 7.0)];
        let a = assign(&threats, &guards, &[], |_, _| false);
        let of = |th: u64| a.iter().filter(|x| x.1 == th).count();
        assert_eq!((of(10), of(11), of(12)), (1, 1, 1), "one each: {a:?}");
        // the west zombie nearest the folk took the guard nearest to it
        assert_eq!(a.iter().find(|x| x.1 == 11).map(|x| x.0), Some(2));
    }

    #[test]
    fn review_1124_a_creeper_goes_to_a_kit_guard_only_within_its_range() {
        // (#2) a creeper 50 blocks from the only bow guard (range 44): nobody, not a take-and-drop every 3 ticks
        let mut c = t(10, 50.0, 99.0);
        c.kind = MobKind::Creeper;
        let mut bow = g(1, 0.0);
        bow.kit = true;
        assert!(assign(&[c.clone()], &[bow.clone()], &[], |_, _| false).is_empty());
        bow.pos[0] = 10.0;
        assert_eq!(assign(&[c], &[bow], &[], |_, _| false), vec![(1, 10)]);
    }

    #[test]
    fn review_1124_a_swordsman_keeps_a_target_another_guards_search_called_bow_only() {
        // (#7) the skeleton is bow-only from another guard's failed search; guard 1 reached it itself: it keeps it
        let mut s = t(10, 3.0, 99.0);
        s.kind = MobKind::Skeleton;
        s.bow_only = true;
        let mut a = g(1, 0.0);
        a.target = Some(10);
        assert_eq!(assign(&[s.clone()], &[a.clone()], &[], |_, _| false), vec![(1, 10)]);
        // its own search failed: no longer its threat
        assert!(assign(&[s], &[a], &[], |gg, tt| gg == 1 && tt == 10).is_empty());
    }

    #[test]
    fn a_guard_keeps_its_target_and_only_a_threat_with_nobody_takes_one_from_a_pair_or_from_afar() {
        let threats = [t(10, 3.0, 99.0), t(11, -10.0, 99.0)];
        let mut a1 = g(1, 0.0);
        a1.target = Some(11);
        let mut a2 = g(2, -2.0);
        a2.target = Some(10);
        // each has a threat: nobody changes, though guard 1 is nearer to 10
        let a = assign(&threats, &[a1.clone(), a2.clone()], &[], |_, _| false);
        assert!(a.contains(&(1, 11)) && a.contains(&(2, 10)), "{a:?}");
        // both on 11: 10 has nobody, the one of the pair nearer to it goes
        a2.target = Some(11);
        let a = assign(&threats, &[a1.clone(), a2.clone()], &[], |_, _| false);
        assert!(a.contains(&(1, 10)) && a.contains(&(2, 11)), "{a:?}");
        // but not one at its own threat's feet
        let mut a3 = g(3, -9.0);
        a3.target = Some(11);
        let mut a4 = g(4, -11.0);
        a4.target = Some(11);
        let a = assign(&threats, &[a3, a4], &[], |_, _| false);
        assert_eq!(a, vec![(3, 11), (4, 11)], "both at 11's feet");
        // a threat at the villagers with nobody takes a guard from one that is not
        let mut urgent = t(12, 20.0, 5.0);
        urgent.near_villager = true;
        let mut a5 = g(5, 14.0);
        a5.target = Some(10);
        let a = assign(&[threats[0].clone(), urgent.clone()], &[a5.clone()], &[], |_, _| false);
        assert_eq!(a, vec![(5, 12)]);
        // (RB23B) but not from one already engaged with its own (within 8 blocks): it would leave that one with nobody
        a5.pos = [6.0, 61.0, 0.0];
        let a = assign(&[threats[0].clone(), urgent], &[a5], &[], |_, _| false);
        assert_eq!(a, vec![(5, 10)]);
    }

    #[test]
    fn the_board_keeps_its_own_assignment_while_the_guard_still_fights_its_old_target() {
        // guard 1 was sent to 11 (west) by the board before; its target is still 10 (east, not at its feet): the board does not send another guard to 11
        let threats = [t(10, 9.0, 99.0), t(11, -9.0, 99.0)];
        let mut a1 = g(1, 0.0);
        a1.target = Some(10);
        let mut a2 = g(2, 1.0);
        a2.target = Some(10);
        let a = assign(&threats, &[a1.clone(), a2.clone()], &[(1, 11), (2, 10)], |_, _| false);
        assert!(a.contains(&(1, 11)) && a.contains(&(2, 10)), "{a:?}");
        // a target at its feet wins over the board's word
        a1.pos = [8.0, 61.0, 0.0];
        let a = assign(&threats, &[a1.clone(), a2.clone()], &[(1, 11), (2, 10)], |_, _| false);
        assert!(a.contains(&(1, 10)), "{a:?}");
        // an assignment the guard can no longer take (no path) falls back to its target
        a1.pos = [0.0, 61.0, 0.0];
        let a = assign(&threats, &[a1, a2], &[(1, 11), (2, 10)], |g, t| (g, t) == (1, 11));
        assert!(a.contains(&(1, 10)) && !a.contains(&(1, 11)), "{a:?}");
    }

    #[test]
    fn a_threat_beyond_the_leash_gets_no_guard_and_a_kept_one_has_the_slack() {
        let mut out = t(10, 30.0, 99.0);
        out.leash_out = 2.0;
        assert!(assign(&[out.clone()], &[g(1, 0.0)], &[], |_, _| false).is_empty());
        // (the board gave it to guard 1 when it was within: kept up to `LEASH_SLACK` past)
        assert_eq!(assign(&[out.clone()], &[g(1, 0.0)], &[(1, 10)], |_, _| false), vec![(1, 10)]);
        out.leash_out = f64::from(LEASH_SLACK) + 1.0;
        assert!(assign(&[out], &[g(1, 0.0)], &[(1, 10)], |_, _| false).is_empty());
    }

    #[test]
    fn a_creeper_or_a_monster_only_a_bow_reaches_pulls_the_nearest_bow_guard_from_afar() {
        let mut sk = t(10, 0.0, 99.0);
        sk.bow_only = true;
        let mut far_bow = g(2, 60.0);
        far_bow.kit = true;
        // (busy with a zombie 2 blocks off: it is not at its feet, it is pulled)
        far_bow.target = Some(13);
        let near_sword = g(1, 3.0);
        let a = assign(&[sk.clone(), t(13, 66.0, 99.0)], &[near_sword.clone(), far_bow.clone()], &[], |_, _| false);
        assert!(a.contains(&(2, 10)) && !a.iter().any(|x| x.0 == 1 && x.1 == 10), "the bow guard 60 blocks off is pulled, the swordsman is not sent: {a:?}");
        let mut cr = t(11, 0.0, 99.0);
        cr.kind = MobKind::Creeper;
        let a = assign(&[cr], &[near_sword], &[], |_, _| false);
        assert!(a.is_empty(), "no swordsman on a creeper");
        // a guard that found no path to a zombie is not sent to it
        let a = assign(&[t(12, 5.0, 99.0)], &[g(1, 0.0)], &[], |g, t| (g, t) == (1, 12));
        assert!(a.is_empty());
    }
}
