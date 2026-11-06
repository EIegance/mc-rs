//! The client's body (D131): its construction (`make_body`, `set_mode`, `place`) and the numbers `GameGui.renderStatusBars` shows
//! (`Bars`). The rules that act on the body are `mc_core` code that `oracle_walk`, `oracle_survival` and the hunger / eating oracles
//! check.

use mc_core::entity::PlayerEntity;
use mc_core::world::World;

/// `GameMode.setAbilities`.
pub fn set_mode(b: &mut PlayerEntity, creative: bool) {
    b.abilities.invulnerable = creative;
    b.abilities.allow_flying = creative;
    b.abilities.creative_mode = creative;
    if !creative {
        b.abilities.flying = false;
    }
    b.game_mode = if creative { 1 } else { 0 };
}

/// A body the client drives: `new ServerPlayerEntity` (its spawn search around `spawn`), then the client's view of it: the
/// eye height 1.62 (`y` is the eye), step height 0.5, nothing it hears or sends. Placed at the feet position the
/// constructor found; [`place`] moves it.
pub fn make_body(w: &mut World, name: &str, spawn: (i32, i32, i32), creative: bool) -> Box<PlayerEntity> {
    let mut b = Box::new(w.new_server_player(name, spawn, 10, 0));
    let (x, feet, z) = (b.base.x, b.base.shape.min_y, b.base.z);
    b.base.eye_height = 1.62;
    b.base.step_height = 0.5;
    b.living.sends_sounds = false;
    set_mode(&mut b, creative);
    place(&mut b, x, feet, z, 0.0, 0.0);
    b
}

/// The body at rest with its feet at `feet`.
pub fn place(b: &mut PlayerEntity, x: f64, feet: f64, z: f64, yaw: f32, pitch: f32) {
    World::set_position_and_angles(&mut b.base, &mut b.living, x, feet, z, yaw, pitch);
    b.base.velocity_x = 0.0;
    b.base.velocity_y = 0.0;
    b.base.velocity_z = 0.0;
    b.base.fall_distance = 0.0;
}

/// What `GameGui.renderStatusBars` reads from the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bars {
    /// `MathHelper.ceil(getHealth())`, and the same of `prevHealth` (the blink shows what was lost).
    pub health: i32,
    pub prev_health: i32,
    /// `invulnerableTimer / 3 % 2 == 1` while the timer is 10 or more.
    pub blink: bool,
    pub max_health: f32,
    pub absorption: f32,
    /// `HungerManager.getFoodLevel()` and `getSaturationLevel()`.
    pub food: i32,
    pub saturation: f32,
    /// `getBreath()`.
    pub breath: i32,
    pub xp_progress: f32,
    pub xp_level: i32,
    /// The effects the status bars show: regeneration (a heart jumps), poison and wither (the hearts' colour), hunger (the food's).
    pub regeneration: bool,
    pub poison: bool,
    pub wither: bool,
    pub hunger: bool,
}

impl Bars {
    /// A fresh player's.
    pub const FULL: Bars =
        Bars { health: 20, prev_health: 20, blink: false, max_health: 20.0, absorption: 0.0, food: 20, saturation: 5.0, breath: 300, xp_progress: 0.0, xp_level: 0, regeneration: false, poison: false, wither: false, hunger: false };

    /// The numbers of a body.
    pub fn of(b: &PlayerEntity) -> Bars {
        let t = b.living.invulnerable_timer;
        Bars {
            health: mc_core::math_helper::ceil_f(b.living.health),
            prev_health: mc_core::math_helper::ceil_f(b.living.prev_health),
            blink: blinks(t),
            max_health: b.living.max_health,
            absorption: b.living.absorption,
            food: b.food_level,
            saturation: b.saturation,
            breath: b.living.breath,
            xp_progress: b.xp_progress,
            xp_level: b.xp_level,
            regeneration: b.living.has_effect(10),
            poison: b.living.has_effect(19),
            wither: b.living.has_effect(20),
            hunger: b.living.has_effect(17),
        }
    }
}

/// `invulnerableTimer / 3 % 2 == 1 && invulnerableTimer >= 10`.
pub fn blinks(invulnerable_timer: i32) -> bool {
    invulnerable_timer >= 10 && invulnerable_timer / 3 % 2 == 1
}

/// Whether the status row draws the air bubbles (`GameGui.renderStatusBars`' air): under the water, as in 1.6.4; and with `bp_air_refill` also
/// out of it while the air is refilling (below a full breath), so the bubbles stay until they are full, as in modern Minecraft. With the row off,
/// out of the water they are not drawn (vanilla).
pub fn air_bubbles_shown(submerged: bool, air_refill: bool, breath: i32) -> bool {
    submerged || (air_refill && breath < mc_core::bp_ext::air::MAX_AIR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::world::{WalkClient, WalkKeys};
    use mc_core::chunk::Chunk;
    use mc_core::item::ItemStack;

    #[test]
    fn the_air_bubbles_show_under_the_water_and_stay_out_of_it_until_full_with_the_refill() {
        // in the water: always, the row on or off
        for refill in [false, true] {
            assert!(air_bubbles_shown(true, refill, 300), "in the water, full");
            assert!(air_bubbles_shown(true, refill, 0), "in the water, empty");
        }
        // out of the water, the row on: refilling shows, full hides
        assert!(air_bubbles_shown(false, true, 0));
        assert!(air_bubbles_shown(false, true, 120));
        assert!(air_bubbles_shown(false, true, 296));
        assert!(!air_bubbles_shown(false, true, 300), "full: no bubbles out of the water");
        // the row off: out of the water the bubbles are hidden at any air (vanilla)
        assert!(!air_bubbles_shown(false, false, 0));
        assert!(!air_bubbles_shown(false, false, 120));
        assert!(!air_bubbles_shown(false, false, 300));
    }

    #[test]
    fn a_refill_from_nothing_out_of_the_water_shows_74_ticks_then_hides_at_full() {
        use mc_core::bp_ext::air::out_of_water;
        let (mut air, mut shown) = (0, 0);
        loop {
            air = out_of_water(true, air);
            if !air_bubbles_shown(false, true, air) {
                break;
            }
            shown += 1;
        }
        assert_eq!((air, shown), (300, 74), "the 75th tick is the full breath and the bubbles go");
    }

    /// A stone plateau (y 0..=63) over 3x3 chunks around the origin.
    fn plateau() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.spawn_point = (8, 63, 8);
        w
    }

    /// A survival body standing at (8.5, feet, 8.5), out of its spawn protection.
    fn body(w: &mut World, feet: f64) -> Box<PlayerEntity> {
        let mut b = make_body(w, "Player", (8, 63, 8), false);
        place(&mut b, 8.5, feet, 8.5, 0.0, 0.0);
        b.spawn_protection_ticks = 0;
        b
    }

    /// One tick of the body: the client's input and `PlayerEntity.tick` (what a server game's `tick_remote_body` runs in the middle).
    fn tick_body(w: &mut World, b: &mut PlayerEntity, walk: &mut WalkClient, keys: &WalkKeys) {
        walk.tick(w, b, keys);
    }

    fn settle(w: &mut World, b: &mut PlayerEntity, walk: &mut WalkClient, n: usize) {
        for _ in 0..n {
            tick_body(w, b, walk, &WalkKeys::default());
        }
    }

    /// `portal_death_screen`: the dead player's portal step is skipped (`portal_step_applies`), so the portal time falls by 0.05 a tick
    /// to 0 (the overlay fades) and no screen is closed (the death screen stays and its buttons come on); alive, nothing changes.
    #[test]
    fn a_dead_player_in_a_portal_fades_the_overlay_and_closes_no_screen() {
        use crate::portal_death::portal_step_applies;
        let mut w = plateau();
        w.is_multiplayer = true;
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 3);
        // alive: the portal time climbs
        for _ in 0..40 {
            b.base.in_portal = true;
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
            walk.portal_close_screen = false;
        }
        assert!(walk.portal_time > 0.4);
        // dead, still touching the portal block each tick
        for _ in 0..40 {
            b.base.in_portal = true;
            if !portal_step_applies(true, true) {
                b.base.in_portal = false;
            }
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
            assert!(!walk.portal_close_screen, "the death screen is not closed");
        }
        assert_eq!(walk.portal_time, 0.0, "the overlay has faded");
        // the switch off (vanilla): the step runs, the screen is closed each tick and the time climbs again
        b.base.in_portal = true;
        assert!(portal_step_applies(true, false));
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert!(walk.portal_close_screen);
        assert!(walk.portal_time > 0.0);
    }

    /// `InputClientPlayerEntity.mobTick`'s portal step: `portalTime` rises by 0.0125 a tick inside a portal (the trigger sound once, at 0,
    /// its pitch the player's next float; the open screen closed each tick), is capped at 1, and falls by 0.05 outside; `lastPortalTime` is
    /// the value before the tick; the camera swirl and the overlay's alpha follow from it.
    #[test]
    fn portal_time_rises_in_a_portal_and_falls_out_of_it() {
        use crate::game::{portal_overlay_alpha, portal_overlay_shown, portal_wobble};
        let mut w = plateau();
        // (a client of a server: the base tick has no portal step, the cooldown is the walk tick's)
        w.is_multiplayer = true;
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 3);
        assert_eq!((walk.portal_time, walk.last_portal_time, walk.portal_trigger, walk.portal_close_screen), (0.0, 0.0, None, false));
        // the draw of the trigger sound's pitch comes from the player's own Random
        let probe = b.living.random.clone();
        let expected_pitch = probe.next_float() * 0.4f32 + 0.8f32;
        let mut expected = 0.0f32;
        for tick in 0..90 {
            b.base.in_portal = true;
            let before = walk.portal_time;
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
            assert_eq!(walk.last_portal_time, before, "tick {tick}");
            expected += 0.0125f32;
            if expected >= 1.0f32 {
                expected = 1.0f32;
            }
            assert_eq!(walk.portal_time, expected, "tick {tick}");
            assert!(walk.portal_close_screen, "tick {tick}: the open screen is closed");
            walk.portal_close_screen = false;
            if tick == 0 {
                assert_eq!(walk.portal_trigger.take(), Some(expected_pitch));
            } else {
                assert_eq!(walk.portal_trigger, None, "tick {tick}: the sound is for the first tick only");
            }
            // (the flag is the move's; the step consumed it)
            assert!(!b.base.in_portal, "tick {tick}");
        }
        assert_eq!(walk.portal_time, 1.0);
        // out of the portal: 0.05 a tick, to 0
        let mut f = 1.0f32;
        for tick in 0..30 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
            f = (f - 0.05f32).max(0.0);
            assert_eq!(walk.portal_time, f, "tick {tick}");
            assert_eq!(walk.portal_trigger, None);
            assert!(!walk.portal_close_screen);
        }
        assert_eq!(walk.portal_time, 0.0);
        // the camera and the overlay for a few values
        let (angle, scale) = portal_wobble(0.5, 100.0, 0.25, false);
        assert_eq!(angle, 100.25f32 * 20.0f32);
        let f1 = 5.0f32 / (0.5f32 * 0.5f32 + 5.0f32) - 0.5f32 * 0.04f32;
        assert_eq!(scale, 1.0f32 / (f1 * f1));
        assert_eq!(portal_wobble(0.5, 100.0, 0.25, true).0, 100.25f32 * 7.0f32);
        assert_eq!(portal_overlay_alpha(0.5), 0.5f32 * 0.5f32 * 0.5f32 * 0.5f32 * 0.8f32 + 0.2f32);
        assert_eq!(portal_overlay_alpha(1.0), 1.0);
        assert_eq!(portal_overlay_alpha(0.0), 0.2f32);
        assert!(portal_overlay_shown(0.01, false));
        assert!(!portal_overlay_shown(0.0, false));
        assert!(!portal_overlay_shown(0.5, true), "no purple overlay under nausea");
    }

    /// A nausea of more than 60 ticks lifts `portalTime` by 0.006666667 a tick (to 1), whatever the portal; at 60 it falls again.
    #[test]
    fn nausea_lifts_portal_time_while_it_lasts_more_than_sixty_ticks() {
        let mut w = plateau();
        // (a client of a server: the base tick has no portal step, the cooldown is the walk tick's)
        w.is_multiplayer = true;
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 3);
        b.living.effects.insert(9, mc_core::entity::EffectInstance { id: 9, duration: 62, amplifier: 0, ambient: false, permanent: false });
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert_eq!(walk.portal_time, 0.006666667f32);
        assert_eq!(walk.portal_trigger, None);
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert_eq!(walk.portal_time, 0.006666667f32 + 0.006666667f32);
        // (the body ticks the effect down: 62, 61 counted, 60 does not count)
        // `portalCooldown--` of the same step
        b.base.portal_cooldown = 5;
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert_eq!(walk.portal_time, (0.006666667f32 + 0.006666667f32 - 0.05f32).max(0.0));
        assert_eq!(b.base.portal_cooldown, 4);
    }

    /// The real thing: a body walking into a nether portal block gets `inPortal` from `PortalBlock.onEntityCollision` in its own move.
    #[test]
    fn standing_in_a_portal_block_counts_portal_time_up() {
        let mut w = plateau();
        w.is_multiplayer = true;
        w.set_block_with_metadata(8, 64, 8, 90, 1, 0);
        w.set_block_with_metadata(8, 65, 8, 90, 1, 0);
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        for _ in 0..4 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        }
        assert!(walk.portal_time > 0.0, "{}", walk.portal_time);
        assert!(walk.portal_trigger.is_some(), "the trigger sound at the first tick");
    }

    /// `InputClientPlayerEntity.getAdjustedMovementSpeed` (the FOV multiplier's target): 1 walking, 1.15 sprinting (the 0.3 modifier
    /// of the speed attribute), 1.1 flying and with Speed I (0.2), narrowed by a bow being drawn; `GameRenderer.tickFov` eases to it.
    #[test]
    fn the_fov_follows_sprinting_flying_speed_and_the_bow() {
        use crate::game::Game;
        let mut w = plateau();
        let mut b = body(&mut w, 64.0);
        assert_eq!(Game::adjusted_movement_speed(&b), 1.0);
        World::player_set_sprinting(&mut b, true);
        let sprint = Game::adjusted_movement_speed(&b);
        assert!((sprint - 1.15).abs() < 1e-6, "{sprint}");
        World::player_set_sprinting(&mut b, false);
        b.abilities.flying = true;
        assert_eq!(Game::adjusted_movement_speed(&b), 1.1f32);
        b.abilities.flying = false;
        b.living.speed_mods.push(mc_core::entity::AttrMod { name: mc_jvm::JString::from("potion.moveSpeed 0"), amount: 0.2f32 as f64, operation: 2, id: (1, 2) });
        let speed = Game::adjusted_movement_speed(&b);
        assert!((speed - 1.1).abs() < 1e-6, "{speed}");
        b.living.speed_mods.clear();
        // a bow drawn for 10 ticks: (10 / 20)^2 * 0.15 off; a full draw (20 ticks and more) 15%
        b.inventory.items[0] = Some(ItemStack::new(261, 1, 0));
        b.item_in_use = Some(0);
        b.item_use_timer = 72000 - 10;
        let half = Game::adjusted_movement_speed(&b);
        assert!((half - (1.0 - 0.25 * 0.15)).abs() < 1e-6, "{half}");
        b.item_use_timer = 72000 - 100;
        assert!((Game::adjusted_movement_speed(&b) - 0.85).abs() < 1e-6);
        // food in use is not a bow
        b.inventory.items[0] = Some(ItemStack::new(297, 1, 0));
        assert_eq!(Game::adjusted_movement_speed(&b), 1.0);
    }

    #[test]
    fn the_hearts_blink_for_the_first_ticks_after_a_hit() {
        // invulnerableTimer counts 20 down to 0: odd thirds (15..=17, 9..=11) from 10 up
        let blinking: Vec<i32> = (0..=20).filter(|&t| blinks(t)).collect();
        assert_eq!(blinking, vec![10, 11, 15, 16, 17]);
        let mut w = plateau();
        let mut b = body(&mut w, 64.0);
        assert!(!Bars::of(&b).blink);
        w.player_take_damage(&mut b, mc_core::world::mining::PlayerDamage::Cactus, 6.0);
        assert_eq!((Bars::of(&b).health, Bars::of(&b).prev_health), (14, 20));
        // the timer is 20 at the hit: no blink; it runs down with the ticks
        assert!(!Bars::of(&b).blink);
        for _ in 0..3 {
            tick_body(&mut w, &mut b, &mut WalkClient::default(), &WalkKeys::default());
        }
        assert_eq!(b.living.invulnerable_timer, 17);
        assert!(Bars::of(&b).blink);
    }

    /// `LivingEntity.tickPostDeath` of the client's own body: 20 ticks after the death the 20 `explode` puffs go up, in a world a game shows
    /// (a server's client, or the sandbox's own); a server's world draws them and shows nothing.
    #[test]
    fn a_dead_client_body_goes_in_twenty_puffs() {
        for (multiplayer, shown, want) in [(true, false, 20), (false, true, 20), (false, false, 0)] {
            let mut w = plateau();
            w.is_multiplayer = multiplayer;
            w.log_client_particles = shown;
            let mut b = body(&mut w, 64.0);
            b.living.health = 0.0;
            let mut walk = WalkClient::default();
            for k in 0..25 {
                tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
                let n = w.client_particles.iter().filter(|p| p.name == "explode").count();
                assert_eq!(n, if k >= 19 { want } else { 0 }, "multiplayer {multiplayer}, shown {shown}, tick {k}");
            }
            assert!(b.base.removed);
        }
    }

    /// `Entity.checkWaterCollisions` of the client's own body (particle source audit): falling into water makes `1 + width * 20` = 13 `bubble`s and
    /// 13 `splash`es at the surface over its box's floor, spread by its width around it, the spray with its velocity and the bubbles with the fall
    /// taken off the y velocity (the original asks the entity's Random for each: x, z and the 0.2F of the bubble). A server's world draws and shows nothing.
    #[test]
    fn the_client_body_splashes_and_bubbles_when_it_falls_into_water() {
        for (client, want) in [(true, 13usize), (false, 0)] {
            let mut w = plateau();
            w.is_multiplayer = client;
            for x in 0..16 {
                for z in 0..16 {
                    w.set_block_with_metadata(x, 64, z, 9, 0, 0);
                    w.set_block_with_metadata(x, 65, z, 9, 0, 0);
                }
            }
            let mut b = body(&mut w, 70.0);
            let mut walk = WalkClient::default();
            let mut entry = Vec::new();
            for _ in 0..30 {
                tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
                if b.living.in_water && entry.is_empty() {
                    entry = std::mem::take(&mut w.client_particles);
                }
            }
            assert!(b.living.in_water);
            let splash: Vec<_> = entry.iter().filter(|p| p.name == "splash").collect();
            let bubbles: Vec<_> = entry.iter().filter(|p| p.name == "bubble").collect();
            assert_eq!((splash.len(), bubbles.len()), (want, want), "client {client}: {entry:?}");
            for p in splash.iter().chain(&bubbles) {
                assert!(p.pos.1.fract() == 0.0 && p.pos.1 >= 65.0, "{:?}", p.pos);
                assert!((p.pos.0 - 8.5).abs() <= 0.6 && (p.pos.2 - 8.5).abs() <= 0.6, "{:?}", p.pos);
            }
            assert!(splash.iter().all(|p| p.vel.1 < 0.0 && p.vel.0 == 0.0));
            assert!(bubbles.iter().all(|p| p.vel.1 < splash[0].vel.1 + 1e-12 || want == 0));
        }
    }

    /// `LivingEntity.baseTick` under water: the air runs down by one a tick and at -20 it is 0 again, with 8 `bubble`s within a block of the body
    /// (`x + (r - r)` on each axis, the body's velocity) and the 2 points of drowning.
    #[test]
    fn a_drowning_client_body_blows_eight_bubbles_when_the_air_runs_out() {
        let mut w = plateau();
        w.is_multiplayer = true;
        for x in 0..16 {
            for z in 0..16 {
                for y in 64..80 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut b = body(&mut w, 66.0);
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 4);
        w.client_particles.clear();
        b.living.breath = -18;
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert_eq!(b.living.breath, -19);
        assert!(w.client_particles.is_empty(), "no bubbles before the air is out: {:?}", w.client_particles);
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert_eq!(b.living.breath, 0, "the air is back to 0 after the -20 tick");
        let bubbles: Vec<_> = w.client_particles.iter().filter(|p| p.name == "bubble").collect();
        assert_eq!(bubbles.len(), 8, "{:?}", w.client_particles);
        for p in &bubbles {
            assert!((p.pos.0 - b.base.x).abs() <= 1.0 && (p.pos.1 - b.base.y).abs() <= 1.0 && (p.pos.2 - b.base.z).abs() <= 1.0, "{:?} around {} {} {}", p.pos, b.base.x, b.base.y, b.base.z);
        }
    }

    /// `Entity.baseTick` of the client's own body: a sprinting player out of the water kicks up `tilecrack_<id>_<meta>` of the block under its
    /// feet every tick (x and z within the width, y 0.1 over the box's floor, thrown up at 1.5 and back against its velocity). A server's
    /// world draws the same floats and shows nothing.
    #[test]
    fn a_sprinting_client_body_kicks_up_the_block_under_its_feet() {
        let mut w = plateau();
        w.set_block_with_metadata(8, 63, 12, 5, 2, 0);
        w.is_multiplayer = true;
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 5);
        assert!(w.client_particles.is_empty(), "standing still");
        for _ in 0..40 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys { forward: true, sprint: true, ..Default::default() });
        }
        assert!(b.base.sprinting);
        let chips: Vec<_> = w.client_particles.iter().filter(|p| p.name.starts_with("tilecrack_")).collect();
        assert!(chips.len() >= 20, "{} chips in 40 ticks", chips.len());
        for p in &chips {
            assert!(p.name == "tilecrack_1_0" || p.name == "tilecrack_5_2", "{}", p.name);
            assert_eq!(p.vel.1, 1.5);
            assert!((p.pos.0 - 8.5).abs() <= 0.3 + 1e-9, "x {}", p.pos.0);
            assert_eq!(p.pos.1, 64.0 + 0.1);
        }
        // (it runs south: the velocity is z, the chips fly back)
        assert!(chips.iter().any(|p| p.vel.2 < -0.4), "thrown back against the run");
        assert!(chips.iter().all(|p| p.vel.0.abs() < 1e-9), "no sideways run");
        assert!(chips.iter().any(|p| p.name == "tilecrack_5_2"), "the planks it ran over, metadata 2");
        // a world that is not shown draws and shows nothing
        let mut w = plateau();
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        for _ in 0..40 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys { forward: true, sprint: true, ..Default::default() });
        }
        assert!(b.base.sprinting && w.client_particles.is_empty());
        // in the water it kicks up nothing (`!isInWater()`)
        let mut w = plateau();
        w.is_multiplayer = true;
        for x in 0..16 {
            for z in 0..16 {
                w.set_block_with_metadata(x, 64, z, 9, 0, 0);
            }
        }
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        for _ in 0..40 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys { forward: true, sprint: true, ..Default::default() });
        }
        assert!(b.living.in_water);
        let n = w.client_particles.iter().filter(|p| p.name.starts_with("tilecrack_")).count();
        assert!(n < 10, "{n} chips, only before it reached the water");
    }
}
