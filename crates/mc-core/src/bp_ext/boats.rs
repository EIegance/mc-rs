//! `bp_boats`: modern boats (1.21.x `AbstractBoat`), the numbers and the pure rules (the world code is `world/boats_modern.rs`).
//!
//! 1.6.4: the rider's look direction is the heading, the boat speeds up to 0.35 and breaks into planks and sticks on a fast bump. Modern:
//! A / D turn the boat (`deltaRotation`, at most 10 degrees a tick), W / S push it forward (0.04) or back (0.005) along its heading, the water's
//! friction (0.9 a tick) makes the top speed `0.04 / (1 - 0.9)` = 0.4 blocks a tick, and nothing a boat bumps into breaks it - only a player's
//! punches do, and they drop the boat item.
//!
//! What this port keeps of 1.6.4 on purpose (user 2026-10-29): the model, the 1.5 x 0.6 box, the seat (0.4 along the heading, [`seat_offset`]),
//! one rider, no paddles, and NO ice gliding: [`ground_friction`] is 0.6 on every block.
//!
//! The heading is 1.6.4's `yaw` (the direction of travel is `(cos yaw, sin yaw)`, the model's long axis), which is the modern yaw plus 90 degrees;
//! the formulas below are modern's with that shift.

use mc_backports::{Backports, Feature};

/// The rule in force: false is 1.6.4's.
pub fn on(b: Backports) -> bool {
    b.is(Feature::Boats)
}

/// Gravity of a boat out of the water (`Gravity` 0.04).
pub const GRAVITY: f64 = 0.04;
/// `W`: the push along the heading each tick.
pub const FORWARD_PUSH: f32 = 0.04;
/// `A` or `D` alone: a small push, so a boat can turn in place and creep.
pub const TURN_PUSH: f32 = 0.005;
/// `S`: the push backwards.
pub const BACK_PUSH: f32 = 0.005;
/// The friction on the water's surface, per tick (both horizontal axes and the turning rate).
pub const WATER_FRICTION: f32 = 0.9;
/// The friction of a boat pushed under the surface.
pub const UNDER_WATER_FRICTION: f32 = 0.45;
/// The friction on land, for every block (modern: the block's slipperiness, 0.98 on ice; here always this).
pub const LAND_FRICTION: f32 = 0.6;
/// What the buoyancy adds to the vertical velocity per unit of the submerged part (`0.04 / 0.65`).
pub const BUOYANCY: f64 = 0.04 / 0.65;
/// The buoyancy factor of a boat under the surface (in the units of the surface's `f`): the vertical speed settles at
/// `(1.3 * BUOYANCY - 0.04) * 0.75 / 0.25`, about 0.12 blocks a tick up, so a boat 3 blocks under is at the surface in about 30 ticks.
pub const RISE: f64 = 1.3;
/// A boat coming down onto the water at less than this speed (blocks a tick, about a 3 block fall) is set on the surface; a harder fall plunges and splashes.
pub const SNAP_MAX_FALL: f64 = 0.5;
/// How deep the bottom of the hull rests under the surface: 1.6.4's boat (five buoyancy slices) floats with the bottom of its box at the surface
/// (measured over 100 ticks in still water: 0.003 under it), so the hull stands out of the water; a little under it keeps the balance off the
/// edge of "in water". Modern's own balance is 0.65 of the height under (0.39 for this 0.6 hull), which sat the hull 0.36 lower than the 1.6.4
/// boat the player knows (play-test 2026-10-31: "the boat is in the water").
pub const REST_DEPTH: f64 = 0.03;
/// The equilibrium share of the height under the surface in modern's formula (`BUOYANCY` against gravity).
const BALANCE: f64 = 0.04 / BUOYANCY;
/// The top horizontal speed on the water with `W` held: the push over `1 - friction`.
pub const TOP_SPEED: f64 = FORWARD_PUSH as f64 / (1.0 - WATER_FRICTION as f64);
/// The most a rider's view may turn away from the boat's heading (`clampRotation`).
pub const VIEW_LIMIT: f32 = 105.0;
/// A mob boards a boat only if it is narrower than this (modern boat width).
pub const MAX_PASSENGER_WIDTH: f32 = 1.375;

/// The server accepts `MCRS|Vehicle` moves from a token bucket: this many more every tick ...
pub const MOVE_REFILL: u8 = 3;
/// ... up to this many in store (a client that hitches runs its ticks in one burst, and so does a server that stalls: the moves of the stall reach it in one
/// tick, none may be lost or the driver's boat and the server's part for good; 60 is the backlog of three seconds, DS1) ...
pub const MOVE_CREDIT_CAP: u8 = 60;
/// ... each move taking the boat at most this far sideways (top speed 0.4, with room for a lag burst) ...
pub const MAX_STEP_H: f64 = 1.0;
/// ... and this far up or down (a boat falls at 3.92 a tick at most).
pub const MAX_STEP_V: f64 = 4.0;
/// A driver's velocity component larger than this is refused (a boat falls at 3.92 a tick at most; the physics later sweeps a box of its size, so a
/// velocity of 1e9 hung the tick).
pub const MAX_VELOCITY: f64 = 4.0;
/// Ticks the server leaves a boat to its driver's packets after the last one before it simulates the boat itself again.
pub const DRIVE_GRACE: i32 = 3;
/// A server position further than this from the driving client's own is a teleport (the client takes it); closer, the client's own wins.
pub const CLIENT_KEEPS: f64 = 6.0;

/// Where a boat floats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    /// The bottom of the box is in the water, the top out of it.
    InWater,
    /// The whole box is under still water.
    UnderWater,
    /// The whole box is under flowing water.
    UnderFlowingWater,
    /// Resting on something.
    OnLand,
    /// Nothing under it.
    #[default]
    InAir,
}

/// The keys of a rider: `A` / `D` turn, `W` / `S` push.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Input {
    pub left: bool,
    pub right: bool,
    pub forward: bool,
    pub back: bool,
}

impl Input {
    /// The input fields a player rides with (`PlayerInputPacket`: sideways > 0 is the left key, forward > 0 the forward key).
    pub fn from_ride(sideways: f32, forward: f32) -> Self {
        Input { left: sideways > 0.0, right: sideways < 0.0, forward: forward > 0.0, back: forward < 0.0 }
    }
}

/// `controlBoat`: the turning rate (`delta_rotation`, degrees a tick, updated in place) and the push of one tick for the keys.
/// Returns `(yaw change, push)`.
pub fn control(delta_rotation: &mut f32, i: Input) -> (f32, f32) {
    if i.left {
        *delta_rotation -= 1.0;
    }
    if i.right {
        *delta_rotation += 1.0;
    }
    let mut push = 0.0f32;
    if i.right != i.left && !i.forward && !i.back {
        push += TURN_PUSH;
    }
    if i.forward {
        push += FORWARD_PUSH;
    }
    if i.back {
        push -= BACK_PUSH;
    }
    (*delta_rotation, push)
}

/// `floatBoat`: given where the boat floats, returns the horizontal friction to apply and the new vertical velocity.
/// `water_level` is the surface the boat floats on, `bottom` the bottom of its box, `height` its height, `land_friction` what it rests on;
/// `player` is true when a player rides it (the land friction is then halved again, modern's `landFriction /= 2`).
pub fn float(status: Status, water_level: f64, bottom: f64, height: f64, vy: f64, land_friction: f32, player: bool) -> (f32, f64) {
    let e = -GRAVITY;
    let mut f = 0.0;
    let mut inv;
    match status {
        Status::InWater => {
            // (the surface is read `BALANCE * height - REST_DEPTH` higher than it is, so the balance is where the hull is `REST_DEPTH` under it)
            f = (water_level - bottom + BALANCE * height - REST_DEPTH) / height;
            inv = WATER_FRICTION;
        }
        // (a boat under the surface rises to it: modern's 0.01 sank it; the user wants it up: [`RISE`])
        Status::UnderFlowingWater => {
            f = RISE;
            inv = WATER_FRICTION;
        }
        Status::UnderWater => {
            f = RISE;
            inv = UNDER_WATER_FRICTION;
        }
        Status::InAir => inv = WATER_FRICTION,
        Status::OnLand => {
            inv = land_friction;
            if player {
                inv /= 2.0;
            }
        }
    }
    let mut y = vy + e;
    if f > 0.0 {
        y = (y + f * BUOYANCY) * 0.75;
    }
    (inv, y)
}

/// The friction under a boat. Modern reads the block (ice 0.98, slime 0.8); the user does not want ice gliding, so it is the same for all.
pub fn ground_friction(_block_under: i32) -> f32 {
    LAND_FRICTION
}

/// The push along the heading `yaw` (1.6.4's yaw: the heading is `(cos yaw, sin yaw)`) as a horizontal velocity change.
pub fn push_vector(yaw: f32, push: f32) -> (f64, f64) {
    let a = yaw as f64 * std::f64::consts::PI / 180.0;
    (mc_jvm::java_math::cos(a) * push as f64, mc_jvm::java_math::sin(a) * push as f64)
}

/// The heading a boat placed by a player looking along `player_yaw` (a player looks along `(-sin, cos)`) gets: the look direction itself, not snapped
/// (modern: `boat.setYRot(player.getYRot())`; 1.6.4 snapped to 90 degrees and put the bow towards the player).
pub fn placement_heading(player_yaw: f32) -> f32 {
    wrap(player_yaw + 90.0)
}

/// The heading of a boat a dispenser facing the horizontal direction `(dx, dz)` puts out (modern: along the dispenser's facing).
pub fn dispense_heading(dx: i32, dz: i32) -> f32 {
    (dz as f32).atan2(dx as f32).to_degrees()
}

/// Where the rider sits relative to the boat's centre: 1.6.4's `BoatEntity.updateRiderPosition` (0.4 along the heading), kept as it was.
pub fn seat_offset(yaw: f32) -> (f64, f64) {
    let a = yaw as f64 * std::f64::consts::PI / 180.0;
    (mc_jvm::java_math::cos(a) * 0.4, mc_jvm::java_math::sin(a) * 0.4)
}

/// A driver's view after the boat turned by `turn` degrees: it turns with the boat and stays within [`VIEW_LIMIT`] of the heading. Both yaws are in
/// their own frames (a player's yaw looks along `(-sin, cos)`, the boat's along `(cos, sin)`: 90 degrees apart).
pub fn camera_after_turn(view_yaw: f32, turn: f32, boat_yaw: f32) -> f32 {
    let v = view_yaw + turn;
    let rel = wrap(v - (boat_yaw - 90.0));
    let clamped = rel.clamp(-VIEW_LIMIT, VIEW_LIMIT);
    v + (clamped - rel)
}

fn wrap(mut d: f32) -> f32 {
    d %= 360.0;
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

/// The server's check of a driver's move from `from` to `to` (boat centre): near enough to what a boat can do in a tick.
pub fn move_is_sane(from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
    if !(to.0.is_finite() && to.1.is_finite() && to.2.is_finite()) {
        return false;
    }
    let (dx, dy, dz) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    dx * dx + dz * dz <= MAX_STEP_H * MAX_STEP_H && dy.abs() <= MAX_STEP_V
}

/// Which mobs climb into a boat they are pushed into (modern: any living land mob narrower than the boat; here the animals and the villager).
pub fn mob_can_board(kind: crate::entity::MobKind) -> bool {
    use crate::entity::MobKind::*;
    matches!(kind, Chicken | Pig | Cow | Sheep | MushroomCow | Wolf | Ocelot | Villager)
}

/// The surface height a water block of metadata `meta` gives (`FluidState.getHeight`): a source 8/9, flowing (8 - level)/9, falling water a full block.
pub fn water_height(meta: i32) -> f64 {
    if meta >= 8 {
        1.0
    } else {
        (8 - meta) as f64 / 9.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: Input = Input { left: false, right: false, forward: true, back: false };

    /// The speed after `n` ticks of holding W on the water (friction first, then the push, as `tick` orders them).
    fn speed_after(n: usize) -> f64 {
        let mut v = 0.0f64;
        let mut d = 0.0f32;
        for _ in 0..n {
            let (inv, _) = float(Status::InWater, 1.0, 0.0, 0.6, 0.0, LAND_FRICTION, true);
            v *= inv as f64;
            let (_, push) = control(&mut d, W);
            v += push as f64;
        }
        v
    }

    #[test]
    fn top_speed_and_acceleration_follow_the_constants() {
        assert!((TOP_SPEED - 0.4).abs() < 1e-6, "{TOP_SPEED}");
        assert!((speed_after(1) - 0.04).abs() < 1e-6, "first tick: the push");
        assert!((speed_after(2) - (0.04 * 0.9 + 0.04)).abs() < 1e-6);
        let s = speed_after(200);
        assert!((s - TOP_SPEED).abs() < 1e-3 && s <= TOP_SPEED + 1e-9, "settles at the top speed: {s}");
        // faster than 1.6.4's cap (0.35)
        assert!(s > 0.35);
        // it takes a couple of seconds, not instant
        assert!(speed_after(5) < 0.8 * TOP_SPEED);
    }

    #[test]
    fn turning_builds_up_to_ten_degrees_a_tick() {
        let mut d = 0.0f32;
        let right = Input { right: true, ..Input::default() };
        let mut yaw = 0.0;
        for _ in 0..100 {
            d *= WATER_FRICTION;
            let (turn, _) = control(&mut d, right);
            yaw += turn;
        }
        assert!((d - 10.0).abs() < 0.01, "{d}");
        assert!(yaw > 900.0);
        // left is the other way, and a turn alone creeps forward
        let mut d = 0.0f32;
        let (turn, push) = control(&mut d, Input { left: true, ..Input::default() });
        assert_eq!((turn, push), (-1.0, TURN_PUSH));
        // both keys cancel, no creep; reverse pushes back
        let mut d = 0.0f32;
        assert_eq!(control(&mut d, Input { left: true, right: true, ..Input::default() }), (0.0, 0.0));
        assert_eq!(control(&mut d, Input { back: true, ..Input::default() }).1, -BACK_PUSH);
    }

    #[test]
    fn the_input_fields_map_to_keys() {
        assert_eq!(Input::from_ride(0.98, 0.0), Input { left: true, ..Input::default() });
        assert_eq!(Input::from_ride(-0.98, 0.98), Input { right: true, forward: true, ..Input::default() });
        assert_eq!(Input::from_ride(0.0, -0.98), Input { back: true, ..Input::default() });
        assert_eq!(Input::from_ride(0.0, 0.0), Input::default());
    }

    #[test]
    fn ice_gives_no_extra_speed() {
        for ice in [79, 174, 0, 1, 88] {
            assert_eq!(ground_friction(ice), LAND_FRICTION);
        }
        // on land a player-driven boat is slowed to 0.3 a tick, ice or not
        let (inv, _) = float(Status::OnLand, 0.0, 0.0, 0.6, 0.0, ground_friction(79), true);
        assert!((inv - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_floating_boat_rests_at_1_6_4s_depth() {
        // the vertical velocity is zero where the hull's bottom is REST_DEPTH under the surface (1.6.4's float height, not modern's 0.39)
        let (_, vy) = float(Status::InWater, REST_DEPTH, 0.0, 0.6, 0.0, LAND_FRICTION, false);
        assert!(vy.abs() < 1e-9, "{vy}");
        const { assert!(REST_DEPTH < 0.65 * 0.6 - 0.3) }; // well above modern's resting depth
        // lower it and it rises, raise it and it sinks
        assert!(float(Status::InWater, 0.6, 0.0, 0.6, 0.0, LAND_FRICTION, false).1 > 0.0);
        assert!(float(Status::InWater, 0.01, 0.0, 0.6, 0.0, LAND_FRICTION, false).1 < 0.0);
        // in the air it falls
        assert!(float(Status::InAir, 0.0, 0.0, 0.6, 0.0, LAND_FRICTION, false).1 < 0.0);
    }

    #[test]
    fn the_seat_is_1_6_4s() {
        // BoatEntity.updateRiderPosition: cos(yaw) * 0.4, sin(yaw) * 0.4 (the heading is (cos yaw, sin yaw))
        let (dx, dz) = seat_offset(0.0);
        assert!((dx - 0.4).abs() < 1e-12 && dz.abs() < 1e-12);
        let (dx, dz) = seat_offset(90.0);
        assert!(dx.abs() < 1e-12 && (dz - 0.4).abs() < 1e-12);
        // and the push goes the same way the seat leans: the heading
        let (px, pz) = push_vector(90.0, 0.04);
        assert!(px.abs() < 1e-6 && (pz - 0.04).abs() < 1e-6, "{px} {pz}");
    }

    #[test]
    fn the_view_follows_the_boat_within_limits() {
        // looking along the heading (view yaw = boat yaw - 90) stays so while the boat turns 10 degrees
        let v = camera_after_turn(0.0, 10.0, 90.0 + 10.0);
        assert!((v - 10.0).abs() < 1e-4);
        // a view already 100 degrees off cannot be dragged further off by the turn
        let v = camera_after_turn(100.0, 10.0, 90.0);
        assert!((wrap(v) - 105.0).abs() < 1e-3, "{v}");
    }

    #[test]
    fn moves_are_checked() {
        assert!(move_is_sane((0.0, 64.0, 0.0), (0.4, 64.0, 0.3)));
        assert!(!move_is_sane((0.0, 64.0, 0.0), (5.0, 64.0, 0.0)));
        assert!(!move_is_sane((0.0, 64.0, 0.0), (0.0, 80.0, 0.0)));
        assert!(!move_is_sane((0.0, 64.0, 0.0), (f64::NAN, 64.0, 0.0)));
    }

    #[test]
    fn water_heights() {
        assert!((water_height(0) - 8.0 / 9.0).abs() < 1e-12);
        assert!((water_height(7) - 1.0 / 9.0).abs() < 1e-12);
        assert_eq!(water_height(8), 1.0);
    }
}
