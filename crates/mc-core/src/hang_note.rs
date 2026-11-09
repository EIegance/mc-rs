//! DEEP-TNT-FREEZE: what the server thread was doing last, for the watchdog's report when a tick never ends.
//!
//! A thread cannot be asked for its stack from outside (no signals on Windows), so the few places that can run long (an explosion's rays, a
//! band relight, a chunk's generation, a save) say so here with a relaxed store of a small number; the integrated server's watchdog
//! (`mc_server::watchdog`) reads it when no tick has finished for a minute and writes it, with the blast's position, into the hang report.
//! One global, last writer wins: it is a hint for a human, not a lock.

use std::sync::atomic::{AtomicI32, AtomicU8, Ordering::Relaxed};

/// A phase of the server's work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Note {
    Idle = 0,
    WorldTick = 1,
    Explosion = 2,
    BandRelight = 3,
    ChunkGeneration = 4,
    Save = 5,
}

impl Note {
    pub fn name(self) -> &'static str {
        match self {
            Note::Idle => "between ticks",
            Note::WorldTick => "a world tick",
            Note::Explosion => "an explosion",
            Note::BandRelight => "a light update in a band",
            Note::ChunkGeneration => "generating a chunk",
            Note::Save => "saving",
        }
    }

    fn from_u8(v: u8) -> Note {
        match v {
            1 => Note::WorldTick,
            2 => Note::Explosion,
            3 => Note::BandRelight,
            4 => Note::ChunkGeneration,
            5 => Note::Save,
            _ => Note::Idle,
        }
    }
}

static NOTE: AtomicU8 = AtomicU8::new(0);
static AT: [AtomicI32; 3] = [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0)];

/// The server is now in `note`; the previous phase is returned (to put back when the work ends).
pub fn set(note: Note) -> Note {
    Note::from_u8(NOTE.swap(note as u8, Relaxed))
}

/// [`set`] with the place the work is at (a block position).
pub fn set_at(note: Note, x: i32, y: i32, z: i32) -> Note {
    AT[0].store(x, Relaxed);
    AT[1].store(y, Relaxed);
    AT[2].store(z, Relaxed);
    set(note)
}

/// The last phase said and the last place given.
pub fn get() -> (Note, [i32; 3]) {
    (Note::from_u8(NOTE.load(Relaxed)), [AT[0].load(Relaxed), AT[1].load(Relaxed), AT[2].load(Relaxed)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_phase_and_place_are_read_back_and_the_previous_one_is_returned() {
        let before = set_at(Note::Explosion, 1, -2, 3);
        assert_eq!(get(), (Note::Explosion, [1, -2, 3]));
        assert_eq!(set(before), Note::Explosion);
        assert_eq!(Note::Explosion.name(), "an explosion");
    }
}
