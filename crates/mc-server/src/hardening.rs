//! `server-hardening` (ROBUST-HARDEN, extension): limits on what one client can ask of the server in a single packet, in the style of the
//! checks later 1.x versions made. With the switch off ([`crate::Net::hardening`] false, the core's default) none of this runs and the server
//! is vanilla 1.6.4. See `docs/decisions/pending/server-abuse-audit.md` rows 1, 2 and 7.

/// A move packet whose distance (squared) beyond what the player's own velocity explains is more than this is "moved too quickly" (the
/// vanilla check takes `min(|delta|, |velocity|)` per axis, so one packet with a far target and a small velocity passed it: a teleport).
pub const MAX_MOVE_EXCESS_SQ: f64 = 100.0;
/// The `y` of a move packet outside this is "Illegal position" (the Deep reaches -128, the tall world 512: the margins are generous).
pub const MIN_MOVE_Y: f64 = -256.0;
pub const MAX_MOVE_Y: f64 = 1024.0;
/// A block use from farther than this (squared, 16 blocks; the use itself needs 8) is dropped without an answer: the answer reads, and so
/// loads, the chunk at the packet's coordinates.
pub const MAX_USE_DIST_SQ: f64 = 256.0;
/// A book and quill or written book of more pages is refused (the vanilla client stops at 50).
pub const MAX_BOOK_PAGES: usize = 50;

/// A player's village edits (`MCRS|Vox` VillageEdit) are taken at most once per this many ticks; each answers with the village's whole state.
pub const VOX_EDIT_GAP: i32 = 5;
/// A player's voice state toggles and group changes (`MCRS|Voice`) are taken at most once per this many ticks (one second): each is broadcast to every voice player.
pub const VOICE_GAP: i32 = 20;
/// A Proto2 deep-view toggle is taken at most once per this many ticks (each resets the pass throttle: a window pass every tick).
pub const DEEP_TOGGLE_GAP: i32 = 20;
/// Tab completions (packet 203) answered per player and tick.
pub const TAB_PER_TICK: u8 = 4;
/// A player's art Delete / Restore (`MCRS|Art`) is taken at most once per this many ticks.
pub const ART_ACTION_GAP: i32 = 10;

/// Whether a move packet's position is outside what a player can be at (not a number, or a `y` out of the world).
pub fn illegal_position(x: f64, y: f64, z: f64) -> bool {
    !(x.is_finite() && z.is_finite() && (MIN_MOVE_Y..=MAX_MOVE_Y).contains(&y))
}

/// The 1.7 rule: the squared distance moved less the squared velocity of the player is more than [`MAX_MOVE_EXCESS_SQ`].
pub fn moved_too_quickly(dx: f64, dy: f64, dz: f64, vel: (f64, f64, f64)) -> bool {
    let moved = dx * dx + dy * dy + dz * dz;
    let known = vel.0 * vel.0 + vel.1 * vel.1 + vel.2 * vel.2;
    let excess = moved - known;
    // (a NaN distance is refused as well)
    excess > MAX_MOVE_EXCESS_SQ || excess.is_nan()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_outside_the_world_or_not_numbers_are_illegal() {
        assert!(!illegal_position(0.0, 64.0, 0.0));
        assert!(!illegal_position(3.0e7, -128.0, -3.0e7));
        assert!(illegal_position(0.0, 1.0e15, 0.0));
        assert!(illegal_position(0.0, -1.0e15, 0.0));
        assert!(illegal_position(f64::NAN, 64.0, 0.0));
        assert!(illegal_position(0.0, f64::NAN, 0.0));
        assert!(illegal_position(0.0, 64.0, f64::INFINITY));
    }

    #[test]
    fn a_move_far_beyond_the_velocity_is_too_quick() {
        // a falling player (velocity 3 a tick) may move 3 blocks, a sprinter 0.3; 10 blocks of surplus is the line
        assert!(!moved_too_quickly(0.3, 0.0, 0.0, (0.0, 0.0, 0.0)));
        assert!(!moved_too_quickly(0.0, -3.0, 0.0, (0.0, -3.0, 0.0)));
        assert!(!moved_too_quickly(9.9, 0.0, 0.0, (0.0, 0.0, 0.0)));
        assert!(moved_too_quickly(10.1, 0.0, 0.0, (0.0, 0.0, 0.0)));
        assert!(moved_too_quickly(1.0e6, 0.0, 0.0, (0.01, 0.0, 0.0)));
        assert!(moved_too_quickly(f64::INFINITY, 0.0, 0.0, (0.0, 0.0, 0.0)));
    }
}
