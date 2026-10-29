//! Backports (BP-1, `docs/extensions/backports/PLAN.md`): the game logic of the modern features, one file per feature group, each behind its
//! `bp_*` switch (`mc_backports::Feature`). [`World::backports`](crate::world::World::backports) is the set in force; its default is none, so the
//! core, the oracle tests and any server that did not switch them on see vanilla 1.6.4 (every hook starts with an `is(..)` test and changes
//! nothing, draws nothing, sends nothing when it is off).

pub mod arrow;
pub mod building;
pub mod explosion;
pub mod ghast;
pub mod mushroom;
pub mod pets;
pub mod pick_nbt;
pub mod recipes;
pub mod render;
pub mod rod;
pub mod stats;
pub mod tempt;
pub mod tools;
