//! A walking player body (D127): `PlayerEntity`'s movement as the client runs it - `InputClientPlayerEntity.mobTick`
//! (sprint by double tap, the double-tap jump that toggles flying, the flying climb, the sneaking eye offset),
//! `LivingEntity.mobTick` (jump) and `PlayerEntity.moveRelative` (flying, the speed attribute) - on top of the
//! shared physics (`Entity.move`, `LivingEntity.moveRelative`). The oracle (`worldwalk`) checks the part both sides run:
//! the player body ticked with a given input; `WalkClient` is the client's key handling that produces the input.

use super::World;
use crate::entity::PlayerEntity;

/// What the client's input leaves in the player before `mobTick` reads it (`Input.tick`: `movementForward` and
/// `movementSideways` already scaled by 0.3 while sneaking).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkInput {
    pub forward: f32,
    pub strafe: f32,
    pub jumping: bool,
    pub sneaking: bool,
    /// The input is the client's own (`InputClientPlayerEntity.onLivingUpdate`): the four `pushAwayFrom` calls run after the base tick.
    pub push: bool,
}

/// What `PlayerEntity` changes in `LivingEntity.moveRelative`.
#[derive(Clone, Copy, Debug)]
pub struct PlayerTravel {
    /// `abilities.flying` (and no vehicle).
    pub flying: bool,
    pub fly_speed: f32,
    /// `getSpeed()`: the movement speed attribute.
    pub speed: f32,
}

impl World {
    /// One tick of a player body driven by input, as `InputClientPlayerEntity` drives it: sets the sprinting and
    /// sneaking flags (`setSprinting` also adds or removes the speed modifier), then the whole of `PlayerEntity.tick`
    /// (base tick, `mobTick` with the jump and `moveRelative`, collisions, statistics, hunger).
    pub fn player_travel_input(&mut self, p: &mut PlayerEntity, forward: f32, strafe: f32, jumping: bool, sneaking: bool, sprinting: bool) {
        self.player_travel_input_as(p, forward, strafe, jumping, sneaking, sprinting, false);
    }

    /// [`World::player_travel_input`] for the client's own player: `push` makes it push itself out of solid blocks
    /// (`InputClientPlayerEntity.onLivingUpdate`'s four `pushAwayFrom` calls, right after the base tick as in the original).
    #[allow(clippy::too_many_arguments)]
    pub fn player_travel_input_as(&mut self, p: &mut PlayerEntity, forward: f32, strafe: f32, jumping: bool, sneaking: bool, sprinting: bool, push: bool) {
        if p.base.sprinting != sprinting {
            Self::player_set_sprinting(p, sprinting);
        }
        Self::player_set_sneaking(p, sneaking);
        self.player_tick_with(p, Some(WalkInput { forward, strafe, jumping, sneaking, push }));
    }

    /// The `MOVEMENT_SPEED` attribute's value: the base (the walk speed), plus the modifiers of operation 0, then
    /// operation 1 (times the base) and operation 2 (multiplying the total).
    pub fn walk_attribute(p: &PlayerEntity) -> f64 {
        crate::entity::compute_value(p.abilities.walk_speed as f64, &p.living.speed_mods)
    }

    /// `getSpeed()` / `setSpeed((float) attribute.get())`.
    pub(super) fn walk_speed(p: &PlayerEntity) -> f32 {
        Self::walk_attribute(p) as f32
    }

    pub(super) fn walk_travel(p: &PlayerEntity) -> PlayerTravel {
        PlayerTravel { flying: p.abilities.flying && p.base.vehicle.is_none(), fly_speed: p.abilities.fly_speed, speed: Self::walk_speed(p) }
    }

    /// The part of `InputClientPlayerEntity.mobTick` that touches the body before `super.mobTick`: the eye lowered while
    /// sneaking, and the climb / descent while flying.
    pub(super) fn walk_prelude(&mut self, p: &mut PlayerEntity, i: &WalkInput) {
        if i.sneaking && p.base.eye_height_sneak_offset < 0.2f32 {
            p.base.eye_height_sneak_offset = 0.2f32;
        }
        if i.push && !p.base.no_clip {
            // InputClientPlayerEntity.onLivingUpdate: the four corners at the height of the feet plus a half, in this order
            let w = p.base.width as f64 * 0.35;
            let (x, z, y) = (p.base.x, p.base.z, p.base.shape.min_y + 0.5);
            self.walk_push_away_from(p, x - w, y, z + w);
            self.walk_push_away_from(p, x - w, y, z - w);
            self.walk_push_away_from(p, x + w, y, z - w);
            self.walk_push_away_from(p, x + w, y, z + w);
        }
        if p.abilities.flying {
            // SPECTATOR (extension): the fly speed scales the vertical step too (0.15 at the default 0.05, as the
            // horizontal flight scales with it; modern's flySpeed * 3). Creative keeps the vanilla 0.15.
            let step = if p.is_spectator() { 0.15 * (p.abilities.fly_speed as f64 / 0.05f32 as f64) } else { 0.15 };
            if i.sneaking {
                p.base.velocity_y -= step;
            }
            if i.jumping {
                p.base.velocity_y += step;
            }
        }
    }

    /// `InputClientPlayerEntity.pushAwayFrom(x, y, z)`: a player partly inside a solid block is pushed out sideways.
    pub(super) fn walk_push_away_from(&mut self, p: &mut PlayerEntity, x: f64, y: f64, z: f64) {
        let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let dx = x - bx as f64;
        let dz = z - bz as f64;
        if self.is_solid_block(bx, by, bz) || self.is_solid_block(bx, by + 1, bz) {
            let west = !self.is_solid_block(bx - 1, by, bz) && !self.is_solid_block(bx - 1, by + 1, bz);
            let east = !self.is_solid_block(bx + 1, by, bz) && !self.is_solid_block(bx + 1, by + 1, bz);
            let north = !self.is_solid_block(bx, by, bz - 1) && !self.is_solid_block(bx, by + 1, bz - 1);
            let south = !self.is_solid_block(bx, by, bz + 1) && !self.is_solid_block(bx, by + 1, bz + 1);
            let mut dir = -1;
            let mut best = 9999.0;
            if west && dx < best {
                best = dx;
                dir = 0;
            }
            if east && 1.0 - dx < best {
                best = 1.0 - dx;
                dir = 1;
            }
            if north && dz < best {
                best = dz;
                dir = 4;
            }
            if south && 1.0 - dz < best {
                dir = 5;
            }
            let s = 0.1f32 as f64;
            match dir {
                0 => p.base.velocity_x = -s,
                1 => p.base.velocity_x = s,
                4 => p.base.velocity_z = -s,
                5 => p.base.velocity_z = s,
                _ => {}
            }
        }
    }
}

/// The keys the walking body reads (`GameOptions`: forward, back, left, right, jump, sneak; the sprint key is an
/// addition of the Rust client: 1.6.4 sprints by double-tapping forward only).
#[derive(Clone, Copy, Debug, Default)]
pub struct WalkKeys {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sneak: bool,
    pub sprint: bool,
}

/// The client's per-player state around the body: `InputClientPlayerEntity`'s sprint timers, and the previous tick's
/// input (the double-tap rules compare with it).
#[derive(Clone, Debug, Default)]
pub struct WalkClient {
    pub sprint_timer: i32,
    pub double_tap_sprint_time: i32,
    jumping: bool,
    forward: f32,
    /// `LocalClientPlayerEntity.syncAbilities` calls made by the last ticks (the flying flag toggled by a double jump, or dropped on
    /// landing), each as the flag it sent; a multiplayer client drains them into `PlayerAbilitiesPacket`s.
    pub ability_syncs: Vec<bool>,
    /// `InputClientPlayerEntity.portalTime` / `lastPortalTime`: the purple overlay and the wobble of the camera (0 to 1).
    pub portal_time: f32,
    pub last_portal_time: f32,
    /// `soundEngine.play("portal.trigger", 1.0F, pitch)` made by the last tick (the pitch drawn from the player's Random): the game
    /// plays it (a GUI sound, audible to the player).
    pub portal_trigger: Option<f32>,
    /// `minecraft.openScreen(null)` asked by the last tick (the player stands in a portal while a screen is open).
    pub portal_close_screen: bool,
}

impl WalkClient {
    fn set_sprinting(&mut self, p: &mut PlayerEntity, sprinting: bool) {
        World::player_set_sprinting(p, sprinting);
        // InputClientPlayerEntity.setSprinting
        self.sprint_timer = if sprinting { 600 } else { 0 };
    }

    /// One client tick of the body: `Input.tick` from the keys, the sprint / fly-toggle rules of `mobTick`, then the body's
    /// tick (`World::player_travel_input`), then the flying flag dropped on landing.
    pub fn tick(&mut self, world: &mut World, p: &mut PlayerEntity, keys: &WalkKeys) {
        if self.sprint_timer > 0 {
            self.sprint_timer -= 1;
            if self.sprint_timer == 0 {
                self.set_sprinting(p, false);
            }
        }
        if self.double_tap_sprint_time > 0 {
            self.double_tap_sprint_time -= 1;
        }
        self.portal_tick(p);
        let was_jumping = self.jumping;
        let was_forward = self.forward >= 0.8f32;
        // KeyboardInput.tick
        let mut forward = 0.0f32;
        let mut strafe = 0.0f32;
        if keys.forward {
            forward += 1.0;
        }
        if keys.back {
            forward -= 1.0;
        }
        if keys.left {
            strafe += 1.0;
        }
        if keys.right {
            strafe -= 1.0;
        }
        let jumping = keys.jump;
        let sneaking = keys.sneak;
        if sneaking {
            strafe = (strafe as f64 * 0.3) as f32;
            forward = (forward as f64 * 0.3) as f32;
        }
        if p.item_in_use.is_some() {
            strafe *= 0.2f32;
            forward *= 0.2f32;
            self.double_tap_sprint_time = 0;
        }
        // (the four `pushAwayFrom` calls come right after the base tick, inside the body's tick: `World::walk_prelude`)
        let can_sprint = p.food_level as f32 > 6.0 || p.abilities.allow_flying;
        if p.base.on_ground && !was_forward && forward >= 0.8f32 && !p.base.sprinting && can_sprint && p.item_in_use.is_none() && !p.living.has_effect(super::effects::BLINDNESS) {
            if self.double_tap_sprint_time == 0 {
                self.double_tap_sprint_time = 7;
            } else {
                self.set_sprinting(p, true);
                self.double_tap_sprint_time = 0;
            }
        }
        // (the Rust client's Ctrl sprint, not vanilla: the same `setSprinting(true)` as the double tap, under the same conditions - on the
        // ground, moving forward, not sneaking, not pushed into a wall, food or creative, no item in use, not blind - except that it also
        // works while flying: the original's double tap needs `onGround`, so it cannot start a sprint in the air, but a flier is never on
        // the ground and Ctrl is the way to sprint-fly)
        if keys.sprint
            && (p.base.on_ground || p.abilities.flying)
            && forward >= 0.8f32
            && !sneaking
            && !p.base.colliding_horizontally
            && !p.base.sprinting
            && can_sprint
            && p.item_in_use.is_none()
            && !p.living.has_effect(super::effects::BLINDNESS)
        {
            self.set_sprinting(p, true);
        }
        if sneaking {
            self.double_tap_sprint_time = 0;
        }
        if p.base.sprinting && (forward < 0.8f32 || p.base.colliding_horizontally || !can_sprint) {
            self.set_sprinting(p, false);
        }
        // (SPECTATOR, extension: always flying, the double jump does not toggle it and the ground does not end it)
        let spectator = p.is_spectator();
        if p.abilities.allow_flying && !was_jumping && jumping && !spectator {
            if p.pressed_jump_twice_timer == 0 {
                p.pressed_jump_twice_timer = 7;
            } else {
                p.abilities.flying = !p.abilities.flying;
                self.sync_abilities(p);
                p.pressed_jump_twice_timer = 0;
            }
        }
        self.jumping = jumping;
        self.forward = forward;
        let sprinting = p.base.sprinting;
        world.player_travel_input_as(p, forward, strafe, jumping, sneaking, sprinting, true);
        if p.base.on_ground && p.abilities.flying && !spectator {
            p.abilities.flying = false;
            self.sync_abilities(p);
        }
    }

    /// The tick of a player that rides (the movement is the vehicle's): the timers `PlayerEntity.tick` / `InputClientPlayerEntity.mobTick` still
    /// count (the sprint and double-tap timers, the portal / nausea overlay, the item in use) without the body's own travel.
    pub fn rider_tick(&mut self, world: &mut World, p: &mut PlayerEntity) {
        world.player_tick_item_use(p);
        if self.sprint_timer > 0 {
            self.sprint_timer -= 1;
            if self.sprint_timer == 0 {
                self.set_sprinting(p, false);
            }
        }
        if self.double_tap_sprint_time > 0 {
            self.double_tap_sprint_time -= 1;
        }
        self.portal_tick(p);
    }

    /// The portal part of `InputClientPlayerEntity.mobTick`: `inPortal` (set by `PortalBlock.onEntityCollision` in the last tick's move)
    /// counts `portalTime` up by 0.0125 (the trigger sound and the screen closed at 0), nausea of more than 60 ticks by 0.006666667,
    /// else it falls by 0.05; the portal cooldown counts down.
    fn portal_tick(&mut self, p: &mut PlayerEntity) {
        self.last_portal_time = self.portal_time;
        if p.base.in_portal {
            self.portal_close_screen = true;
            if self.portal_time == 0.0f32 {
                self.portal_trigger = Some(p.living.random.next_float() * 0.4f32 + 0.8f32);
            }
            self.portal_time += 0.0125f32;
            if self.portal_time >= 1.0f32 {
                self.portal_time = 1.0f32;
            }
            p.base.in_portal = false;
        } else if p.living.effects.get(&super::effects::NAUSEA).is_some_and(|e| e.duration > 60) {
            self.portal_time += 0.006666667f32;
            if self.portal_time > 1.0f32 {
                self.portal_time = 1.0f32;
            }
        } else {
            if self.portal_time > 0.0f32 {
                self.portal_time -= 0.05f32;
            }
            if self.portal_time < 0.0f32 {
                self.portal_time = 0.0f32;
            }
        }
        if p.base.portal_cooldown > 0 {
            p.base.portal_cooldown -= 1;
        }
    }

    /// `syncAbilities()`: remembered for the connection (capped: a sandbox never drains it).
    fn sync_abilities(&mut self, p: &PlayerEntity) {
        if self.ability_syncs.len() < 64 {
            self.ability_syncs.push(p.abilities.flying);
        }
    }
}
