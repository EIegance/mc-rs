//! The extension `spectator-mode` (SPECTATOR, game mode 3): the world's side. A spectator is in no area query
//! ([`World::entities_in_box_of`] drops it), so no pressure plate, tripwire, arrow, blast, piston or pickup meets it; its body has
//! `no_clip` (`PlayerEntity::apply_game_mode`), so it moves through blocks. Nothing here runs without a player in game mode 3.

use super::*;
use crate::entity::Entity;

impl World {
    /// Whether any player of this world is a spectator (a cheap test for the area queries: a handful of players at most).
    pub fn has_spectator(&self) -> bool {
        self.player_ids.iter().any(|id| self.is_spectator_id(*id))
    }

    /// Whether `id` is a player in game mode 3.
    pub fn is_spectator_id(&self, id: u64) -> bool {
        matches!(self.entity_map.get(&id), Some(Entity::Player(p)) if p.is_spectator())
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::{Aabb, Entity, PlayerEntity, SPECTATOR};
    use crate::world::World;

    fn world_with_player(mode: i32) -> (World, u64) {
        let mut w = crate::server::start_with(3, crate::biome_layer::WorldGeneratorType::Default, true).world;
        let mut p = w.new_server_player("watcher", (8, 64, 8), 16, 0);
        p.game_mode = mode;
        p.apply_game_mode();
        let at = (p.base.x, p.base.y, p.base.z);
        w.add_entity(Entity::Player(Box::new(p)));
        let id = *w.entity_order.last().expect("added");
        w.player_ids.push(id);
        w.players.push(at);
        (w, id)
    }

    fn big_box(w: &World, id: u64) -> Aabb {
        let b = w.entity_map[&id].base();
        Aabb::new(b.x - 4.0, b.y - 4.0, b.z - 4.0, b.x + 4.0, b.y + 4.0, b.z + 4.0)
    }

    #[test]
    fn the_mode_gives_a_flying_invulnerable_no_clip_body_and_leaving_it_takes_that_away() {
        let (w, id) = world_with_player(SPECTATOR);
        let Entity::Player(p) = &w.entity_map[&id] else { panic!("a player") };
        let mut p = (**p).clone();
        assert!(p.is_spectator() && p.base.no_clip);
        let a = &p.abilities;
        assert!(a.allow_flying && a.flying && a.invulnerable && !a.may_build && !a.creative_mode);
        for mode in [0, 1, 2] {
            p.game_mode = mode;
            p.apply_game_mode();
            assert!(!p.is_spectator() && !p.base.no_clip, "mode {mode}: the body collides again");
        }
        p.game_mode = 0;
        p.apply_game_mode();
        assert!(!p.abilities.flying && !p.abilities.allow_flying && !p.abilities.invulnerable && p.abilities.may_build);
    }

    #[test]
    fn the_mode_id_3_is_survival_for_the_vanilla_reader() {
        assert_eq!([-1, 0, 1, 2, 3, 4, 99].map(PlayerEntity::game_mode_by_id), [-1, 0, 1, 2, 0, 0, 0]);
    }

    #[test]
    fn a_spectator_is_in_no_area_query_and_a_survival_player_is() {
        let (w, id) = world_with_player(SPECTATOR);
        assert!(w.has_spectator() && w.is_spectator_id(id));
        assert!(!w.entities_in_box(None, &big_box(&w, id)).contains(&id), "a spectator is left out of the area queries");
        let (w, id) = world_with_player(0);
        assert!(!w.has_spectator() && !w.is_spectator_id(id));
        assert!(w.entities_in_box(None, &big_box(&w, id)).contains(&id), "a survival player is found");
    }

    #[test]
    fn the_saved_player_has_the_mode_and_the_old_reader_reads_it_as_survival() {
        let (mut w, _) = world_with_player(0);
        let mut p = w.new_server_player("saved", (8, 64, 8), 16, 0);
        p.game_mode = SPECTATOR;
        p.apply_game_mode();
        let nbt = crate::entity_nbt::write_player(&p);
        let mut q = w.new_server_player("saved", (8, 64, 8), 16, 0);
        assert!(matches!(nbt.get("playerGameType"), Some(crate::nbt::Nbt::Int(3))));
        crate::entity_nbt::read_player(&mut q, &nbt).expect("reads");
        assert_eq!(q.game_mode, 0, "the reader is vanilla's; the server restores the 3");
        q.game_mode = SPECTATOR;
        q.apply_game_mode();
        assert!(q.base.no_clip && q.abilities.flying && q.abilities.invulnerable);
        // an old world's player (mode 0) reads as before
        let old = w.new_server_player("old", (8, 64, 8), 16, 0);
        let nbt = crate::entity_nbt::write_player(&old);
        let mut r = w.new_server_player("old", (8, 64, 8), 16, 0);
        crate::entity_nbt::read_player(&mut r, &nbt).expect("reads");
        assert_eq!((r.game_mode, r.base.no_clip), (0, false));
    }

    /// The vertical change one tick of a flying body makes with a jump or a sneak, less the same tick with no key.
    fn vertical_step(w: &mut World, mode: i32, fly: f32, jump: bool, sneak: bool) -> f64 {
        let mut step = |keys: bool| {
            let mut p = w.new_server_player("flier", (8, 64, 8), 16, mode);
            p.game_mode = mode;
            p.apply_game_mode();
            p.abilities.flying = true;
            p.abilities.fly_speed = fly;
            p.base.on_ground = false;
            World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 120.0, 8.5, 0.0, 0.0);
            let y0 = p.base.y;
            w.player_travel_input(&mut p, 0.0, 0.0, keys && jump, keys && sneak, false);
            p.base.y - y0
        };
        step(true) - step(false)
    }

    /// SPECTATOR: the fly speed scales the vertical flight too: a jump or a sneak step is proportional to the fly speed (3 times
    /// as much at 0.15 as at the default 0.05). The default spectator climbs as a creative body does, and a creative body's
    /// climb does not depend on its fly speed.
    #[test]
    fn the_fly_speed_scales_a_spectators_vertical_flight_and_a_creative_one_keeps_its_climb() {
        let mut w = crate::server::start_with(3, crate::biome_layer::WorldGeneratorType::Default, true).world;
        let up = vertical_step(&mut w, SPECTATOR, 0.05, true, false);
        let down = vertical_step(&mut w, SPECTATOR, 0.05, false, true);
        assert!(up > 0.0 && down < 0.0, "the default climb and sink: {up} {down}");
        assert!((vertical_step(&mut w, SPECTATOR, 0.15, true, false) - 3.0 * up).abs() < 1e-6, "a fly speed of 0.15 climbs three times as fast");
        // (a sneak also lowers the body by a fixed amount whatever the fly speed: only the step grows, by 0.3 of velocity from
        // 0.15 to 0.45, which moves the body twice its climb further down)
        let down15 = vertical_step(&mut w, SPECTATOR, 0.15, false, true);
        assert!((down15 - down + 2.0 * up).abs() < 1e-6, "the sneak step grows with the fly speed: {down} at 0.05, {down15} at 0.15");
        assert!((vertical_step(&mut w, SPECTATOR, 0.01, true, false) - up / 5.0).abs() < 1e-6, "the bottom of the wheel: a fifth of the default");
        // creative: the vanilla climb, whatever its fly speed
        assert!((vertical_step(&mut w, 1, 0.05, true, false) - up).abs() < 1e-9, "creative climbs as a spectator does at the default");
        assert!((vertical_step(&mut w, 1, 0.15, true, false) - up).abs() < 1e-9, "creative's climb ignores the fly speed");
        let creative_sink = vertical_step(&mut w, 1, 0.05, false, true);
        assert!((vertical_step(&mut w, 1, 0.15, false, true) - creative_sink).abs() < 1e-9, "and its sink");
    }
}
