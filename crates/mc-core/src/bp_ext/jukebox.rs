//! `bp_dispenser_jukebox`: a dispenser facing an empty jukebox puts a music disc into it (`World::jukebox_insert`, the player's own path), and it plays.
//! Modern rule: only an empty jukebox takes the disc; a full one (or no jukebox in front) leaves the dispenser to its normal behaviour, which shoots
//! the disc out as an item.

use crate::custom_art::CUSTOM_DISC;

/// The vanilla records (13 .. wait, 2256..=2267) and the Custom Disc.
pub fn is_disc(id: i32) -> bool {
    (2256..=2267).contains(&id) || id == CUSTOM_DISC
}

// ---- `bp_jukebox_automation`: how long a song plays (what the server tracks; the client's own stream ends by itself)

/// The tracks of the twelve records in seconds, in the order of their ids (13, cat, blocks, chirp, far, mall, mellohi, stal, strad, ward, 11, wait):
/// the lengths of modern's `JukeboxSong` (`length_in_seconds`), the same recordings.
pub const RECORD_SECONDS: [i32; 12] = [178, 185, 345, 185, 174, 197, 96, 150, 188, 251, 71, 238];

/// Modern keeps a jukebox "playing" for 20 ticks after the track's length (`JukeboxBlockEntity.shouldRecordStopPlaying`: the sound's tail).
pub const RECORD_EXTRA_TICKS: i64 = 20;

/// The game ticks a disc plays for: a vanilla record's track, a Custom Disc's stored seconds (1 at least), plus [`RECORD_EXTRA_TICKS`]; 0 for another item.
pub fn song_ticks(stack: &crate::item::ItemStack) -> i64 {
    let seconds = if stack.id == CUSTOM_DISC {
        crate::custom_art::tag::DiscTag::from_stack(stack).map_or(1, |t| t.seconds.max(1))
    } else if (2256..=2267).contains(&stack.id) {
        RECORD_SECONDS[(stack.id - 2256) as usize]
    } else {
        return 0;
    };
    seconds as i64 * 20 + RECORD_EXTRA_TICKS
}
