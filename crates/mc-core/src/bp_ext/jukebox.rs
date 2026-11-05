//! `bp_dispenser_jukebox`: a dispenser facing an empty jukebox puts a music disc into it (`World::jukebox_insert`, the player's own path), and it plays.
//! Modern rule: only an empty jukebox takes the disc; a full one (or no jukebox in front) leaves the dispenser to its normal behaviour, which shoots
//! the disc out as an item.

use crate::custom_art::CUSTOM_DISC;

/// The vanilla records (13 .. wait, 2256..=2267) and the Custom Disc.
pub fn is_disc(id: i32) -> bool {
    (2256..=2267).contains(&id) || id == CUSTOM_DISC
}
