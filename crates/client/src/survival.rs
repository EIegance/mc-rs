//! Survival in the sandbox (D131): the walking body is the integrated server's player, so the server-side rules act on it -
//! the fall damage `ServerPlayerEntity.handleFall` applies after each movement, hunger and exhaustion, the hazards of
//! `baseTick`, death (the drops, the death message, the experience) and the respawn of `PlayerManager.respawn`. All of it
//! is `mc_core` code that `oracle_walk`, `oracle_survival` and the hunger / eating oracles check; this module only wires a
//! body to it the way the client runs one, and reads the numbers `GameGui.renderStatusBars` shows.

use mc_core::entity::PlayerEntity;
use mc_core::world::{WalkClient, WalkKeys, World};

/// `GameMode.setAbilities` (the sandbox has the two modes the F4 key switches between).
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

/// One tick of the body: the client's input and `PlayerEntity.tick` (`WalkClient::tick`: hunger, hazards, the item in use and
/// the death ticks run in it), then what the server does with the movement the client sent: `handleFall(dy, onGround)`.
/// A dead player has no input (`isMovementBlocked`).
pub fn tick_body(w: &mut World, b: &mut PlayerEntity, walk: &mut WalkClient, keys: &WalkKeys) {
    let keys = if b.living.health <= 0.0 { WalkKeys::default() } else { *keys };
    // the server's tick of the player counts the spawn protection down
    b.spawn_protection_ticks -= 1;
    let y0 = b.base.y;
    walk.tick(w, b, &keys);
    let (dy, on_ground) = (b.base.y - y0, b.base.on_ground);
    if b.living.health > 0.0 {
        w.player_handle_fall(b, dy, on_ground);
    }
}

/// `PlayerManager.respawn(player, 0, false)` for the dead `old`: a new player at the world's spawn point (its constructor's
/// search), or at the bed it set (`bed_spawn_point`) when the bed is still there. The inventory was dropped on death and
/// the experience is not carried over (`copyFrom(player, false)`). Returns the body, standing on the feet position found.
pub fn respawn(w: &mut World, old: &PlayerEntity, creative: bool) -> Box<PlayerEntity> {
    let spawn = w.spawn_point;
    let mut b = make_body(w, &old.name, spawn, creative);
    if let Some(pos) = old.spawn_point {
        // PlayerEntity.loadSpawnPoint: the chunks around the bed are loaded
        for (ax, az) in [(-3, -3), (3, -3), (-3, 3), (3, 3)] {
            w.load_chunk((pos.0 + ax) >> 4, (pos.2 + az) >> 4);
        }
        let found = if w.get_block(pos.0, pos.1, pos.2) == 26 {
            w.bed_spawn_point(pos.0, pos.1, pos.2, 0)
        } else {
            let m0 = w.get_material(pos.0, pos.1, pos.2).props();
            let m1 = w.get_material(pos.0, pos.1 + 1, pos.2).props();
            let free = |m: &mc_core::block::MaterialProps| !m.solid && !m.liquid;
            if old.respawn_forced && free(m0) && free(m1) {
                Some(pos)
            } else {
                None
            }
        };
        if let Some(v) = found {
            place(&mut b, (v.0 as f32 + 0.5f32) as f64, (v.1 as f32 + 0.1f32) as f64, (v.2 as f32 + 0.5f32) as f64, 0.0, 0.0);
            b.spawn_point = Some(pos);
            b.respawn_forced = old.respawn_forced;
        }
    }
    // the spawn chunk is loaded; out of any block
    w.load_chunk((b.base.x as i32) >> 4, (b.base.z as i32) >> 4);
    while !w.collisions_empty(&b.base.shape.clone()) {
        let (x, y, z) = (b.base.x, b.base.y + 1.0, b.base.z);
        b.base.set_position(x, y, z);
    }
    b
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

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::Chunk;
    use mc_core::entity::Entity;
    use mc_core::item::ItemStack;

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

    fn settle(w: &mut World, b: &mut PlayerEntity, walk: &mut WalkClient, n: usize) {
        for _ in 0..n {
            tick_body(w, b, walk, &WalkKeys::default());
        }
    }

    #[test]
    fn falling_hurts_by_the_vanilla_damage() {
        for (height, damage) in [(3.0, 0.0), (4.0, 1.0), (10.0, 7.0), (23.0, 19.0), (30.0, 20.0)] {
            let mut w = plateau();
            let mut b = body(&mut w, 64.0 + height);
            let mut walk = WalkClient::default();
            // (the health comes back by hunger regeneration 80 ticks after a hit: look at the landing)
            let mut ticks = 0;
            while !b.base.on_ground && b.living.health > 0.0 {
                tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
                ticks += 1;
                assert!(ticks < 120, "never landed");
            }
            assert_eq!(b.base.shape.min_y, 64.0);
            assert_eq!(20.0 - b.living.health, damage, "a fall of {height} blocks");
            if damage >= 20.0 {
                assert!(b.living.health <= 0.0);
            }
        }
    }

    #[test]
    fn a_creative_body_takes_no_fall_damage() {
        let mut w = plateau();
        let mut b = body(&mut w, 90.0);
        set_mode(&mut b, true);
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 200);
        assert_eq!(b.living.health, 20.0);
        assert_eq!(b.food_level, 20);
    }

    #[test]
    fn sprinting_drains_the_food() {
        let mut w = plateau();
        let mut b = body(&mut w, 64.0);
        b.saturation = 0.0;
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 5);
        let mut sprinted = 0.0f64;
        for _ in 0..200 {
            let (x, z) = (b.base.x, b.base.z);
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys { forward: true, sprint: true, ..Default::default() });
            sprinted += ((b.base.x - x).powi(2) + (b.base.z - z).powi(2)).sqrt();
        }
        assert!(sprinted > 30.0, "ran {sprinted}");
        assert!(b.food_level < 20, "food {} after {sprinted} blocks", b.food_level);
        // 0.099999994 exhaustion per metre: 4 per food point (the movement statistics round to centimetres per tick)
        let lost = (20 - b.food_level) as f64 * 4.0 + b.exhaustion as f64;
        assert!((lost - sprinted * 0.1).abs() < sprinted * 0.02 + 0.5, "exhaustion {lost} for {sprinted} blocks");
        // hunger is kept in creative
        let mut c = body(&mut w, 64.0);
        set_mode(&mut c, true);
        let mut walk = WalkClient::default();
        for _ in 0..100 {
            tick_body(&mut w, &mut c, &mut walk, &WalkKeys { forward: true, sprint: true, ..Default::default() });
        }
        assert_eq!((c.food_level, c.exhaustion), (20, 0.0));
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
    fn drowning_hurts_after_the_breath_runs_out() {
        let mut w = plateau();
        for y in 64..=68 {
            for x in 6..=10 {
                for z in 6..=10 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        // the breath is 300 on entering the water; at -20 (320 ticks later) DROWN 2 hurts and the breath is 0
        let mut hurt_at = None;
        for tick in 1..=400 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
            if hurt_at.is_none() && b.living.health < 20.0 {
                hurt_at = Some(tick);
            }
        }
        assert!(matches!(hurt_at, Some(t) if (319..=325).contains(&t)), "first drowning at {hurt_at:?}");
        assert!(b.living.health <= 18.0);
        assert!(b.living.breath <= 0 && b.living.breath > -20);
    }

    #[test]
    fn eating_restores_food_and_uses_the_item_up() {
        let mut w = plateau();
        let mut b = body(&mut w, 64.0);
        b.food_level = 10;
        b.saturation = 0.0;
        b.inventory.items[0] = Some(ItemStack::new(297, 2, 0));
        b.selected_slot = 0;
        assert!(w.player_start_eating(&mut b));
        let mut walk = WalkClient::default();
        for _ in 0..31 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        }
        assert_eq!(b.food_level, 10, "not yet");
        tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        assert_eq!(b.food_level, 15, "bread restores 5");
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(1));
        assert!(b.item_in_use.is_none());
        // a full stomach does not eat
        b.food_level = 20;
        assert!(!w.player_start_eating(&mut b));
    }

    #[test]
    fn death_drops_the_inventory_and_the_respawn_starts_over() {
        let mut w = plateau();
        let mut b = body(&mut w, 64.0);
        b.inventory.items[0] = Some(ItemStack::new(4, 12, 0));
        b.inventory.items[17] = Some(ItemStack::new(264, 3, 0));
        b.inventory.armor[0] = Some(ItemStack::new(298, 1, 0));
        b.xp_level = 5;
        b.food_level = 7;
        b.spawn_protection_ticks = 0;
        let items = |w: &World| w.entities().filter(|e| matches!(e, Entity::Item(_))).count();
        assert_eq!(items(&w), 0);
        assert!(w.player_take_damage(&mut b, mc_core::world::mining::PlayerDamage::Fall, 30.0));
        assert!(b.living.health <= 0.0);
        assert_eq!(w.last_player_death, Some(("death.attack.fall", None)));
        assert_eq!(items(&w), 3, "three stacks dropped");
        assert!(b.inventory.items.iter().all(|s| s.is_none()) && b.inventory.armor.iter().all(|s| s.is_none()));
        // 20 ticks later the experience drops: 35 points
        let mut walk = WalkClient::default();
        settle(&mut w, &mut b, &mut walk, 25);
        let orbs: i32 = w.entities().filter_map(|e| if let Entity::XpOrb(o) = e { Some(o.xp) } else { None }).sum();
        assert_eq!(orbs, 35);
        // the respawn: a new player at the spawn point with nothing of the old one
        let n = respawn(&mut w, &b, false);
        assert_eq!((n.living.health, n.food_level, n.xp_level), (20.0, 20, 0));
        assert!(n.inventory.items.iter().all(|s| s.is_none()));
        assert!((n.base.x - 8.5).abs() <= 6.0 && (n.base.z - 8.5).abs() <= 6.0, "near the spawn point, at {} {}", n.base.x, n.base.z);
        assert_eq!(n.spawn_protection_ticks, 60);
        assert!(!n.abilities.invulnerable);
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

    /// D210: a standing body with its eyes (1.62 over the feet) in a water block two deep holds its breath: `isSubmergedIn(WATER)`
    /// reads the eyes, not 1.62 over them.
    #[test]
    fn a_standing_body_in_two_blocks_of_water_loses_its_breath() {
        let mut w = plateau();
        for y in 64..=65 {
            for x in 6..=10 {
                for z in 6..=10 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut b = body(&mut w, 64.0);
        let mut walk = WalkClient::default();
        for _ in 0..5 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        }
        assert!(b.living.breath < 300, "the breath is {}", b.living.breath);
    }

    /// D210: the sandbox body (`y` at the eyes, 1.62 above the feet) standing in a nether portal - 3 blocks of portal between
    /// obsidian - is not in a wall: `Entity.isInWall` looks at the eyes, not 1.62 above them, so the obsidian lintel (3 blocks
    /// over the feet) is out of reach of the eight points.
    #[test]
    fn standing_in_a_nether_portal_does_not_suffocate() {
        let mut w = plateau();
        // the frame in the xy plane at z 8: obsidian x 9..=12, y 64..=68 round the portal x 10..=11, y 65..=67
        for x in 9..=12 {
            for y in 64..=68 {
                let inside = (10..=11).contains(&x) && (65..=67).contains(&y);
                w.set_block_with_metadata(x, y, 8, if inside { 90 } else { 49 }, 0, 0);
            }
        }
        // the body in the portal, its feet on the bottom row of obsidian
        let mut b = body(&mut w, 65.0);
        place(&mut b, 11.0, 65.0, 8.5, 0.0, 0.0);
        let mut walk = WalkClient::default();
        let eyes = b.base.y;
        assert!((eyes - 66.62).abs() < 1e-5, "the eyes are at {eyes}");
        for t in 0..70 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
            assert_eq!(b.living.health, 20.0, "tick {t}: suffocating in the portal");
        }
        // a stone block in the eyes' cell does suffocate
        let mut w = plateau();
        w.set_block_with_metadata(10, 66, 8, 1, 0, 0);
        let mut b = body(&mut w, 65.0);
        place(&mut b, 10.5, 65.0, 8.5, 0.0, 0.0);
        for _ in 0..5 {
            tick_body(&mut w, &mut b, &mut walk, &WalkKeys::default());
        }
        assert!(b.living.health < 20.0, "stone at the eyes (66.62) is a wall");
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
