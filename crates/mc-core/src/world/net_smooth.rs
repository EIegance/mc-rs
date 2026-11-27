//! MOB-WALL-SNAP (`entity_net_smooth`), the client's half: a remote body (a mob, a bat, another player) is never carried into a block by what the
//! server told the client. Vanilla's client moves it 1/3 of the way to each position packet with `setPosition` and then runs its physics with the
//! packet's velocity; neither looks at blocks, and the collision of `Entity.move` only stops a box that is wholly on one side of a block, so a mob
//! that is a hair inside a wall (the packet's 1/32 block rounding, a lerp that cut a corner) is carried further in until the next packet pulls it back:
//! mobs seem to walk through walls and fences and snap back. With [`World::remote_net_smooth`] on:
//!
//! * a lerp step that is not the last is clipped by the blocks (`y`, then `x`, then `z`, as `Entity.move` does, without its step-up, sounds or
//!   zeroed velocity); the last step puts the body at the exact place the server gave, so nothing accumulates and a body that really moved (a piston, a
//!   teleport of more than two blocks) still arrives;
//! * before a remote mob travels, a velocity component that points deeper into a block its box already overlaps is dropped.
//!
//! With the flag off (the default of a `World`) none of this runs and the client is the vanilla one.

use super::*;
use crate::entity::{Aabb, EntityBase, LivingBase};
use crate::math_helper::wrap_degrees_d;
use super::client_mobs::ClientLerp;

/// How far a box is shrunk before the blocks are asked (touching a face is not overlapping it).
const EPS: f64 = 1.0E-7;
/// The deepest a box may be inside a floor and be lifted onto it by [`World::net_smooth_guard`] (the 1/32 block rounding of a position packet is 0.03125).
const FLOOR_SLACK: f64 = 0.05;
/// A step of more than this many blocks (squared) is a teleport: placed at once.
const TELEPORT_SQ: f64 = 4.0;

impl World {
    /// [`World::client_lerp`] with the blocks in the way of an intermediate step (see the module). The same as `client_lerp` with the flag off.
    pub fn client_lerp_smooth(&mut self, e: &mut EntityBase, l: &mut LivingBase, lerp: &mut ClientLerp) -> bool {
        if !self.remote_net_smooth {
            return World::client_lerp(e, l, lerp);
        }
        if l.jumping_cooldown > 0 {
            l.jumping_cooldown -= 1;
        }
        if lerp.steps <= 0 {
            return false;
        }
        let n = lerp.steps as f64;
        let x = e.x + (lerp.x - e.x) / n;
        let y = e.y + (lerp.y - e.y) / n;
        let z = e.z + (lerp.z - e.z) / n;
        let dyaw = wrap_degrees_d(lerp.yaw as f64 - e.yaw as f64);
        e.yaw = (e.yaw as f64 + dyaw / n) as f32;
        l.pitch = (l.pitch as f64 + (lerp.pitch as f64 - l.pitch as f64) / n) as f32;
        let last = lerp.steps == 1;
        lerp.steps -= 1;
        self.smooth_place(e, x, y, z, last);
        e.yaw %= 360.0;
        l.pitch %= 360.0;
        true
    }

    /// Puts `e` at `(x, y, z)`, one step of an interpolation: with the flag on and `last` false, as far as the blocks let its box go.
    pub fn smooth_place(&mut self, e: &mut EntityBase, x: f64, y: f64, z: f64, last: bool) {
        if !self.remote_net_smooth || last || e.no_clip || e.vehicle.is_some() || e.rider.is_some() {
            e.set_position(x, y, z);
            return;
        }
        let (dx, dy, dz) = (x - e.x, y - e.y, z - e.z);
        if (dx == 0.0 && dy == 0.0 && dz == 0.0) || dx * dx + dy * dy + dz * dz > TELEPORT_SQ {
            e.set_position(x, y, z);
            return;
        }
        let mut shape = e.shape.contract(EPS, EPS, EPS);
        let mut boxes = std::mem::take(&mut self.collide_buf);
        boxes.clear();
        self.block_collisions_into(&shape.expanded(dx, dy, dz), &mut boxes, false);
        if boxes.is_empty() {
            self.collide_buf = boxes;
            e.set_position(x, y, z);
            return;
        }
        let feet = shape.min_y;
        let step = e.step_height as f64;
        let (mut cx, mut cy, mut cz) = (dx, dy, dz);
        for b in &boxes {
            cy = b.intersect_y(&shape, cy);
        }
        shape.move_by(0.0, cy, 0.0);
        // (a block the body can step onto - a slab, a stair's low half, a carpet - does not hold it: the walk up is the server's)
        for b in boxes.iter().filter(|b| !steppable(b, feet, step)) {
            cx = b.intersect_x(&shape, cx);
        }
        shape.move_by(cx, 0.0, 0.0);
        for b in boxes.iter().filter(|b| !steppable(b, feet, step)) {
            cz = b.intersect_z(&shape, cz);
        }
        self.collide_buf = boxes;
        e.set_position(e.x + cx, e.y + cy, e.z + cz);
    }

    /// Before a remote mob travels (flag on): a velocity component that points deeper into a block its box overlaps or touches is dropped. The axis
    /// of a block is the one the box overlaps it least on (a floor under the feet is a y contact, a wall a x or z one). `Entity.move` itself only
    /// clamps a box that is wholly on one side of a block, so a box a hair inside (the rounding of a position, an exact position that differs from
    /// the wall by 1e-8) would otherwise be carried through.
    pub(super) fn net_smooth_guard(&mut self, e: &mut EntityBase) {
        if e.no_clip || e.vehicle.is_some() || (e.velocity_x == 0.0 && e.velocity_y == 0.0 && e.velocity_z == 0.0) {
            return;
        }
        let probe = e.shape.grown(EPS * 10.0, EPS * 10.0, EPS * 10.0);
        let mut boxes = std::mem::take(&mut self.collide_buf);
        boxes.clear();
        self.block_collisions_into(&probe, &mut boxes, false);
        let centre = |b: &Aabb| ((b.min_x + b.max_x) * 0.5, (b.min_y + b.max_y) * 0.5, (b.min_z + b.max_z) * 0.5);
        let (ex, ey, ez) = centre(&e.shape);
        let (feet, step) = (e.shape.min_y, e.step_height as f64);
        let s = e.shape;
        let mut lifted = false;
        for b in &boxes {
            let depth = (
                s.max_x.min(b.max_x) - s.min_x.max(b.min_x),
                s.max_y.min(b.max_y) - s.min_y.max(b.min_y),
                s.max_z.min(b.max_z) - s.min_z.max(b.min_z),
            );
            let (bx, by, bz) = centre(b);
            if depth.1 <= depth.0 && depth.1 <= depth.2 {
                if e.velocity_y * (by - ey) > 0.0 {
                    if by < ey && depth.1 <= FLOOR_SLACK {
                        // a floor under the box. Resting ON it (depth 0) is not "deeper into the block": the move of this tick has to press the box
                        // into it, or `onGround` is false and a standing chicken flaps its wings (the vertical velocity is the gravity of the tick
                        // before: `Entity.move` runs first). A box a hair INSIDE it (the rounding of a position) is lifted onto it, the velocity
                        // is kept, and the move stops it there.
                        if depth.1 > 0.0 && !lifted {
                            lifted = true;
                            e.set_position(e.x, e.y + depth.1 + 1.0E-9, e.z);
                        }
                    } else {
                        e.velocity_y = 0.0;
                    }
                }
            } else if !steppable(b, feet, step) {
                if depth.0 <= depth.2 {
                    if e.velocity_x * (bx - ex) > 0.0 {
                        e.velocity_x = 0.0;
                    }
                } else if e.velocity_z * (bz - ez) > 0.0 {
                    e.velocity_z = 0.0;
                }
            }
        }
        self.collide_buf = boxes;
    }
}

/// A block box the body can walk up onto: its top is above the feet but within the step height.
fn steppable(b: &Aabb, feet: f64, step: f64) -> bool {
    b.max_y > feet + EPS && b.max_y <= feet + step.max(0.5) + EPS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{MobKind, PathMob};
    use super::super::client_mobs::ClientMobCtx;

    /// A client world: a stone floor (top at y 4) over x, z 0..40, nothing else.
    fn client_world(smooth: bool) -> World {
        let mut w = World::new(true);
        w.is_multiplayer = true;
        for cx in 0..3 {
            for cz in 0..3 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        for x in 0..40 {
            for z in 0..40 {
                w.set_block_with_metadata(x, 3, z, 1, 0, 0);
            }
        }
        w.remote_net_smooth = smooth;
        w
    }

    fn zombie(w: &mut World, x: f64, z: f64) -> PathMob {
        let mut m = w.new_animal(MobKind::Zombie, x, 4.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 4.0, z, 0.0, 0.0);
        m
    }

    /// One client tick of a remote mob as the client's entity table runs it.
    fn tick(w: &mut World, m: &mut PathMob, lerp: &mut ClientLerp) {
        let lookup = |_: i32| None;
        let lerped = w.client_lerp_smooth(&mut m.base, &mut m.living, lerp);
        let ctx = ClientMobCtx { rider: None, crystals: &[], entity: &lookup };
        w.client_mob_tick(m, lerped, lerp, &ctx);
    }

    /// The vanilla packet's value of a coordinate and the precise one the channel gives.
    fn as_sent(x: f64, precise: bool) -> f64 {
        let sent = (x * 32.0).floor() as i32;
        if precise {
            mc_net_apply(sent, x)
        } else {
            sent as f64 / 32.0
        }
    }

    /// `prec_channel::apply(sent, residual(x, sent))` without the dependency (mc-core does not use mc-net): the fixed-point of the channel, 2^20.
    fn mc_net_apply(sent: i32, x: f64) -> f64 {
        const SCALE: f64 = 1_048_576.0;
        let r = ((x * 32.0 - sent as f64) * SCALE).round();
        (sent as f64 + r / SCALE) / 32.0
    }

    /// The doc's test: a zombie pressed against a wall on its -x side (box min x == the wall's max x), the server's position in 1/32 blocks (floor),
    /// a velocity packet of (-0.1, 0, 0) and a move packet every 3 ticks for 30 ticks.
    fn wall_run(smooth: bool) -> (f64, f64) {
        let mut w = client_world(smooth);
        // the wall: x 19 (its max x is 20.0), over the floor
        for z in 0..40 {
            for y in 4..7 {
                w.set_block_with_metadata(19, y, z, 1, 0, 0);
            }
        }
        let half = 0.6f32 as f64 / 2.0;
        let server_x = 20.0 + half;
        let mut m = zombie(&mut w, server_x, 25.5);
        let mut lerp = ClientLerp::default();
        let (mut deepest, mut off_at_final) = (0.0f64, 0.0f64);
        for t in 0..30 {
            if t % 3 == 0 {
                lerp = ClientLerp { steps: 3, x: as_sent(server_x, smooth), y: 4.0, z: 25.5, yaw: 0.0, pitch: 0.0 };
                m.base.velocity_x = -0.1;
            }
            tick(&mut w, &mut m, &mut lerp);
            deepest = deepest.max(20.0 - m.base.shape.min_x);
            if t % 3 == 2 {
                off_at_final = off_at_final.max((m.base.x - server_x).abs());
            }
        }
        (deepest, off_at_final)
    }

    #[test]
    fn off_a_wall_pressed_mob_is_drawn_inside_the_wall_as_in_vanilla() {
        let (deepest, _) = wall_run(false);
        assert!(deepest > 1.0 / 32.0 * 0.5, "vanilla penetrates by the rounding: {deepest}");
    }

    #[test]
    fn on_a_wall_pressed_mob_never_enters_the_wall_and_ends_each_lerp_at_the_servers_position() {
        let (deepest, off) = wall_run(true);
        assert!(deepest <= 1e-6, "penetration {deepest}");
        assert!(off <= 1e-6, "the position after the last step is the server's: {off}");
    }

    /// Without the channel (no residual) the client alone still never goes deeper than the rounding put it: the velocity into the wall is dropped.
    #[test]
    fn on_without_exact_positions_the_mob_is_not_carried_further_in() {
        let mut w = client_world(true);
        for z in 0..40 {
            for y in 4..7 {
                w.set_block_with_metadata(19, y, z, 1, 0, 0);
            }
        }
        let half = 0.6f32 as f64 / 2.0;
        let server_x = 20.0 + half;
        let mut m = zombie(&mut w, server_x, 25.5);
        let mut lerp = ClientLerp::default();
        let mut deepest = 0.0f64;
        for t in 0..30 {
            if t % 3 == 0 {
                lerp = ClientLerp { steps: 3, x: as_sent(server_x, false), y: 4.0, z: 25.5, yaw: 0.0, pitch: 0.0 };
                m.base.velocity_x = -0.1;
            }
            tick(&mut w, &mut m, &mut lerp);
            deepest = deepest.max(20.0 - m.base.shape.min_x);
        }
        let rounding = server_x - as_sent(server_x, false);
        assert!(deepest <= rounding + 1e-6, "{deepest} vs the rounding {rounding}");
    }

    /// The doc's second case: two server positions on either side of a post; the straight line between them cuts the post's corner.
    fn corner_run(smooth: bool) -> (bool, f64) {
        let mut w = client_world(smooth);
        for y in 4..7 {
            w.set_block_with_metadata(22, y, 20, 1, 0, 0);
        }
        let post = Aabb::new(22.0, 4.0, 20.0, 23.0, 7.0, 21.0);
        let (a, b) = ((21.5, 20.5), (22.5, 19.5));
        let mut m = zombie(&mut w, a.0, a.1);
        let mut lerp = ClientLerp { steps: 3, x: b.0, y: 4.0, z: b.1, yaw: 0.0, pitch: 0.0 };
        let mut entered = false;
        let mut miss = f64::MAX;
        for t in 0..3 {
            tick(&mut w, &mut m, &mut lerp);
            if t < 2 {
                entered |= m.base.shape.contract(1e-6, 1e-6, 1e-6).intersects(&post);
            } else {
                miss = (m.base.x - b.0).abs().max((m.base.z - b.1).abs());
            }
        }
        (entered, miss)
    }

    #[test]
    fn off_the_lerp_cuts_the_posts_corner_as_in_vanilla() {
        assert!(corner_run(false).0);
    }

    #[test]
    fn on_no_tick_of_the_lerp_enters_the_post_and_the_last_step_arrives() {
        let (entered, miss) = corner_run(true);
        assert!(!entered);
        assert!(miss < 1e-9, "{miss}");
    }

    /// PT22-B1: a mob that stands on a floor is on the ground on every tick with the flag on, as it is with the flag off: `Entity.move` runs before the gravity,
    /// so the velocity the tick starts with is the pull of the tick before, and the guard must not drop it for a floor the box only rests on (then no
    /// move ever hits the floor, `onGround` stays false and a chicken flaps its wings all the time).
    #[test]
    fn a_standing_mob_is_on_the_ground_with_the_flag_on_and_off() {
        for smooth in [false, true] {
            for (kind, hair) in [(MobKind::Chicken, 0.0), (MobKind::Zombie, 0.0), (MobKind::Chicken, -1.0 / 32.0), (MobKind::Zombie, -1.0E-8)] {
                if !smooth && hair != 0.0 {
                    // (vanilla's own physics lets a box inside the floor sink: the case the flag is for)
                    continue;
                }
                let mut w = client_world(smooth);
                let mut m = w.new_animal(kind, 10.5, 4.0 + hair, 10.5);
                World::set_position_and_angles(&mut m.base, &mut m.living, 10.5, 4.0 + hair, 10.5, 0.0, 0.0);
                let mut lerp = ClientLerp::default();
                let mut air = 0;
                for t in 0..40 {
                    tick(&mut w, &mut m, &mut lerp);
                    if t >= 3 && !m.base.on_ground {
                        air += 1;
                    }
                }
                assert_eq!(air, 0, "smooth {smooth}, {kind:?}, {hair}: airborne for {air} of 37 ticks");
                assert!((m.base.y - 4.0).abs() < 1e-6, "smooth {smooth}, {kind:?}, {hair}: y {}", m.base.y);
            }
        }
    }

    /// A body far from the last place (a teleport, a piston) is put there at once, and an empty neighbourhood is the plain lerp.
    #[test]
    fn a_teleport_and_an_open_field_are_not_held() {
        let mut w = client_world(true);
        let mut m = zombie(&mut w, 5.5, 5.5);
        let mut lerp = ClientLerp { steps: 3, x: 15.5, y: 4.0, z: 5.5, yaw: 0.0, pitch: 0.0 };
        w.smooth_place(&mut m.base, 15.5, 4.0, 5.5, false);
        assert_eq!(m.base.x, 15.5, "more than two blocks: at once");
        let mut m2 = zombie(&mut w, 5.5, 5.5);
        w.smooth_place(&mut m2.base, 6.5, 4.0, 5.5, false);
        assert_eq!(m2.base.x, 6.5);
        // the same with the flag off is `client_lerp`'s own step
        w.remote_net_smooth = false;
        let mut m3 = zombie(&mut w, 5.5, 5.5);
        assert!(w.client_lerp_smooth(&mut m3.base, &mut m3.living, &mut lerp));
        assert!((m3.base.x - (5.5 + 10.0 / 3.0)).abs() < 1e-12);
    }
}
