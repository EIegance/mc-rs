//! What the client's own prediction of `PlayerEntity.interact` / `PlayerEntity.attack` (the client crate's `net_client::predict`) asks of the
//! world's server-side tables: the class tests (`instanceof Monster`, `PassiveEntity`), the wolf's meats, the enchantment arithmetic of a
//! blow and the look vector. Plain re-exports of crate-private helpers; no behaviour of their own.

use crate::entity::MobKind;
use crate::item::ItemStack;
use crate::world::World;

/// `instanceof Monster` (`MonsterEntity`s, slimes, ghasts, the dragon): never `isTameable()`.
pub fn mob_is_monster(kind: MobKind) -> bool {
    super::leash::is_monster(kind)
}

/// The mobs whose `interactMob` ends in `PassiveEntity.interactMob` (an animal, a tameable, a villager).
pub fn mob_is_passive(kind: MobKind) -> bool {
    super::egg_baby::is_passive(kind)
}

/// `instanceof AnimalEntity`: the kinds whose `mobTick` counts down `inLoveTimer`.
pub fn mob_is_animal(kind: MobKind) -> bool {
    matches!(kind, MobKind::Pig | MobKind::Cow | MobKind::MushroomCow | MobKind::Sheep | MobKind::Chicken | MobKind::Wolf | MobKind::Ocelot | MobKind::Horse)
}

/// `Item.BY_ID[id] instanceof FoodItem && canBeCooked()` -> its hunger points: the meats a wolf eats.
pub fn wolf_food_points(id: i32) -> Option<i32> {
    super::pets::wolf_food_points(id)
}

/// `EnchantmentHelper.modifyDamage(player, target)` of the held stack against a target of this kind (None: not a mob).
pub fn enchant_extra_damage(held: Option<&ItemStack>, target: Option<MobKind>) -> f32 {
    super::monsters::ench_extra_damage(held, super::monsters::mob_type_of(target))
}

/// `EnchantmentHelper.getLevel(id, stack)`.
pub fn enchant_level(held: Option<&ItemStack>, id: i32) -> i32 {
    super::monsters::ench_level(held, id)
}

impl World {
    /// `LivingEntity.getLookVector(1.0F)`.
    pub fn look_vector_of(yaw: f32, pitch: f32) -> (f64, f64, f64) {
        Self::look_vector(yaw, pitch)
    }
}
