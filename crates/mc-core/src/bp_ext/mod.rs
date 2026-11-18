//! Backports (BP-1, `docs/extensions/backports/PLAN.md`): the game logic of the modern features, one file per feature group, each behind its
//! `bp_*` switch (`mc_backports::Feature`). [`World::backports`](crate::world::World::backports) is the set in force; its default is none, so the
//! core, the oracle tests and any server that did not switch them on see vanilla 1.6.4 (every hook starts with an `is(..)` test and changes
//! nothing, draws nothing, sends nothing when it is off).

pub mod air;
pub mod arrow;
pub mod baby;
pub mod bed;
pub mod blocks;
pub mod boats;
pub mod building;
pub mod coarse_dirt;
pub mod explosion;
pub mod fishing;
pub mod ghast;
pub mod jukebox;
pub mod leads;
pub mod mushroom;
pub mod pets;
pub mod pick_nbt;
pub mod recipes;
pub mod render;
pub mod rod;
pub mod sponge;
pub mod stonecutter;
pub mod stats;
pub mod tempt;
pub mod tools;
pub mod vox_blocks;
pub mod witch_spawn;

/// Sets the process-wide switches of the backports whose items and recipes are read where no world is at hand (the huge mushroom and sponge subtypes,
/// the fishing enchantments): the server calls it when it starts with its set, a client with the set its server announced (and with none when it joins a
/// server over the network, until the announcement comes).
///
/// The mesher's set ([`render`]) is set here too, so a server in this process (the integrated one) sets it when it opens, not only when its client's
/// `MCRS|Ext` announcement arrives (the pot's wither rose and the other mesher reads depend on it).
pub fn set_process_flags(b: mc_backports::Backports) {
    mushroom::set_subtypes(b.is(mc_backports::Feature::MushroomSilk));
    sponge::set_active(b.is(mc_backports::Feature::Sponge));
    coarse_dirt::set_active(b.is(mc_backports::Feature::CoarseDirt));
    fishing::set_enchants_active(b.is(mc_backports::Feature::FishingEnchants));
    blocks::set_active(b);
    render::set(b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_flags_set_the_mesher_switch_as_well() {
        // (a server in this process, the integrated one, sets the flags and no announcement follows: the mesher reads the set of its server)
        let rose = mc_backports::Backports::none().with(mc_backports::Feature::WitherRose, true);
        set_process_flags(rose);
        assert!(render::current().is(mc_backports::Feature::WitherRose), "the mesher's switch is on");
        set_process_flags(mc_backports::Backports::none());
        assert!(!render::current().is(mc_backports::Feature::WitherRose), "and off again with none");
    }
}
