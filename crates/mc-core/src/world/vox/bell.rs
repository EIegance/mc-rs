//! The VOX bell block (A3-1, `crate::bp_ext::vox_blocks::BELL`, id 216): what a player ringing it does. Hitting it (the start of a dig) or right-clicking it
//! rings it: the sound `bp.bell.ring` at the bell, and - with the overhaul on (`vox_village_life`) - the village hears it (user decision Q3 of the alpha-3 audit,
//! recommended option (a), pending the user's answer, `docs/decisions/pending/vox-a3-1-bell.md`):
//!
//! - with a hostile in the village (any time of day) the alarm starts, as when the village's own night look finds one ([`World::vox_alarm_look`]);
//! - else by day it calls a gather: the villagers whose bell is this one walk to it for `bell.call-ticks` (a show of kind [`show_kind::CALL`], whose window is the
//!   whole day; a director's show that is still running is not replaced);
//! - else (night, no hostile) it is only the sound.
//!
//! A4-6: in a village with a Ledger only its members and Kings ([`crate::vox_ext::ledger::role_of`]) make the village answer; a stranger's ring is only the sound
//! (no alarm look, no gather). A village without a Ledger answers anyone, and a ring without a known ringer counts as a member's
//! (`docs/decisions/pending/vox-a4-6-fairness.md`).
//!
//! Playtest 1115 V1: only an attached bell works (`bp_ext::vox_blocks::BELL_CEILING`, hanging under a block or a fence; [`World::bell_functions`]); one standing on the floor
//! is inert (no ring, no gathering, no village heart; `docs/extensions/villagers/PLAN.md` section 8.3). Playtest 0.7.16 item 14: the wall form (a bell on a fence's side,
//! metadata 2..=5) is gone; a bell of an older world in that form is converted to the nearest valid form when it is looked at ([`World::bell_migrate_legacy`]).
//!
//! No vanilla Random draw anywhere (a fixed pitch); a world without the overhaul only plays the sound.

use super::*;
use crate::bp_ext::vox_blocks::BELL_RING_SOUND;
use crate::vox_ext::events::show_kind;
use crate::bp_ext::vox_blocks as vb;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set after the first inert ground bell was logged (one line per run, not one per ring or scan).
static GROUND_BELL_LOGGED: AtomicBool = AtomicBool::new(false);

/// The key (`VoxRuntime::show_step`) of a village's called gather: which bell was rung (a hash of its position, so a villager with another bell stays put).
const K_CALL: i32 = 5;

fn call_key(vid: i32) -> i32 {
    vid.wrapping_mul(8).wrapping_add(K_CALL)
}

fn bell_hash(b: [i32; 3]) -> i32 {
    b[0].wrapping_mul(73_856_093) ^ b[1].wrapping_mul(19_349_663) ^ b[2].wrapping_mul(83_492_791)
}

impl World {
    /// Whether the bell block at (x, y, z) is attached: hanging under a block or a fence (and the support is still there). A bell standing on the floor is not.
    pub(in crate::world) fn bell_attached(&mut self, x: i32, y: i32, z: i32) -> bool {
        let meta = self.get_block_metadata(x, y, z);
        self.bell_mount_ok(meta, x, y, z)
    }

    /// Whether a bell of metadata `meta` at (x, y, z) has its support: a solid block or a fence above (hanging).
    pub(in crate::world) fn bell_mount_ok(&mut self, meta: i32, x: i32, y: i32, z: i32) -> bool {
        if meta == vb::BELL_CEILING {
            let above = self.get_block(x, y + 1, z);
            return vb::is_bell_fence(above) || crate::block::is_solid(above);
        }
        // (review: a legacy wall bell whose own side fence is still there keeps working as it is drawn, rather than becoming inert when it cannot be converted)
        if let Some((dx, dz)) = vb::bell_legacy_wall_side(meta) {
            return vb::is_bell_fence(self.get_block(x + dx, y, z + dz));
        }
        false
    }

    /// Whether the block at (x, y, z) is a bell that works. The first floor bell met is logged once. A bell of an older world (metadata 0, or the dropped wall form
    /// 2..=5) is converted first.
    pub(in crate::world) fn bell_functions(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.get_block(x, y, z) != vb::BELL {
            return false;
        }
        let meta = self.get_block_metadata(x, y, z);
        if meta == vb::BELL_GROUND || vb::BELL_LEGACY_WALL.contains(&meta) {
            self.bell_migrate_legacy(x, y, z);
        }
        if self.bell_attached(x, y, z) {
            return true;
        }
        if !GROUND_BELL_LOGGED.swap(true, Ordering::Relaxed) {
            eprintln!("[vox] a bell at ({x}, {y}, {z}) is not attached (standing on the floor or its support is gone): it does nothing; hang it under a block or a fence");
        }
        false
    }

    /// Hangs the bell at (x, y, z) from a gallows over a fence post beside it (the post at (dx, dz), only into air above it and over the bell): the arm over the bell and
    /// the top of the post are placed as fences. Returns whether the bell hangs now.
    fn bell_gallows_over_post(&mut self, x: i32, y: i32, z: i32, (dx, dz): (i32, i32)) -> bool {
        // (review: the post's own fence id is used, so a nether brick fence stays one; the cell above the bell may hold a replaceable plant or a snow layer)
        let post = self.get_block(x + dx, y, z + dz);
        let above = self.get_block(x, y + 1, z);
        if !vb::is_bell_fence(post) || !matches!(above, 0 | 31 | 32 | 78) {
            return false;
        }
        // the top of the post is only cosmetic: placed where it is air, never a reason to fail (a torch or a lantern on the post stays)
        if self.get_block(x + dx, y + 1, z + dz) == 0 {
            self.set_block_with_metadata(x + dx, y + 1, z + dz, post, 0, 3);
        }
        self.set_block_with_metadata(x, y + 1, z, post, 0, 3);
        self.bell_mount_ok(vb::BELL_CEILING, x, y, z)
    }

    /// The one-time conversion of a bell of an older world: the legacy floor bell (metadata 0, `BELL_GROUND`; every bell placed since holds `BELL_FREE` when it stands
    /// free) and the legacy wall bell (metadata 2..=5, `BELL_LEGACY_WALL`, the form dropped in 0.7.16: the number says which side its fence is on). A solid block or a
    /// fence above hangs it under that; a fence post beside it (the wall bell's own fence, or one next to a floor bell) gets an arm over the bell and hangs it from that;
    /// the bell of a village's well (on a 3x3 cobblestone roof, in a village) gets the gallows of the generated wells (fences, only into air) and hangs from it; any
    /// other bell stands free: `BELL_FREE`, inert as the user's rule says. Returns whether the bell works afterwards.
    pub(in crate::world) fn bell_migrate_legacy(&mut self, x: i32, y: i32, z: i32) -> bool {
        use crate::block::is_solid;
        let meta = self.get_block_metadata(x, y, z);
        let set = |w: &mut World, meta: i32| w.set_block_with_metadata(x, y, z, vb::BELL, meta, 3);
        if self.bell_mount_ok(vb::BELL_CEILING, x, y, z) {
            set(self, vb::BELL_CEILING);
            return true;
        }
        // a fence post beside it: its own for a wall bell, else the first one around
        let sides: Vec<(i32, i32)> = match vb::bell_legacy_wall_side(meta) {
            Some(side) => vec![side],
            None => vec![(1, 0), (-1, 0), (0, 1), (0, -1)],
        };
        for side in sides {
            if self.bell_gallows_over_post(x, y, z, side) {
                set(self, vb::BELL_CEILING);
                return true;
            }
        }
        // a village well's bell: standing on the well's cobblestone roof at the centre of a village
        let roof = |w: &mut World| (-1..=1).all(|dx| (-1..=1).all(|dz| matches!(w.get_block(x + dx, y - 1, z + dz), 4 | 44)));
        if roof(self) && self.villages.nearest_village(x, y, z, 32).is_some() {
            let free = |w: &mut World, px: i32, py: i32, pz: i32| w.get_block(px, py, pz) == 0;
            if free(self, x, y + 1, z) {
                // the post beside the bell (the first side with room for it) and the arm over the bell
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    if free(self, x + dx, y, z + dz) && free(self, x + dx, y + 1, z + dz) {
                        self.set_block_with_metadata(x + dx, y, z + dz, 85, 0, 3);
                        self.set_block_with_metadata(x + dx, y + 1, z + dz, 85, 0, 3);
                        break;
                    }
                }
                self.set_block_with_metadata(x, y + 1, z, 85, 0, 3);
            }
            let above = self.get_block(x, y + 1, z);
            if vb::is_bell_fence(above) || is_solid(above) {
                set(self, vb::BELL_CEILING);
                return true;
            }
        }
        // (review: the last resort for a legacy wall bell: its side fence is still there, so it stays a working wall bell instead of the inert BELL_FREE)
        if vb::BELL_LEGACY_WALL.contains(&meta) && self.bell_mount_ok(meta, x, y, z) {
            return true;
        }
        set(self, vb::BELL_FREE);
        false
    }

    /// The metadata of a bell placed at (x, y, z) by a click on `face` of the neighbour: under a block or a fence (whichever side was clicked, except the top of the block
    /// below) it hangs; else it stands on the floor (and is inert). There is no wall form (0.7.16).
    pub(in crate::world) fn bell_placement_meta(&mut self, x: i32, y: i32, z: i32, face: i32) -> i32 {
        if face != 1 && self.bell_mount_ok(vb::BELL_CEILING, x, y, z) {
            return vb::BELL_CEILING;
        }
        vb::BELL_FREE
    }

    /// A neighbour of the bell changed: a hanging bell that lost its support drops (a floor bell stays as it is); a legacy wall bell is converted.
    pub(in crate::world) fn bell_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let meta = self.get_block_metadata(x, y, z);
        if vb::BELL_LEGACY_WALL.contains(&meta) {
            self.bell_migrate_legacy(x, y, z);
        } else if meta != vb::BELL_GROUND && meta != vb::BELL_FREE && !self.bell_mount_ok(meta, x, y, z) {
            self.break_block(x, y, z);
        }
    }

    /// A player (`ringer`, by name; `None` when not known) rang the bell at (x, y, z): the sound, then the village's answer (see the module doc). Does nothing if
    /// there is no bell there.
    pub(in crate::world) fn bell_ring(&mut self, x: i32, y: i32, z: i32, ringer: Option<&str>) {
        if !self.bell_functions(x, y, z) {
            return;
        }
        if !self.is_multiplayer {
            self.vox_sound_at((x, y, z), BELL_RING_SOUND, 2.0, 1.0);
        }
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return };
        if !cfg.parts.village_life {
            return;
        }
        let Some(ri) = self.vox_rec_near_bell([x, y, z]) else { return };
        // A4-6: a stranger of a village with a Ledger only makes the sound
        if let (Some(name), Some(v)) = (ringer, self.vox.as_ref().and_then(|v| v.villages.get(ri))) {
            if crate::vox_ext::ledger::role_of(v, name) == crate::vox_ext::ledger::Role::Stranger && v.ledger.is_some() {
                return;
            }
        }
        // a hostile in the village: the alarm (the look rings it only while a player is near the bell, which the ringer is)
        let (now, tod) = (self.time, (self.day_time % 24_000) as i32);
        let vid = self.vox.as_ref().map_or(0, |v| v.villages[ri].id);
        // (a quick clicker costs one look per 10 ticks per bell, not one per click)
        let look = self.vox.as_ref().is_none_or(|v| v.rt.bell_look.get(&(x, y, z)).is_none_or(|&t| now.saturating_sub(t) >= 10 || t > now));
        if look {
            if let Some(v) = self.vox.as_mut() {
                if v.rt.bell_look.len() > 64 {
                    v.rt.bell_look.retain(|_, t| now.saturating_sub(*t) < 10);
                }
                v.rt.bell_look.insert((x, y, z), now);
            }
            self.vox_alarm_look(&cfg, ri);
        }
        // VOX-THREATS hook 6b: a player's ring is the alarm when a threat is near; with nothing there the villagers near the bell look around
        self.vox_threat_bell_rung(ri, [x, y, z], true, false, None);
        let alarm = self.vox.as_ref().is_some_and(|v| ev_alarm_active(v.rt.alarm.get(&vid).copied(), now));
        if alarm || (13_000..23_500).contains(&tod) {
            return;
        }
        // by day: the gather
        let Some(vox) = self.vox.as_mut() else { return };
        if vox.rt.show.get(&vid).is_some_and(|&(kind, end)| kind != show_kind::CALL && now < end) {
            return;
        }
        vox.rt.show.insert(vid, (show_kind::CALL, now + i64::from(cfg.bell_call_ticks)));
        vox.rt.show_step.insert(call_key(vid), bell_hash([x, y, z]));
    }

    /// The record of the village a bell at `bell` belongs to: the nearest centre within the village's radius (and a margin of 16).
    fn vox_rec_near_bell(&self, bell: [i32; 3]) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        let d2 = |c: (i32, i32, i32)| (c.0 - bell[0]) as i64 * (c.0 - bell[0]) as i64 + (c.2 - bell[2]) as i64 * (c.2 - bell[2]) as i64;
        vox.villages
            .iter()
            .enumerate()
            .filter(|(_, r)| d2(r.center) <= (r.radius.max(16) as i64 + 16).pow(2))
            .min_by_key(|(_, r)| d2(r.center))
            .map(|(i, _)| i)
    }

    /// Whether the gather a player called at village `vid` covers a villager whose bell is `bell` (called from `vox_events_pick` for a show of kind CALL).
    pub(in crate::world) fn vox_call_covers(&self, vid: i32, bell: [i32; 3]) -> bool {
        self.vox.as_ref().and_then(|v| v.rt.show_step.get(&call_key(vid)).copied()) == Some(bell_hash(bell))
    }
}

fn ev_alarm_active(state: Option<(i64, i64)>, now: i64) -> bool {
    crate::vox_ext::events::alarm_active(state, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::{VoxVillage, VoxWorld};
    use std::sync::Arc;

    const BELL: i32 = 216;

    fn flat_world() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -3..=3 {
            for cz in -3..=3 {
                w.insert_chunk(crate::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w
    }

    fn village_with_bell(day: bool) -> World {
        let mut w = flat_world();
        let cfg = Arc::new(VoxConfig::default());
        let mut vox = VoxWorld::new(cfg);
        vox.villages.push(VoxVillage { id: 4, center: (8, 64, 8), radius: 32, ..Default::default() });
        w.vox = Some(Box::new(vox));
        w.time = 1_000;
        w.day_time = if day { 4_000 } else { 16_000 };
        w.set_block_with_metadata(10, 65, 10, 1, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 1, 3);
        w
    }

    #[test]
    fn ringing_by_day_calls_a_gather_that_covers_only_the_villagers_of_that_bell() {
        let mut w = village_with_bell(true);
        w.bell_ring(10, 64, 10, None);
        let vox = w.vox.as_ref().unwrap();
        assert_eq!(vox.rt.show.get(&4), Some(&(show_kind::CALL, 1_600)));
        assert!(w.vox_call_covers(4, [10, 64, 10]) && !w.vox_call_covers(4, [11, 64, 10]) && !w.vox_call_covers(5, [10, 64, 10]));
    }

    #[test]
    fn a_running_director_show_is_not_replaced_and_a_night_ring_without_a_hostile_is_only_the_sound() {
        let mut w = village_with_bell(true);
        w.vox.as_mut().unwrap().rt.show.insert(4, (show_kind::FEAST, 5_000));
        w.bell_ring(10, 64, 10, None);
        assert_eq!(w.vox.as_ref().unwrap().rt.show.get(&4), Some(&(show_kind::FEAST, 5_000)));
        let mut n = village_with_bell(false);
        n.bell_ring(10, 64, 10, None);
        let vox = n.vox.as_ref().unwrap();
        assert!(vox.rt.show.is_empty() && vox.rt.alarm.is_empty());
    }

    #[test]
    fn ringing_where_there_is_no_bell_or_no_overhaul_does_nothing_but_the_sound() {
        let mut w = village_with_bell(true);
        w.bell_ring(11, 64, 11, None);
        assert!(w.vox.as_ref().unwrap().rt.show.is_empty());
        let mut plain = flat_world();
        plain.set_block_with_metadata(10, 65, 10, 1, 0, 3);
        plain.set_block_with_metadata(10, 64, 10, BELL, 1, 3);
        plain.bell_ring(10, 64, 10, None);
        assert!(plain.vox.is_none());
    }

    #[test]
    fn a_bell_on_the_ground_is_inert_no_ring_no_gather_no_village_heart() {
        let mut w = village_with_bell(true);
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 0, 3);
        w.log_sounds = true;
        w.bell_ring(10, 64, 10, None);
        assert!(w.vox.as_ref().unwrap().rt.show.is_empty(), "no gather");
        assert!(w.heard.is_empty(), "no ring");
        assert_eq!(w.vox_nearest_bell(8, 64, 8, 20), None, "the village has no bell");
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_FREE, "looked at once, the legacy ground bell is marked");
        // hanging it under the block above makes it work
        w.set_block_with_metadata(10, 65, 10, 1, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 1, 3);
        assert_eq!(w.vox_nearest_bell(8, 64, 8, 20), Some([10, 64, 10]));
        // a legacy wall bell (the dropped form) with no fence beside it is converted to the floor form: inert
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 4, 3);
        assert_eq!(w.vox_nearest_bell(8, 64, 8, 20), None, "no fence on its east side");
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_FREE);
    }

    /// Playtest 1115 review (3): a bell of an older world (metadata 0) is migrated once, the first time it is looked at.
    #[test]
    fn a_legacy_bell_is_migrated_once_by_what_is_around_it() {
        let mut w = village_with_bell(true);
        // a solid block above: hangs under it
        w.set_block_with_metadata(10, 64, 10, BELL, 0, 3);
        assert!(w.bell_functions(10, 64, 10));
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_CEILING);
        // a fence above: hangs under it
        w.set_block_with_metadata(10, 65, 10, 85, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 0, 3);
        assert!(w.bell_functions(10, 64, 10));
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_CEILING);
        // a fence post beside it (east), air above both: the arm and the top of the post are added, it hangs (no wall form any more)
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(11, 64, 10, 85, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 0, 3);
        assert!(w.bell_functions(10, 64, 10));
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_CEILING);
        assert_eq!((w.get_block(10, 65, 10), w.get_block(11, 65, 10)), (85, 85), "the arm over the bell and the post's top");
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(11, 65, 10, 0, 0, 3);
        // a fence post beside it whose top holds another block (review: the post's top is cosmetic): the arm is placed all the same, it hangs
        w.set_block_with_metadata(11, 65, 10, 4, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 0, 3);
        assert!(w.bell_functions(10, 64, 10));
        assert_eq!((w.get_block_metadata(10, 64, 10), w.get_block(10, 65, 10), w.get_block(11, 65, 10)), (vb::BELL_CEILING, 85, 4));
        w.set_block_with_metadata(11, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        // free-standing: marked inert, and stays so (no migration again)
        w.set_block_with_metadata(11, 64, 10, 0, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 0, 3);
        assert!(!w.bell_functions(10, 64, 10));
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_FREE);
        w.set_block_with_metadata(10, 65, 10, 1, 0, 3);
        assert!(!w.bell_functions(10, 64, 10), "a bell placed standing is not migrated under a block built over it later");
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_FREE);
        // a migrated bell is untouched by the neighbours changing (the free one stays, as before)
        w.neighbor_changed(10, 64, 10, 0);
        assert_eq!(w.get_block(10, 64, 10), BELL);
    }

    #[test]
    fn a_legacy_well_bell_gets_its_gallows_and_a_bell_on_a_plain_roof_outside_a_village_does_not() {
        let roof = |w: &mut World| {
            for dx in 0..3 {
                for dz in 0..3 {
                    w.set_block_with_metadata(10 + dx, 63, 10 + dz, 4, 0, 3);
                }
            }
            w.set_block_with_metadata(11, 64, 11, BELL, 0, 3);
        };
        // no village: stands free, inert
        let mut w = flat_world();
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        roof(&mut w);
        assert!(!w.bell_functions(11, 64, 11));
        assert_eq!(w.get_block_metadata(11, 64, 11), vb::BELL_FREE);
        // in a village: hung from a small gallows of fences
        let mut w = flat_world();
        let v = w.villages.new_village();
        w.villages.arena[v].center = (11, 64, 11);
        w.villages.arena[v].radius = 32;
        w.villages.list.push(v);
        roof(&mut w);
        assert!(w.bell_functions(11, 64, 11), "the well's bell keeps working");
        assert_eq!(w.get_block_metadata(11, 64, 11), vb::BELL_CEILING);
        assert_eq!(w.get_block(11, 65, 11), 85, "from the arm of a gallows");
        assert_eq!(w.get_block(12, 64, 11), 85, "on its post");
    }

    fn with_ledger(mut w: World) -> World {
        let v = &mut w.vox.as_mut().unwrap().villages[0];
        v.ledger = Some(crate::chunk::BlockPos { x: 9, y: 64, z: 9 });
        v.kings = vec!["King".to_string()];
        v.members = vec!["Mem".to_string()];
        w
    }

    #[test]
    fn a_strangers_ring_is_only_the_sound_while_members_and_kings_call_the_gather() {
        for (who, calls) in [("Stranger", false), ("stranger2", false), ("Mem", true), ("mem", true), ("King", true)] {
            let mut w = with_ledger(village_with_bell(true));
            w.log_sounds = true;
            w.bell_ring(10, 64, 10, Some(who));
            let vox = w.vox.as_ref().unwrap();
            assert_eq!(vox.rt.show.contains_key(&4), calls, "{who}");
            assert!(vox.rt.bell_look.is_empty() == !calls, "the stranger's ring runs no alarm look: {who}");
        }
        // a night ring of a stranger with a hostile about is no alarm either (no look is run)
        let mut n = with_ledger(village_with_bell(false));
        n.bell_ring(10, 64, 10, Some("Stranger"));
        assert!(n.vox.as_ref().unwrap().rt.alarm.is_empty() && n.vox.as_ref().unwrap().rt.bell_look.is_empty());
    }

    #[test]
    fn a_village_without_a_ledger_answers_anyone() {
        let mut w = village_with_bell(true);
        w.bell_ring(10, 64, 10, Some("Whoever"));
        assert_eq!(w.vox.as_ref().unwrap().rt.show.get(&4), Some(&(show_kind::CALL, 1_600)));
    }

    /// Playtest 0.7.16 item 14: a bell of an older world in the dropped wall form (metadata 2..=5) is converted to the nearest valid form: hung from a gallows over its
    /// own fence post when there is room, under a block above, else the floor form; a neighbour changing converts it too, and it never drops for it.
    #[test]
    fn a_legacy_wall_bell_is_converted_to_the_nearest_valid_form() {
        // (meta, the side its fence is on)
        for (meta, (dx, dz)) in [(2, (0, 1)), (3, (0, -1)), (4, (1, 0)), (5, (-1, 0))] {
            // its fence post with room above: an arm and the post's top, the hanging form
            let mut w = village_with_bell(true);
            w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
            w.set_block_with_metadata(10 + dx, 64, 10 + dz, 85, 0, 3);
            w.set_block_with_metadata(10, 64, 10, BELL, meta, 3);
            assert!(w.bell_functions(10, 64, 10), "meta {meta}");
            assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_CEILING, "meta {meta}");
            assert_eq!(w.get_block(10, 65, 10), 85, "meta {meta}: the arm");
            // a block above: under it
            let mut w = village_with_bell(true);
            w.set_block_with_metadata(10 + dx, 64, 10 + dz, 85, 0, 3);
            w.set_block_with_metadata(10, 64, 10, BELL, meta, 3);
            assert!(w.bell_functions(10, 64, 10), "meta {meta}");
            assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_CEILING, "meta {meta}");
            // the fence is gone and nothing above: the floor form, and the bell stays (it is not dropped)
            let mut w = village_with_bell(true);
            w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
            w.set_block_with_metadata(10, 64, 10, BELL, meta, 3);
            w.neighbor_changed(10, 64, 10, 0);
            assert_eq!((w.get_block(10, 64, 10), w.get_block_metadata(10, 64, 10)), (BELL, vb::BELL_FREE), "meta {meta}");
            assert!(!w.bell_functions(10, 64, 10));
        }
        // no wall form is ever made: a click on a fence's side gives the floor form (or hangs under a block above)
        let mut w = flat_world();
        w.set_block_with_metadata(11, 64, 10, 85, 0, 3);
        for face in 2..=5 {
            assert_eq!(w.bell_placement_meta(10, 64, 10, face), vb::BELL_FREE, "face {face}");
        }
        w.set_block_with_metadata(10, 65, 10, 1, 0, 3);
        assert_eq!(w.bell_placement_meta(10, 64, 10, 4), vb::BELL_CEILING);
        assert_eq!(w.bell_placement_meta(10, 64, 10, 1), vb::BELL_FREE, "the top of the block below");
    }

    /// Review (MED): converting a wall bell never leaves the village without its heart for a cosmetic reason: a torch on the post, a slab or a torch over the bell, a
    /// nether brick fence, tall grass above.
    #[test]
    fn a_legacy_wall_bell_with_a_torch_or_a_slab_around_it_still_works() {
        // a torch on the post's top: the arm is placed all the same
        let mut w = village_with_bell(true);
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(11, 64, 10, 85, 0, 3);
        w.set_block_with_metadata(11, 65, 10, 50, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 4, 3);
        assert!(w.bell_functions(10, 64, 10), "a torch on the post");
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_CEILING);
        assert_eq!(w.get_block(11, 65, 10), 50, "the torch stays");
        // the post's own id: a nether brick fence stays one
        let mut w = village_with_bell(true);
        w.set_block_with_metadata(10, 65, 10, 0, 0, 3);
        w.set_block_with_metadata(11, 64, 10, 113, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 4, 3);
        assert!(w.bell_functions(10, 64, 10));
        assert_eq!((w.get_block(10, 65, 10), w.get_block(11, 65, 10)), (113, 113));
        // tall grass above the bell is replaced by the arm
        let mut w = village_with_bell(true);
        w.set_block_with_metadata(10, 65, 10, 31, 1, 3);
        w.set_block_with_metadata(11, 64, 10, 85, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 4, 3);
        assert!(w.bell_functions(10, 64, 10));
        assert_eq!((w.get_block(10, 65, 10), w.get_block_metadata(10, 64, 10)), (85, vb::BELL_CEILING));
        // water (not air, not replaceable, not solid) above the bell cannot take the arm: the wall bell stays as it is and works (its side fence is there)
        let mut w = village_with_bell(true);
        w.set_block_with_metadata(10, 65, 10, 9, 0, 3);
        w.set_block_with_metadata(11, 64, 10, 85, 0, 3);
        w.set_block_with_metadata(10, 64, 10, BELL, 4, 3);
        assert!(w.bell_functions(10, 64, 10), "the legacy wall bell is kept");
        assert_eq!(w.get_block_metadata(10, 64, 10), 4);
        assert_eq!(w.vox_nearest_bell(8, 64, 8, 20), Some([10, 64, 10]), "the village keeps its heart");
        // ... and once the fence is gone it is the floor form
        w.set_block_with_metadata(11, 64, 10, 0, 0, 3);
        assert!(!w.bell_functions(10, 64, 10));
        assert_eq!(w.get_block_metadata(10, 64, 10), vb::BELL_FREE);
    }
}
