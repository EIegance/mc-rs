//! `bp_pet_death`: a named tamed wolf, cat or horse that dies tells its owner how.
//!
//! 1.6.4 sends death messages for players only (`world.rs` `EntityEvent::DeathMessage`). Modern (`TamableAnimal.die`) sends the pet's combat-tracker
//! death message to its owner when the owner is online; user answer 13 adds tamed horses (not `TamableAnimal`s in modern) when they are named.
//! The message is 1.6.4's wording for the cause, with the pet's name where a player's name goes: "Rex was slain by Zombie", "Rex was shot by
//! Skeleton", "Rex burned to death". 1.6.4 keeps no combat tracker for a mob, so the cause comes from the blow that killed it.

use crate::entity::DamageFlags;

/// A pet death noted when the blow lands and told to its owner at the start of the next entity tick (the owner is read from the mob then).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetDeathNote {
    /// The pet's entity id.
    pub id: u64,
    pub key: &'static str,
    /// The attacker's name (the translation's second argument), when the key has one.
    pub attacker: Option<&'static str>,
}

/// The 1.6.4 death-message key for a killing blow: `(key, uses the attacker's name)`.
pub fn message_key(flags: DamageFlags, drown: bool, attacker: Option<bool>) -> (&'static str, bool) {
    match attacker {
        // an attacker is a player (`Some(true)`) or a mob
        Some(player) => {
            if flags.arrow {
                ("death.attack.arrow", true)
            } else if flags.explosive {
                ("death.attack.explosion.player", true)
            } else if flags.projectile {
                ("death.attack.fireball", true)
            } else if player {
                ("death.attack.player", true)
            } else {
                ("death.attack.mob", true)
            }
        }
        None => {
            let key = if flags.out_of_world {
                "death.attack.outOfWorld"
            } else if drown {
                "death.attack.drown"
            } else if flags.fire {
                "death.attack.onFire"
            } else if flags.fall {
                "death.attack.fall"
            } else if flags.explosive {
                "death.attack.explosion"
            } else if flags.block {
                "death.attack.fallingBlock"
            } else {
                "death.attack.generic"
            };
            (key, false)
        }
    }
}

/// Whether a pet with this name tells its owner: only a named one does (user answer 13).
pub fn announces(custom_name: &str) -> bool {
    !custom_name.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_follows_the_cause() {
        let none = DamageFlags::default();
        assert_eq!(message_key(none, false, Some(false)), ("death.attack.mob", true));
        assert_eq!(message_key(none, false, Some(true)), ("death.attack.player", true));
        assert_eq!(message_key(DamageFlags { arrow: true, projectile: true, ..none }, false, Some(false)), ("death.attack.arrow", true));
        assert_eq!(message_key(DamageFlags { explosive: true, ..none }, false, Some(false)), ("death.attack.explosion.player", true));
        assert_eq!(message_key(DamageFlags::FIRE, false, None), ("death.attack.onFire", false));
        assert_eq!(message_key(DamageFlags::FALL, false, None), ("death.attack.fall", false));
        assert_eq!(message_key(none, true, None), ("death.attack.drown", false));
        assert_eq!(message_key(none, false, None), ("death.attack.generic", false));
        assert!(announces("Rex") && !announces(""));
    }
}
