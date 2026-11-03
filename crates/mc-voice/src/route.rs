//! Who hears whom (PLAN section 2.3): the relay's routing of one frame over a snapshot the tick thread publishes. Pure data, no sockets.
//!
//! A listener hears a speaker when it is another connection, the speaker is alive, both are in the same dimension and the listener's head is closer than
//! the [`RangeParams::max_distance`] (the shout tail's end; the mixer of the listener attenuates inside it). A whisper uses the whisper range (no tail).
//! Groups and op mutes come with V4 / V5.

use crate::distance::{RangeParams, WHISPER_RANGE};

/// What the relay knows about one player, from the tick thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The connection number (the key of the voice session).
    pub conn: u32,
    /// The entity's network id: what the listeners see as the speaker.
    pub eid: i32,
    pub dim: i32,
    /// The head, in blocks.
    pub pos: [f32; 3],
    pub alive: bool,
}

/// The players at the end of a tick.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub players: Vec<Place>,
}

impl Snapshot {
    pub fn place(&self, conn: u32) -> Option<&Place> {
        self.players.iter().find(|p| p.conn == conn)
    }
}

/// The ranges a server runs with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ranges {
    pub talk: RangeParams,
    pub whisper: RangeParams,
}

impl Ranges {
    /// Server `voice-range` / `voice-shout-range` (clamped to the allowed bounds) and the fixed whisper range.
    pub fn new(range: f32, shout_range: f32) -> Ranges {
        Ranges { talk: RangeParams::new(range, shout_range), whisper: RangeParams::whisper(WHISPER_RANGE) }
    }
}

/// The connections that hear `speaker` (a frame of `whisper` or normal speech), appended to `out`.
pub fn listeners(snap: &Snapshot, speaker: u32, whisper: bool, ranges: &Ranges, out: &mut Vec<u32>) {
    let Some(s) = snap.place(speaker) else { return };
    if !s.alive {
        return;
    }
    let params = if whisper { &ranges.whisper } else { &ranges.talk };
    for p in &snap.players {
        if p.conn == speaker || p.dim != s.dim {
            continue;
        }
        let d = [p.pos[0] - s.pos[0], p.pos[1] - s.pos[1], p.pos[2] - s.pos[2]];
        if params.audible_sq(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) {
            out.push(p.conn);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(conn: u32, dim: i32, x: f32) -> Place {
        Place { conn, eid: conn as i32 + 100, dim, pos: [x, 64.0, 0.0], alive: true }
    }

    fn heard(snap: &Snapshot, speaker: u32, whisper: bool) -> Vec<u32> {
        let mut v = Vec::new();
        listeners(snap, speaker, whisper, &Ranges::new(48.0, 112.0), &mut v);
        v.sort_unstable();
        v
    }

    #[test]
    fn range_decides_inside_the_shout_tail_and_never_beyond() {
        let snap = Snapshot { players: vec![p(1, 0, 0.0), p(2, 0, 10.0), p(3, 0, 47.0), p(4, 0, 80.0), p(5, 0, 111.0), p(6, 0, 113.0), p(7, 0, -200.0)] };
        // 4 and 5 are in the shout tail (the mixer fades them), 6 and 7 are beyond it
        assert_eq!(heard(&snap, 1, false), [2, 3, 4, 5]);
    }

    #[test]
    fn the_speaker_never_hears_itself_and_the_other_dimension_never_hears() {
        let snap = Snapshot { players: vec![p(1, 0, 0.0), p(2, 0, 1.0), p(3, -1, 1.0), p(4, 1, 0.0)] };
        assert_eq!(heard(&snap, 1, false), [2]);
        assert_eq!(heard(&snap, 3, false), Vec::<u32>::new());
    }

    #[test]
    fn a_dead_speaker_is_not_relayed_but_still_hears() {
        let mut dead = p(2, 0, 3.0);
        dead.alive = false;
        let snap = Snapshot { players: vec![p(1, 0, 0.0), dead] };
        assert_eq!(heard(&snap, 2, false), Vec::<u32>::new());
        assert_eq!(heard(&snap, 1, false), [2], "the dead hear");
    }

    #[test]
    fn a_whisper_reaches_eight_blocks() {
        let snap = Snapshot { players: vec![p(1, 0, 0.0), p(2, 0, 7.9), p(3, 0, 8.0), p(4, 0, 30.0)] };
        assert_eq!(heard(&snap, 1, true), [2]);
        assert_eq!(heard(&snap, 1, false), [2, 3, 4]);
    }

    #[test]
    fn height_counts_in_the_distance() {
        let mut high = p(2, 0, 0.0);
        high.pos[1] = 64.0 + 120.0;
        let snap = Snapshot { players: vec![p(1, 0, 0.0), high] };
        assert!(heard(&snap, 1, false).is_empty());
    }

    #[test]
    fn an_unknown_speaker_and_an_empty_world_are_fine() {
        let snap = Snapshot::default();
        assert!(heard(&snap, 9, false).is_empty());
        let snap = Snapshot { players: vec![p(1, 0, 0.0)] };
        assert!(heard(&snap, 9, false).is_empty());
        assert!(heard(&snap, 1, false).is_empty());
    }

    #[test]
    fn the_server_ranges_move_the_cutoff() {
        let snap = Snapshot { players: vec![p(1, 0, 0.0), p(2, 0, 100.0)] };
        let mut v = Vec::new();
        listeners(&snap, 1, false, &Ranges::new(64.0, 128.0), &mut v);
        assert_eq!(v, [2]);
        v.clear();
        // a shout range below the allowed 96 is 96
        listeners(&snap, 1, false, &Ranges::new(48.0, 40.0), &mut v);
        assert!(v.is_empty());
    }
}
