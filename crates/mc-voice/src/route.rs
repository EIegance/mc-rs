//! Who hears whom (PLAN section 2.3): the relay's routing of one frame over a snapshot the tick thread publishes. Pure data, no sockets.
//!
//! A listener hears a speaker when it is another connection, the speaker is alive, both are in the same dimension and the listener's head is closer than
//! the [`RangeParams::max_distance`] (the shout tail's end; the mixer of the listener attenuates inside it). A whisper uses the whisper range (no tail).
//!
//! **Groups (V4).** Members of one group hear each other at any distance, in the same dimension (or in any when the server allows it): a listener who is
//! also within the proximity range hears the speaker positionally as ever, one who is not gets the frame flagged [`FLAG_GROUP`] (played centred). Whispers
//! stay proximity-only. A speaker or listener in an **isolated** group is heard by, and hears, the members of that group only. Op mutes come with V5.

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
    /// The id of the player's group, 0 for none.
    pub group: u32,
    /// The player's group is an isolated one.
    pub isolated: bool,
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
    /// Group members in different dimensions hear each other (`voice-group-cross-dimension`).
    pub group_cross_dimension: bool,
}

impl Ranges {
    /// [`Ranges::new`] with every range capped at `cap` blocks ([`RangeParams::capped`]).
    pub fn capped(range: f32, shout_range: f32, cap: f32) -> Ranges {
        Ranges { talk: RangeParams::capped(range, shout_range, cap), ..Ranges::new(range, shout_range) }
    }

    /// Server `voice-range` / `voice-shout-range` (clamped to the allowed bounds) and the fixed whisper range.
    pub fn new(range: f32, shout_range: f32) -> Ranges {
        Ranges { talk: RangeParams::new(range, shout_range), whisper: RangeParams::whisper(WHISPER_RANGE), group_cross_dimension: false }
    }
}

/// The connections that hear `speaker` (a frame of `whisper` or normal speech), appended to `out` as `(connection, by group only)`: `true` when the
/// listener hears the speaker only as a group member (the copy gets [`crate::wire::FLAG_GROUP`]).
pub fn listeners(snap: &Snapshot, speaker: u32, whisper: bool, ranges: &Ranges, out: &mut Vec<(u32, bool)>) {
    let Some(s) = snap.place(speaker) else { return };
    if !s.alive {
        return;
    }
    let params = if whisper { &ranges.whisper } else { &ranges.talk };
    for p in &snap.players {
        if p.conn == speaker {
            continue;
        }
        let same_group = s.group != 0 && p.group == s.group;
        // an isolated group is closed in both directions
        if (s.isolated || p.isolated) && !same_group {
            continue;
        }
        let same_dim = p.dim == s.dim;
        if same_dim {
            let d = [p.pos[0] - s.pos[0], p.pos[1] - s.pos[1], p.pos[2] - s.pos[2]];
            if params.audible_sq(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) {
                out.push((p.conn, false));
                continue;
            }
        }
        if !whisper && same_group && (same_dim || ranges.group_cross_dimension) {
            out.push((p.conn, true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(conn: u32, dim: i32, x: f32) -> Place {
        Place { conn, eid: conn as i32 + 100, dim, pos: [x, 64.0, 0.0], alive: true, group: 0, isolated: false }
    }

    /// A player in group `group` (`isolated`: its kind).
    fn g(conn: u32, dim: i32, x: f32, group: u32, isolated: bool) -> Place {
        Place { group, isolated, ..p(conn, dim, x) }
    }

    fn heard(snap: &Snapshot, speaker: u32, whisper: bool) -> Vec<u32> {
        heard_by(snap, speaker, whisper, false).iter().map(|h| h.0).collect()
    }

    /// `(listener, by group only)`, sorted.
    fn heard_by(snap: &Snapshot, speaker: u32, whisper: bool, cross: bool) -> Vec<(u32, bool)> {
        let mut v = Vec::new();
        let ranges = Ranges { group_cross_dimension: cross, ..Ranges::new(48.0, 112.0) };
        listeners(snap, speaker, whisper, &ranges, &mut v);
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
        assert_eq!(v, [(2, false)]);
        v.clear();
        // a shout range below the allowed 96 is 96
        listeners(&snap, 1, false, &Ranges::new(48.0, 40.0), &mut v);
        assert!(v.is_empty());
    }

    #[test]
    fn a_normal_group_is_heard_at_any_distance_and_the_players_near_hear_it_too() {
        // 1 and 2 are in group 7, 2 is far away (500 blocks); 3 is next to 1 and in no group; 4 is next to 2
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, false), g(2, 0, 500.0, 7, false), p(3, 0, 5.0), p(4, 0, 503.0), p(5, 0, 700.0)] };
        assert_eq!(heard_by(&snap, 1, false, false), [(2, true), (3, false)], "the group by group, the neighbour by proximity");
        assert_eq!(heard_by(&snap, 2, false, false), [(1, true), (4, false)]);
        // a group member in proximity range is heard positionally, not as a group voice
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, false), g(2, 0, 10.0, 7, false)] };
        assert_eq!(heard_by(&snap, 1, false, false), [(2, false)]);
        // a different group is nobody special
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, false), g(2, 0, 500.0, 8, false)] };
        assert!(heard_by(&snap, 1, false, false).is_empty());
    }

    #[test]
    fn an_isolated_group_is_not_heard_by_outsiders_and_hears_only_its_own() {
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, true), g(2, 0, 3.0, 7, true), g(3, 0, 600.0, 7, true), p(4, 0, 2.0), g(5, 0, 1.0, 8, false)] };
        // the speaker's neighbours outside the group (4 and 5) hear nothing; the members hear it, the far one by group
        assert_eq!(heard_by(&snap, 1, false, false), [(2, false), (3, true)]);
        // an outsider next to the members is not heard by them
        assert_eq!(heard_by(&snap, 4, false, false), [(5, false)]);
        // and a member of another (normal) group is no exception
        assert!(heard_by(&snap, 5, false, false).iter().all(|h| h.0 == 4));
        // a lone member of an isolated group is heard by nobody
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, true), p(2, 0, 1.0)] };
        assert!(heard_by(&snap, 1, false, false).is_empty());
        assert!(heard_by(&snap, 2, false, false).is_empty(), "and hears nobody outside");
    }

    #[test]
    fn groups_cross_dimensions_only_when_the_server_allows_it() {
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, false), g(2, -1, 0.0, 7, false), p(3, -1, 0.0)] };
        assert!(heard_by(&snap, 1, false, false).is_empty());
        assert_eq!(heard_by(&snap, 1, false, true), [(2, true)], "the neighbour in the other dimension still does not hear");
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, true), g(2, 1, 0.0, 7, true)] };
        assert_eq!(heard_by(&snap, 1, false, true), [(2, true)]);
        assert!(heard_by(&snap, 1, false, false).is_empty());
    }

    #[test]
    fn a_whisper_does_not_reach_the_group_and_stays_inside_an_isolated_group() {
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, false), g(2, 0, 500.0, 7, false), g(3, 0, 7.0, 7, false), p(4, 0, 6.0), p(5, 0, 20.0)] };
        assert_eq!(heard_by(&snap, 1, true, false), [(3, false), (4, false)], "8 blocks: no group voice, no far neighbour");
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, true), g(2, 0, 4.0, 7, true), p(3, 0, 4.0), g(4, 0, 500.0, 7, true)] };
        assert_eq!(heard_by(&snap, 1, true, false), [(2, false)]);
    }

    #[test]
    fn a_dead_group_member_is_not_relayed_by_group_either() {
        let mut dead = g(2, 0, 500.0, 7, false);
        dead.alive = false;
        let snap = Snapshot { players: vec![g(1, 0, 0.0, 7, false), dead] };
        assert!(heard_by(&snap, 2, false, false).is_empty());
        assert_eq!(heard_by(&snap, 1, false, false), [(2, true)], "the dead hear");
    }
}
