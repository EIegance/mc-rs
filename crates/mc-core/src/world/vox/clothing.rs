//! VOX clothing (alpha 2, package E4, `vox_village_life`): a leatherworker's level gives the villagers and guards of the village health and armour.
//! E0 holds the hook signature; the body is empty until E4 (`docs/extensions/villagers/ALPHA2.md` E4).

use super::DawnV;
use super::*;

impl World {
    /// The per-villager dawn slot of clothing (E4; runs when `vox_village_life` is on): applies the fixed-UUID health / armour modifiers by the village's `clothing_level`.
    pub(in crate::world) fn vox_clothing_dawn(&mut self, _d: &DawnV, _l: &mut LivingBase, _v: &VoxVillager) {}
}
