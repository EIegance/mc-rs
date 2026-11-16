//! VOX guard duty (alpha 5, A5-1; ALPHA5 1.2). A5-0 holds the contract only: the duty states are `vox_ext::types::duty` (`VoxVillager::duty`, saved), the watch rotation and the
//! gear sets are `vox_ext::work`. Nothing here runs yet; A5-1 fills the gear-up and gear-down visits, the day watch and the fight-back.

/// The duty state a guard has with no rota or no `vox-guards`: what every save starts with.
pub const DEFAULT_DUTY: u8 = crate::vox_ext::types::duty::OFF;
