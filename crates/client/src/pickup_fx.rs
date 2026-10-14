//! `EntityPickupParticle` (`EntityPickupFX`): the picked-up item, orb or arrow flies to the collector in 3 ticks.
//!
//! Made by `ClientNetworkHandler.handleEntityPickup` (packet 22; in a single player game the integrated server's own pickup sends
//! it), which also plays the sound. The particle keeps the entity as it was and draws it with
//! `EntityRenderDispatcher.render(entity, x, y, z, yaw, tickDelta)` at a point between the entity and the collector's chest
//! (`collector.y + offsetY`, -0.5), `(age + tickDelta) / lifetime` squared of the way.

use mc_core::entity::Entity;

/// The distance of the flight, in ticks (`lifetime`).
pub const LIFETIME: i32 = 3;
/// `offsetY` the handler passes.
pub const OFFSET_Y: f32 = -0.5;

#[derive(Clone, Debug)]
pub struct PickupFx {
    /// The collected entity, frozen at its place.
    pub entity: Entity,
    /// The network id of the collector (`collectorId`); None: the local player.
    pub collector: Option<i32>,
    pub age: i32,
}

impl PickupFx {
    pub fn new(entity: Entity, collector: Option<i32>) -> Self {
        Self { entity, collector, age: 0 }
    }

    /// `tick()`: false once `age == lifetime` (the particle is removed).
    pub fn tick(&mut self) -> bool {
        self.age += 1;
        self.age != LIFETIME
    }

    /// Where the entity is drawn: the entity's place moved `((age + tickDelta) / lifetime)^2` of the way to the collector's
    /// interpolated position `(x, y, z)` (its `y` plus `offsetY`).
    pub fn position(&self, collector: (f64, f64, f64), partial: f32) -> (f64, f64, f64) {
        let mut t = (self.age as f32 + partial) / LIFETIME as f32;
        t *= t;
        let b = self.entity.base();
        let c = (collector.0, collector.1 + OFFSET_Y as f64, collector.2);
        (b.x + (c.0 - b.x) * t as f64, b.y + (c.1 - b.y) * t as f64, b.z + (c.2 - b.z) * t as f64)
    }

    /// The cell `Entity.getLightLevel` reads for the particle (a 0.2 x 0.2 box with `eyeHeight` 0.1 at the entity's place).
    pub fn light_cell(&self) -> (i32, i32, i32) {
        let b = self.entity.base();
        let size = 0.2f32;
        let eye = (size / 2.0f32) as f64;
        let h = (size as f64) * 0.66;
        (b.x.floor() as i32, (b.y - eye + h).floor() as i32, b.z.floor() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::entity::ItemEntity;
    use mc_core::item::ItemStack;

    fn fx() -> PickupFx {
        PickupFx::new(Entity::Item(ItemEntity::new(10.0, 64.0, 20.0, ItemStack::new(4, 1, 0))), None)
    }

    #[test]
    fn it_lives_three_ticks() {
        let mut f = fx();
        assert!(f.tick());
        assert!(f.tick());
        assert!(!f.tick(), "the third tick removes it");
    }

    #[test]
    fn it_flies_a_squared_share_of_the_way() {
        let mut f = fx();
        let c = (13.0, 65.62, 20.0);
        let at0 = f.position(c, 0.0);
        assert_eq!(at0, (10.0, 64.0, 20.0));
        f.age = 1;
        let (x, y, _) = f.position(c, 0.5);
        let t = (1.5f32 / 3.0f32) * (1.5f32 / 3.0f32);
        assert!((x - (10.0 + 3.0 * t as f64)).abs() < 1e-9);
        // the point aims half a block under the collector's y
        assert!((y - (64.0 + (65.62 - 0.5 - 64.0) * t as f64)).abs() < 1e-6);
    }
}
