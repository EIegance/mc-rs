//! A spawn egg in hand, right-clicked on a passive mob (B1): `PassiveEntity.interactMob` on the server. Every passive mob
//! answers with true for a spawn egg (the held item's own `interact` is not reached, nor a pig's ride). The egg's type,
//! `Entities.getType(metadata)`, makes a baby of the mob when its class is assignable from the mob's (a cow egg on a
//! mooshroom too: `MooshroomEntity extends CowEntity`): `makeChild(this)`, `setBreedingAge(-24000)`, the child placed at
//! the parent's position (angles 0), added, named after the egg's display name, and the egg used up (not in creative;
//! the slot cleared at zero). A mismatched egg does nothing. The parent's Random takes the draws of `makeChild` (a sheep's
//! colour, a horse's variant and stats, a villager's profession).

use super::*;
use crate::entity::{Entity, MobKind, PathMob, PlayerEntity};

/// `Entities.getType(egg) isAssignableFrom(mob class)` for the spawn eggs of the passive mobs.
fn egg_fits(egg: i32, kind: MobKind) -> bool {
    match egg {
        90 => kind == MobKind::Pig,
        91 => kind == MobKind::Sheep,
        92 => matches!(kind, MobKind::Cow | MobKind::MushroomCow),
        93 => kind == MobKind::Chicken,
        95 => kind == MobKind::Wolf,
        96 => kind == MobKind::MushroomCow,
        98 => kind == MobKind::Ocelot,
        100 => kind == MobKind::Horse,
        120 => kind == MobKind::Villager,
        _ => false,
    }
}

/// The mobs whose `interactMob` ends in `PassiveEntity.interactMob` (an animal, a tameable, a villager).
pub(super) fn is_passive(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Pig | MobKind::Cow | MobKind::MushroomCow | MobKind::Sheep | MobKind::Chicken | MobKind::Wolf | MobKind::Ocelot | MobKind::Horse | MobKind::Villager
    )
}

impl World {
    /// `PassiveEntity.interactMob(player)` with a spawn egg in the selected slot `sel` (the server: `isMultiplayer` is
    /// false). The mob is taken out of the map while its child is made (the parent's Random is written back before the
    /// child is added, as the parent is in the world all along).
    pub(super) fn passive_spawn_egg(&mut self, p: &mut PlayerEntity, target: u64, sel: usize) {
        let Some(stack) = p.inventory.items[sel].clone() else { return };
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&target) else { unreachable!("the target") };
        if !egg_fits(stack.metadata, m.kind) {
            self.entity_map.insert(target, Entity::PathMob(m));
            return;
        }
        // Entities.getType(egg) and makeChild(this): the mate is the parent itself
        let mate: PathMob = (*m).clone();
        let mut child = self.animal_make_child(m.kind, &mut m.living, &m.tame, &mate);
        let (px, py, pz) = (m.base.x, m.base.y, m.base.z);
        self.entity_map.insert(target, Entity::PathMob(m));
        // setBreedingAge(-24000), setPositionAndAngles(x, y, z, 0, 0)
        {
            let PathMob { base, living, age, kind, .. } = &mut child;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, -24000);
        }
        Self::set_position_and_angles(&mut child.base, &mut child.living, px, py, pz, 0.0, 0.0);
        // world.addEntity, then setCustomName(getHoverName()) when the egg has a display name
        let name = super::spawn_eggs::egg_name(&stack);
        self.add_mob_then(child, |_, c| {
            if let Some(n) = name {
                c.living.custom_name = n;
            }
        });
        // the egg is used up (not in creative; the slot cleared at zero)
        if !p.abilities.creative_mode {
            let st = p.inventory.items[sel].as_mut().expect("the held egg");
            st.size -= 1;
            if st.size <= 0 {
                p.inventory.items[sel] = None;
            }
        }
    }
}
