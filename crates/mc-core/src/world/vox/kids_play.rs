//! VOX children, K3: the play of a child under `vox-village-work` (design `vox-children-design.md` section 2 with the user's answers of 2026-11-17). The
//! alpha-3 child day (`beats.rs` `vox_beat_child`: bed, rain at home, the dusk send-off) stays; this file takes the play windows and the wake:
//!
//! * **Bed jumping**: the first [`k::JUMP_WINDOW`] ticks of its day a child jumps on the family's bed 3-5 times.
//! * **Hungry**: a child that missed its last meal does not play: it waits at the family's bed, head down.
//! * **Games**, a round of [`k::ROUND_HOPS`] hops each, one game per pack (the children of one bell, else one bed) and round by a hash:
//!   - tag: each hop 1 child in 4 is "it" and runs at the nearest other child; the others run to the pack's spots;
//!   - hide and seek: the seeker faces the bell for a hop then visits two hiding places; the others stand beside the doors on the far side of houses, then run back;
//!   - chickens: each child runs after the nearest chicken that is not in a pen, arms out;
//!   - snow (in a snowy biome or on snow): tag and chickens become a snow fight: a snowball in the hand, a swing at another child, the `snowballpoof` at it. No
//!     snowball entity (a hit would make the child an aggressor for the golem).
//! * No reaction to players (user answer). At most [`k::PLAY_CAP`] children play at one place in a hop (the rest wander as vanilla does); a child's hop starts
//!   0-10 ticks after the pack's ([`k::stagger`]) so their path searches spread.
//!
//! The beats' rules hold: an audience (a player within `beats.player-range`) or nothing, one cached beat per hop (`rt.beats.cur`), hashes not `Random`, entity
//! queries only when a beat is made (the chase follows its target by id, re-pathing every [`k::CHASE_REPATH`] ticks).

use super::places_slots::SlotKey;
use super::schedule::{dist2, PHASE_NONE};
use super::*;
use super::super::ai::{LookControl, Navigation};
use crate::entity::PathMob;
use crate::vox_ext::beats::{self as b, Cur, Home, DEAD, K_PLAY};
use crate::vox_ext::kids::{self as k, KidGame};
use crate::vox_ext::types::act;

type Pick = (u8, (i32, i32, i32));

fn pos_hash(p: [i32; 3]) -> u64 {
    b::mix(b::mix(p[0] as u64, p[1] as u64), p[2] as u64)
}

fn cell_of(x: f64, y: f64, z: f64) -> [i32; 3] {
    [floor_d(x), floor_d(y), floor_d(z)]
}

impl World {
    /// K3: the pick of a child (`vox_pick`, after the shadow day; `st` its own clock, `tod` the plain one). `None` leaves the alpha-3 child day (`vox_beat_child`):
    /// the night, the rain, the dusk send-off and the hours without play.
    pub(in crate::world) fn vox_kid_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, tod: i32) -> Option<Pick> {
        let none = (PHASE_NONE, (0, 0, 0));
        if !cfg.parts.village_life || cfg.beats_player_range <= 0 || st >= cfg.schedule_sleep_start {
            return None;
        }
        if (cfg.life_rain && self.is_raining()) || (cfg.life_dusk_watch && cfg.parts.patrols_on() && b::in_watch_window(cfg, tod)) {
            return None;
        }
        let jump = st < k::JUMP_WINDOW;
        let play = b::in_play(cfg, st);
        if !jump && !play {
            return None;
        }
        let day = self.day_time / 24000;
        let uh = b::uuid_hash(super::rules::vox_key(e));
        let hungry = play && k::is_hungry(v.flags, v.flags_prev);
        let hop = ((tod - k::stagger(uh)).max(0) / cfg.beats_child_hop_ticks.max(1)) as u64;
        let key = if jump {
            b::mix(uh, day as u64 ^ k::SALT_JUMP)
        } else if hungry {
            b::mix(uh, b::mix(day as u64 ^ k::SALT_HUNGRY, u64::from(st >= cfg.schedule_child_play2_start)))
        } else {
            b::mix(b::mix(uh, day as u64 ^ k::SALT_PLAY), hop + 1)
        };
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return None;
        }
        if let Some(c) = self.beat_cur(e.id, key) {
            return Some(Self::beat_pick(c, none));
        }
        let home = self.beat_home(cfg, e, day);
        let c = if jump {
            Cur { key, pt: home.bed.unwrap_or(DEAD), kind: k::K_JUMP, aim: DEAD }
        } else if hungry {
            // (no family bed: no play either, the vanilla wander)
            Cur { key, pt: home.bed.unwrap_or(DEAD), kind: k::K_HUNGRY, aim: DEAD }
        } else {
            self.vox_kid_game(e, &home, day, hop, uh, key)
        };
        self.beat_set(e.id, c);
        Some(Self::beat_pick(c, none))
    }

    /// The beat of a child at play for one hop: the pack's game of the round.
    fn vox_kid_game(&mut self, e: &EntityBase, home: &Home, day: i64, hop: u64, uh: u64, key: u64) -> Cur {
        let dead = Cur { key, pt: DEAD, kind: K_PLAY, aim: DEAD };
        let Some(anchor) = home.bell.or(home.bed) else { return dead };
        if !self.vox_kid_play_slot(e.id, anchor, day, hop) {
            return dead;
        }
        let round = hop / k::ROUND_HOPS;
        let phase = hop % k::ROUND_HOPS;
        let rh = b::mix(b::mix(pos_hash(anchor), day as u64), round + 1);
        let at = Self::vox_cell_of(e);
        let snowy = self.vox_kid_snowy(at);
        let game = match k::game_of(rh, snowy) {
            KidGame::Hide => self.vox_kid_hide(anchor, rh, phase, uh, key),
            KidGame::Tag => {
                let hh = b::mix(rh, phase + 1);
                if k::is_it(uh, hh) {
                    self.vox_kid_target(e, k::TAG_REACH, |m| m.kind == MobKind::Villager && m.age < 0, false).map(|(id, pt)| {
                        self.vox_kid_chase_set(e.id, id);
                        Cur { key, pt, kind: k::K_TAG, aim: DEAD }
                    })
                } else {
                    None
                }
            }
            KidGame::Chickens => self.vox_kid_target(e, k::CHICKEN_REACH, |m| m.kind == MobKind::Chicken && !m.living.baby, true).map(|(id, pt)| {
                self.vox_kid_chase_set(e.id, id);
                Cur { key, pt, kind: k::K_CHICK, aim: DEAD }
            }),
            KidGame::Snow => {
                let pt = self.beat_play_spot(home, day, hop, key);
                (pt != DEAD).then(|| {
                    match self.vox_kid_target(e, k::SNOW_REACH, |m| m.kind == MobKind::Villager && m.age < 0, false) {
                        Some((id, _)) => self.vox_kid_chase_set(e.id, id),
                        None => self.vox_kid_chase_clear(e.id),
                    }
                    Cur { key, pt, kind: k::K_SNOW, aim: DEAD }
                })
            }
        };
        // (no hiding place, nobody to chase: the alpha-3 hop to the pack's spot; a runner of tag runs there too)
        game.unwrap_or_else(|| Cur { key, pt: self.beat_play_spot(home, day, hop, key), kind: K_PLAY, aim: DEAD })
    }

    /// One place in the hop's play at `anchor` (false past [`k::PLAY_CAP`]): the `Play` place of `places_slots.rs` (VOX places P5), per anchor and hop.
    fn vox_kid_play_slot(&mut self, id: u64, anchor: [i32; 3], day: i64, hop: u64) -> bool {
        if self.vox.is_none() {
            return false;
        }
        self.place_slot_claim(id, SlotKey { kind: super::places::Kind::Play, at: anchor, epoch: b::mix(day as u64, hop) }, k::PLAY_CAP)
    }

    fn vox_kid_chase_set(&mut self, id: u64, target: u64) {
        if let Some(w) = self.vox.as_mut() {
            w.rt.kids.prune();
            w.rt.kids.chase.insert(id, target);
        }
    }

    fn vox_kid_chase_clear(&mut self, id: u64) {
        if let Some(w) = self.vox.as_mut() {
            w.rt.kids.chase.remove(&id);
        }
    }

    /// Snow under the child: a snowy biome, a snow layer at its feet or a snow block below.
    fn vox_kid_snowy(&mut self, at: (i32, i32, i32)) -> bool {
        self.biome_at(at.0, at.1, at.2).is_snowy() || self.get_block(at.0, at.1, at.2) == 78 || self.get_block(at.0, at.1 - 1, at.2) == 80
    }

    /// The nearest mob within `reach` that `keep` accepts (not the child itself; `free`: not inside a pen): its id and cell. One entity query.
    fn vox_kid_target(&mut self, e: &EntityBase, reach: f64, keep: impl Fn(&PathMob) -> bool, free: bool) -> Option<(u64, [i32; 3])> {
        let bx = Aabb::new(e.x - reach, e.y - 4.0, e.z - reach, e.x + reach, e.y + 4.0, e.z + reach);
        let mut found: Vec<(f64, u64, [i32; 3])> = self
            .entities_in_box_of_by(Some(e.id), &bx, section_class::MOB, |en| matches!(en, Entity::PathMob(m) if keep(m)))
            .into_iter()
            .filter(|id| *id != e.id)
            .filter_map(|id| self.entity_map.get(&id).map(|en| (id, en.base())).map(|(id, o)| (dist2(e, o.x, o.y, o.z), id, cell_of(o.x, o.y, o.z))))
            .collect();
        found.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
        for (_, id, cell) in found.into_iter().take(4) {
            if !free || !self.vox_kid_penned(cell) {
                return Some((id, cell));
            }
        }
        None
    }

    /// Whether a cell is inside a pen: a fence, gate or wall within 8 blocks in each of the four directions (the children never open a gate).
    fn vox_kid_penned(&mut self, c: [i32; 3]) -> bool {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let mut hit = false;
            for s in 1..=8 {
                let id = self.get_block(c[0] + dx * s, c[1], c[2] + dz * s);
                if matches!(id, 85 | 107 | 113 | 139) {
                    hit = true;
                    break;
                }
            }
            if !hit {
                return false;
            }
        }
        true
    }

    /// Hide and seek at `anchor` (the bell): the seeker counts at the bell for a hop, then visits two hiding places; a hider stands at its place for two hops, then
    /// runs back (`None`: the village has no door on the far side of a house).
    fn vox_kid_hide(&mut self, anchor: [i32; 3], rh: u64, phase: u64, uh: u64, key: u64) -> Option<Cur> {
        let spots = self.vox_kid_hide_spots(anchor);
        if spots.is_empty() {
            return None;
        }
        let n = spots.len() as u64;
        if k::is_it(uh, rh) {
            if phase == 0 {
                let pt = self.beat_ring_spot(anchor, b::mix(rh, 0x5EE4), 1, 2)?;
                return Some(Cur { key, pt, kind: k::K_SEEK, aim: anchor });
            }
            return Some(Cur { key, pt: spots[(b::mix(rh, phase) % n) as usize], kind: k::K_SEEK, aim: DEAD });
        }
        if phase + 1 < k::ROUND_HOPS {
            return Some(Cur { key, pt: spots[(b::mix(uh, rh) % n) as usize], kind: k::K_HIDE, aim: DEAD });
        }
        // (the last hop: back to the bell, found or home free)
        None
    }

    /// The hiding places of a village: the standable cell outside each door that faces away from `anchor` (the far side of a house), within 24 blocks; at most 8.
    fn vox_kid_hide_spots(&mut self, anchor: [i32; 3]) -> Vec<[i32; 3]> {
        let mut cells = Vec::new();
        {
            let vs = &self.villages;
            let Some(a) = vs.nearest_village(anchor[0], anchor[1], anchor[2], 32) else { return cells };
            let d2 = |p: [i32; 3]| (p[0] - anchor[0]).pow(2) + (p[2] - anchor[2]).pow(2);
            for &i in vs.arena[a].doors.iter().take(64) {
                let Some(d) = vs.doors.get(i) else { continue };
                let inside = [d.x + d.indoors_offset_x, d.y, d.z + d.indoors_offset_z];
                let outside = [d.x - d.indoors_offset_x, d.y, d.z - d.indoors_offset_z];
                if d2(outside) > d2(inside) && d2(outside) <= 24 * 24 {
                    cells.push(outside);
                }
            }
        }
        cells.sort_unstable();
        cells.dedup();
        let mut out = Vec::new();
        for c in cells {
            if let Some(p) = [0, -1, 1].into_iter().map(|dy| [c[0], c[1] + dy, c[2]]).find(|p| self.vox_step_cell_ok(p[0], p[1], p[2])) {
                out.push(p);
                if out.len() >= 8 {
                    break;
                }
            }
        }
        out
    }

    /// K3: the goal tick of a child's play beat (`vox_beat_tick` hands the kinds of `vox_ext::kids` here).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_kid_beat_tick(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        look: &mut LookControl,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        goto: (i32, i32, i32),
        repath: &mut i32,
        task: i32,
        cur: Cur,
    ) {
        // (the bed jump follows the night in the same bed: the goal goes on, the child gets up)
        if ax.vil.vox.as_deref().is_some_and(|v| v.flags & crate::vox_ext::types::flag::SLEEPING_NOW != 0) {
            self.vox_wake(ax);
        }
        if matches!(cur.kind, k::K_TAG | k::K_CHICK) {
            self.vox_kid_chase_tick(e, l, nav, look, ax, target, repath, cur.kind);
            return;
        }
        let (tx, ty, tz) = target;
        let (cx, cz) = (f64::from(tx) + 0.5, f64::from(tz) + 0.5);
        let near = match cur.kind {
            // (a jumper on the bed stays there while it is in the air)
            k::K_JUMP => ((e.x - cx).powi(2) + (e.z - cz).powi(2) <= 0.64 && e.y >= f64::from(ty) + 0.3) || self.vox_bed_near(e, target, nav.is_done() && task > 20),
            k::K_HUNGRY => self.vox_bed_near(e, target, nav.is_done() && task > 20),
            _ => dist2(e, cx, f64::from(ty), cz) <= 4.0,
        };
        if !near {
            super::show::set_activity(ax, act::IDLE);
            *repath -= 1;
            if *repath <= 0 || nav.is_done() {
                *repath = 40;
                let speed = if cur.kind == k::K_HUNGRY { 0.5 } else { 0.7 };
                let to = (f64::from(goto.0) + 0.5, f64::from(goto.1), f64::from(goto.2) + 0.5);
                if !self.vox_walk_to(e, l, nav, to, speed, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    self.beat_kill(e.id);
                }
            }
            return;
        }
        nav.path = None;
        match cur.kind {
            k::K_HUNGRY => {
                // head down by the bed
                super::show::set_event_activity(ax, act::MOURN);
                look.look_at(cx, f64::from(ty) - 1.0, cz, 10.0, 40.0);
            }
            k::K_SEEK => {
                super::show::set_activity(ax, act::IDLE);
                if cur.aim != DEAD {
                    // counting, the face to the bell
                    look.look_at(f64::from(cur.aim[0]) + 0.5, f64::from(cur.aim[1]) + 0.5, f64::from(cur.aim[2]) + 0.5, 10.0, 30.0);
                }
            }
            k::K_SNOW => self.vox_kid_snow_tick(e, look, ax),
            k::K_JUMP => self.vox_kid_jump_tick(e, ax, target, cur.key),
            _ => super::show::set_activity(ax, act::IDLE),
        }
    }

    /// Tag and chickens: the chaser runs at its target (followed by id; a new path every [`k::CHASE_REPATH`] ticks); caught (within 1.5 blocks) it swings its arm once
    /// and the chase is over for the hop. A chicken chaser has its arms out all along.
    #[allow(clippy::too_many_arguments)]
    fn vox_kid_chase_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, ax: &mut AnimalCtx, target: (i32, i32, i32), repath: &mut i32, kind: u8) {
        let tid = self.vox.as_ref().and_then(|w| w.rt.kids.chase.get(&e.id)).copied();
        let Some(tid) = tid else {
            // (caught this hop, or the cache was pruned: stand where it is, pleased)
            nav.path = None;
            super::show::set_activity(ax, if kind == k::K_TAG { act::CELEBRATE } else { act::IDLE });
            return;
        };
        let Some((x, y, z)) = self.entity_map.get(&tid).map(|en| en.base()).filter(|o| !o.removed).map(|o| (o.x, o.y, o.z)) else {
            self.vox_kid_chase_clear(e.id);
            self.beat_kill(e.id);
            return;
        };
        let _ = target;
        look.look_at(x, y + 0.5, z, 10.0, 30.0);
        if dist2(e, x, y, z) <= k::CAUGHT_D2 {
            nav.path = None;
            if kind == k::K_TAG {
                // tagged: one swing, then the chaser stands for the rest of the hop
                self.entity_notify(EntityEvent::Animation { entity: e.network_id, action: 1 });
                self.vox_kid_chase_clear(e.id);
            }
            super::show::set_activity(ax, act::CELEBRATE);
            return;
        }
        super::show::set_activity(ax, if kind == k::K_CHICK { act::CELEBRATE } else { act::IDLE });
        *repath -= 1;
        if *repath <= 0 || nav.is_done() {
            *repath = k::CHASE_REPATH;
            if !self.vox_walk_to(e, l, nav, (x, y, z), 0.75, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                self.vox_kid_chase_clear(e.id);
                self.beat_kill(e.id);
            }
        }
    }

    /// The snow fight at the child's spot: a snowball in the hand, the face to its target, every [`k::THROW_TICKS`] a swing and the `snowballpoof` at the target.
    fn vox_kid_snow_tick(&mut self, e: &EntityBase, look: &mut LookControl, ax: &mut AnimalCtx) {
        self.vox_kid_hold(e.id, k::SNOWBALL);
        super::show::set_activity(ax, act::IDLE);
        let tid = self.vox.as_ref().and_then(|w| w.rt.kids.chase.get(&e.id)).copied();
        let Some((x, y, z)) = tid.and_then(|t| self.entity_map.get(&t)).map(|en| en.base()).filter(|o| !o.removed).map(|o| (o.x, o.y, o.z)) else { return };
        if dist2(e, x, y, z) > k::SNOW_REACH * k::SNOW_REACH {
            return;
        }
        look.look_at(x, y + 0.5, z, 10.0, 30.0);
        if (self.time + e.id as i64).rem_euclid(k::THROW_TICKS) == 0 {
            self.entity_notify(EntityEvent::Animation { entity: e.network_id, action: 1 });
            self.entity_notify(EntityEvent::Particle { name: "snowballpoof", x, y: y + 0.6, z, ox: 0.2, oy: 0.2, oz: 0.2, speed: 0.0, count: 8 });
        }
    }

    /// Bed jumping: on the bed (the first arrival puts the child on top of it, as the sleep does), a jump every [`k::JUMP_TICKS`] while on the ground, 3-5 in all;
    /// then the beat is over (the vanilla morning).
    fn vox_kid_jump_tick(&mut self, e: &mut EntityBase, ax: &mut AnimalCtx, bed: (i32, i32, i32), key: u64) {
        let day = self.day_time / 24000;
        let want = k::jumps(b::uuid_hash(super::rules::vox_key(e)), day);
        let done = match self.vox.as_mut() {
            Some(w) => {
                w.rt.kids.prune();
                let ent = w.rt.kids.jumps.entry(e.id).or_insert((key, 0));
                if ent.0 != key {
                    *ent = (key, 0);
                }
                ent.1
            }
            None => return,
        };
        if done >= want {
            self.beat_kill(e.id);
            return;
        }
        super::show::set_activity(ax, act::CELEBRATE);
        let top = f64::from(bed.1) + 0.5625;
        if e.y < top - 0.25 {
            if self.get_block(bed.0, bed.1, bed.2) != 26 {
                self.beat_kill(e.id);
                return;
            }
            e.set_position(f64::from(bed.0) + 0.5, top, f64::from(bed.2) + 0.5);
            e.velocity_x = 0.0;
            e.velocity_z = 0.0;
            return;
        }
        if e.on_ground && (self.time + e.id as i64).rem_euclid(k::JUMP_TICKS) == 0 {
            e.velocity_y = 0.42;
            if let Some(w) = self.vox.as_mut() {
                if let Some(ent) = w.rt.kids.jumps.get_mut(&e.id) {
                    ent.1 = ent.1.saturating_add(1);
                }
            }
        }
    }
}
