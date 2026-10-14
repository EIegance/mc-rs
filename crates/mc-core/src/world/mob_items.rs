//! Items used on a mob that no `interactMob` took (D184): `PlayerEntity.interact` calls `ItemStack.interact(player, mob)`
//! after `MobEntity.interact` returned false. The dye (`DyeItem.interact`: a sheep that is not sheared takes the colour
//! `~damage & 15`, one dye used up; the item counts as used on any sheep) and the name tag (`NameTagItem.interact`: a
//! named tag names a mob, which then never despawns; one tag used up). In creative mode the item is a copy: nothing is
//! used up.

use super::*;
use crate::entity::{Entity, Loot, MobKind, PlayerEntity};
use mc_jvm::JString;

impl World {
    /// The mob's living part (a `PathMob` or a bat), if the target is a `MobEntity`.
    fn mob_living_mut(&mut self, target: u64) -> Option<&mut crate::entity::LivingBase> {
        match self.entity_map.get_mut(&target) {
            Some(Entity::PathMob(m)) => Some(&mut m.living),
            Some(Entity::Bat(b)) => Some(&mut b.living),
            _ => None,
        }
    }

    /// `ItemStack.interact(player, target)` for the dye and the name tag held in slot `sel`; true if the item took it
    /// (vanilla then drops an emptied stack in survival).
    pub(super) fn mob_item_interact(&mut self, p: &mut PlayerEntity, target: u64, sel: usize) -> bool {
        let Some(held) = p.inventory.items[sel].clone() else { return false };
        let creative = p.abilities.creative_mode;
        match held.id {
            351 => {
                // DyeItem.interact: a sheep (even a sheared one or one of the colour) counts as used
                let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { return false };
                if m.kind != MobKind::Sheep {
                    return false;
                }
                let color = !held.metadata & 15;
                let Loot::Sheep { sheared, color: old } = m.living.loot else { unreachable!("a sheep's loot") };
                if !sheared && old != color {
                    m.living.loot = Loot::Sheep { sheared, color };
                    if !creative {
                        p.inventory.items[sel].as_mut().expect("held").size -= 1;
                    }
                }
            }
            421 => {
                // NameTagItem.interact: a tag with a custom name names a MobEntity and makes it persistent
                if !crate::anvil::has_custom_hover_name(&held) {
                    return false;
                }
                let name: JString = held.nbt.as_ref().and_then(|t| t.get_compound("display")).and_then(|d| d.get_string("Name")).cloned().expect("a custom name");
                let Some(l) = self.mob_living_mut(target) else { return false };
                l.custom_name = name;
                l.persistent = true;
                if !creative {
                    p.inventory.items[sel].as_mut().expect("held").size -= 1;
                }
            }
            _ => return false,
        }
        if !creative && p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
            p.inventory.items[sel] = None;
        }
        true
    }
}
