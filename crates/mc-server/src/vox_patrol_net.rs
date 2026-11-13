//! The server's side of the Guards tab (alpha 2, package E1; `mc_net::vox_channel` kinds 7 Guards and 8 PatrolEdit, `docs/extensions/villagers/ALPHA2.md` E1).
//! E0 holds the signatures: `vox_net.rs` calls them, so E1 edits this file alone. Only Kings may edit (`mc_core::vox_ext::ledger::role_of`).

use mc_core::world::World;
use mc_net::vox_channel::Message;

use crate::Net;

/// The Guards message of village `vi` (record index): the patrols, the guards with their rank, merit, form, morale, gear and billet. `None` while the village has
/// no patrols or `vox_patrols` is off (E1 fills it).
pub fn guards_message(_world: &World, _vi: usize) -> Option<Message> {
    None
}

impl Net {
    /// A PatrolEdit of player `idx` (move a guard to a patrol, pin a patrol to a sector, garrison on/off, rename): refused for non-Kings, with a chat line; the answer
    /// is a fresh Guards message (E1 fills it).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn vox_patrol_edit(&mut self, _world: &mut World, _idx: usize, _village: i32, _op: u8, _entity: i32, _patrol: u8, _sector: i8, _name: &str) {}
}
