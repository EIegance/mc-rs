//! VOX sleep (alpha 3, A3-2a, audit F3): a villager at its bed at night lies down. Within 1.5 blocks of the bed head it snaps onto the bed (the yaw of the bed's
//! direction), sets `flag::SLEEPING_NOW` (the clients draw the lying pose; the alarm skips sleepers) and the bed's occupied bit; a hit wakes it for the rest of
//! the night (`flag::WOKEN`, it steps out of the bed); the end of the phase (`vox_goal_stop`: dawn, an alarm, a flight) wakes it too.

use super::super::beds::BED_OFFSETS;
use super::*;
use crate::vox_ext::types::flag;
use super::schedule::vox_mut;

/// `BedBlock` orientation in degrees by the direction in the bed's metadata (`getBedOrientationInDegrees`).
pub(in crate::world) const BED_YAW: [f32; 4] = [90.0, 0.0, 270.0, 180.0];
/// Horizontal reach (blocks) of the snap onto the bed.
pub(in crate::world) const SNAP_REACH: f64 = 1.5;
/// A walk that ended this close to the bed (it cannot get closer: a nook) snaps too.
pub(in crate::world) const SNAP_REACH_STUCK: f64 = 2.5;

impl World {
    /// Whether `e` is close enough to the bed head to lie down: within `SNAP_REACH` horizontally, or within `SNAP_REACH_STUCK` once its path is done.
    pub(in crate::world) fn vox_bed_near(&mut self, e: &EntityBase, bed: (i32, i32, i32), path_done: bool) -> bool {
        let (dx, dz) = (e.x - (bed.0 as f64 + 0.5), e.z - (bed.2 as f64 + 0.5));
        let dy = (e.y - bed.1 as f64).abs();
        let h = dx * dx + dz * dz;
        if dy > 1.6 {
            return false;
        }
        if h <= SNAP_REACH * SNAP_REACH {
            return true;
        }
        // the longer reach of a stuck walk only with a clear line to the bed (no snapping into a bed through a wall)
        path_done && h <= SNAP_REACH_STUCK * SNAP_REACH_STUCK && self.ray_trace((e.x, e.y + 0.8, e.z), (bed.0 as f64 + 0.5, bed.1 as f64 + 0.8, bed.2 as f64 + 0.5)).is_none()
    }

    /// One tick of a villager that is at its bed in the sleep phase. Returns whether it is lying in the bed.
    pub(in crate::world) fn vox_sleep_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, bed: (i32, i32, i32)) -> bool {
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        if v.flags & flag::WOKEN != 0 {
            self.vox_wake(ax);
            return false;
        }
        let sleeping = v.flags & flag::SLEEPING_NOW != 0;
        if sleeping && l.damaged_timer > 0 {
            // a hit wakes it: up for the rest of the night, out of the bed
            self.vox_wake(ax);
            vox_mut(ax).flags |= flag::WOKEN;
            let c = self.vox_approach(bed);
            e.set_position(c.0 as f64 + 0.5, c.1 as f64, c.2 as f64 + 0.5);
            return false;
        }
        let meta = self.get_block_metadata(bed.0, bed.1, bed.2);
        if self.get_block(bed.0, bed.1, bed.2) != 26 || meta & 8 == 0 {
            // (no bed any more: up, not drawn lying on the floor)
            self.vox_wake(ax);
            return false;
        }
        if !sleeping {
            vox_mut(ax).flags |= flag::SLEEPING_NOW;
            if meta & 4 == 0 {
                self.bed_update_state(bed.0, bed.1, bed.2, true);
            }
        }
        // on the bed, between the head and the foot (the foot is the head less the offset of the bed's direction), facing as the bed does
        let f = (meta & 3) as usize;
        let (ox, oz) = (BED_OFFSETS[f][0] as f64, BED_OFFSETS[f][1] as f64);
        e.set_position(bed.0 as f64 + 0.5 - ox * 0.5, bed.1 as f64 + 0.5625, bed.2 as f64 + 0.5 - oz * 0.5);
        e.velocity_x = 0.0;
        e.velocity_y = 0.0;
        e.velocity_z = 0.0;
        e.yaw = BED_YAW[f];
        l.body_yaw = BED_YAW[f];
        l.last_body_yaw = BED_YAW[f];
        l.head_yaw = BED_YAW[f];
        l.last_head_yaw = BED_YAW[f];
        // audit M1: the sleeper heals in its bed
        self.vox_rest_heal(e, l, ax);
        true
    }

    /// Clears the sleeping flag and the bed's occupied bit (the end of the sleep phase, a hit).
    pub(in crate::world) fn vox_wake(&mut self, ax: &mut AnimalCtx) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if v.flags & flag::SLEEPING_NOW == 0 {
            return;
        }
        let bed = v.bed;
        vox_mut(ax).flags &= !flag::SLEEPING_NOW;
        if let Some([x, y, z]) = bed {
            // (a player who slept there since has its own occupied state: `BedBlock.use` re-reads it)
            if self.get_block(x, y, z) == 26 {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 != 0 && m & 4 != 0 {
                    self.bed_update_state(x, y, z, false);
                }
            }
        }
    }
}
