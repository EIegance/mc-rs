//! `MCRS|Far` (the "far ring", SRV-RD): chunks past the server's `view-distance`, up to the client's render distance and the server's
//! `max-lod-render-distance`, that the server sends from what the save holds. They are never loaded into the server world, never ticked and
//! never generated; the client keeps them drawn-only. Our client + server only.
//!
//! The chunk data itself travels in ordinary bulk chunk packets (the client replaces a chunk the same way when it enters the real view, and
//! drops one with the vanilla unload packet). This channel only says which chunks are far:
//!
//! - client -> server `[VERSION][1][render distance u8]`: the client's render distance in chunks (sent after login and when it changes). A client
//!   that never sends it is never sent a far chunk.
//! - server -> client `[VERSION][2][n u16][(x i32, z i32) * n]`: the chunks of the bulk packets that follow are far (drawn-only).
//! - server -> client `[VERSION][3][n u16][(x i32, z i32) * n]`: these chunks the client holds have left the real view and stay as far chunks
//!   (the server does not send an unload packet for them).
//!
//! All big endian. Anything else is ignored. The pure rules (which chunks form the ring, the brake that pulls it in while ticks run long) are
//! here too, so they are tested without a server.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Far";
/// The payload format.
pub const VERSION: u8 = 1;
const KIND_DISTANCE: u8 = 1;
const KIND_EXPECT: u8 = 2;
const KIND_DEMOTE: u8 = 3;
/// A `REGISTER` over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 16 * 1024;
/// The most chunks one marker lists (a payload is at most 32767 bytes).
pub const MAX_MARKED: usize = 1024;
/// The largest render distance the channel carries (the client's slider stops at 32).
pub const MAX_DISTANCE: i32 = 80;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The client's render distance message.
pub fn encode_distance(chunks: i32) -> Vec<u8> {
    vec![VERSION, KIND_DISTANCE, chunks.clamp(0, MAX_DISTANCE) as u8]
}

/// The render distance of a payload; `None` for another length, VERSION or kind.
pub fn decode_distance(d: &[u8]) -> Option<i32> {
    match d {
        [VERSION, KIND_DISTANCE, n] => Some((*n as i32).min(MAX_DISTANCE)),
        _ => None,
    }
}

/// What a server -> client marker says about its chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The chunks of the bulk packets that follow are far.
    Expect,
    /// The chunks already held stay as far chunks.
    Demote,
}

fn encode_mark(kind: u8, chunks: &[(i32, i32)]) -> Vec<u8> {
    let n = chunks.len().min(MAX_MARKED);
    let mut v = vec![VERSION, kind];
    v.extend_from_slice(&(n as u16).to_be_bytes());
    for &(x, z) in &chunks[..n] {
        v.extend_from_slice(&x.to_be_bytes());
        v.extend_from_slice(&z.to_be_bytes());
    }
    v
}

/// A marker for at most [`MAX_MARKED`] chunks of `kind`.
pub fn encode(kind: Mark, chunks: &[(i32, i32)]) -> Vec<u8> {
    encode_mark(if kind == Mark::Expect { KIND_EXPECT } else { KIND_DEMOTE }, chunks)
}

/// The kind and chunks of a marker payload; `None` for another length, VERSION or kind.
pub fn decode(d: &[u8]) -> Option<(Mark, Vec<(i32, i32)>)> {
    if d.len() < 4 || d[0] != VERSION {
        return None;
    }
    let kind = match d[1] {
        KIND_EXPECT => Mark::Expect,
        KIND_DEMOTE => Mark::Demote,
        _ => return None,
    };
    let n = u16::from_be_bytes([d[2], d[3]]) as usize;
    if n > MAX_MARKED || d.len() != 4 + n * 8 {
        return None;
    }
    let int = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    Some((kind, (0..n).map(|i| (int(4 + i * 8), int(8 + i * 8))).collect()))
}

/// The farthest ring a player may be sent: the smaller of the server's maximum and the client's render distance (0: none).
pub fn radius(server_max: i32, client: i32) -> i32 {
    server_max.min(client).clamp(0, MAX_DISTANCE)
}

/// Chebyshev distance of chunk (x, z) from the centre.
pub fn distance(center: (i32, i32), x: i32, z: i32) -> i32 {
    (x - center.0).abs().max((z - center.1).abs())
}

/// The offsets from the centre of the chunks of the far ring: those more than `view` and at most `radius` chunks away (the square the real
/// view and the client's window have), nearest first (squared distance, then position). The order does not depend on the centre (adding
/// the centre to both coordinates keeps every comparison), so it is made once per `(view, radius)` and shared: a handful of the latest are
/// kept, since every player's ring uses one of the few radii the brake allows.
pub fn ring_offsets(view: i32, radius: i32) -> std::sync::Arc<[(i32, i32)]> {
    use std::sync::{Arc, Mutex};
    /// The most `(view, radius)` pairs kept (the oldest goes first).
    const KEPT: usize = 12;
    type Kept = ((i32, i32), Arc<[(i32, i32)]>);
    static CACHE: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
    if radius <= view {
        return Arc::from(Vec::new());
    }
    let key = (view, radius);
    if let Some((_, o)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
        return o.clone();
    }
    let made: Arc<[(i32, i32)]> = Arc::from(sorted_offsets(view, radius));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if !cache.iter().any(|(k, _)| *k == key) {
        if cache.len() >= KEPT {
            cache.remove(0);
        }
        cache.push((key, made.clone()));
    }
    made
}

/// [`ring_offsets`] made from scratch.
fn sorted_offsets(view: i32, radius: i32) -> Vec<(i32, i32)> {
    let mut v: Vec<(i64, i32, i32)> = Vec::with_capacity(((2 * radius + 1) * (2 * radius + 1)) as usize);
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            if dx.abs().max(dz.abs()) > view {
                v.push(((dx as i64) * (dx as i64) + (dz as i64) * (dz as i64), dx, dz));
            }
        }
    }
    v.sort_unstable();
    v.into_iter().map(|(_, x, z)| (x, z)).collect()
}

/// The chunks of the far ring round `center`: those more than `view` and at most `radius` chunks away (the square the real view and the
/// client's window have), nearest first (squared distance, then position).
pub fn ring_cells(center: (i32, i32), view: i32, radius: i32) -> Vec<(i32, i32)> {
    ring_offsets(view, radius).iter().map(|&(dx, dz)| (center.0 + dx, center.1 + dz)).collect()
}

/// The ring is pulled in while ticks run long: `level` 0 is the full ring, [`Brake::MAX_LEVEL`] sends no far chunk at all.
#[derive(Clone, Copy, Debug)]
pub struct Brake {
    mean_ms: f32,
    level: i32,
    since: i32,
}

impl Default for Brake {
    fn default() -> Self {
        Self { mean_ms: 0.0, level: 0, since: 0 }
    }
}

impl Brake {
    pub const MAX_LEVEL: i32 = 8;
    /// Ticks (mean over about 20) slower than this pull the ring in ...
    pub const HIGH_MS: f32 = 38.0;
    /// ... and it is let out again only below this ...
    pub const LOW_MS: f32 = 28.0;
    /// ... one step per this many ticks in, ...
    pub const IN_EVERY: i32 = 10;
    /// ... and one step per this many ticks out.
    pub const OUT_EVERY: i32 = 60;

    /// One server tick of `ms` milliseconds of work (not counting the sleep to 50 ms).
    pub fn tick(&mut self, ms: f32) {
        self.mean_ms = if self.mean_ms == 0.0 { ms } else { self.mean_ms * 0.9 + ms * 0.1 };
        self.since += 1;
        if self.mean_ms > Self::HIGH_MS {
            if self.since >= Self::IN_EVERY && self.level < Self::MAX_LEVEL {
                self.level += 1;
                self.since = 0;
            }
        } else if self.mean_ms < Self::LOW_MS && self.since >= Self::OUT_EVERY && self.level > 0 {
            self.level -= 1;
            self.since = 0;
        }
    }

    pub fn level(&self) -> i32 {
        self.level
    }

    pub fn mean_ms(&self) -> f32 {
        self.mean_ms
    }

    /// The farthest chunk a new far chunk may be sent from: `view` when fully braked, `max` when not at all.
    pub fn allowed(&self, view: i32, max: i32) -> i32 {
        if max <= view {
            return max;
        }
        view + (max - view) * (Self::MAX_LEVEL - self.level) / Self::MAX_LEVEL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_messages_round_trip_and_bad_payloads_are_refused() {
        assert_eq!(decode_distance(&encode_distance(24)), Some(24));
        assert_eq!(decode_distance(&encode_distance(500)), Some(MAX_DISTANCE), "clamped");
        assert_eq!(decode_distance(&[VERSION, KIND_DISTANCE]), None);
        assert_eq!(decode_distance(&[2, KIND_DISTANCE, 5]), None, "an unknown VERSION");
        let chunks = vec![(1, -2), (i32::MIN, i32::MAX), (0, 0)];
        assert_eq!(decode(&encode(Mark::Expect, &chunks)), Some((Mark::Expect, chunks.clone())));
        assert_eq!(decode(&encode(Mark::Demote, &chunks)), Some((Mark::Demote, chunks.clone())));
        assert_eq!(decode(&encode(Mark::Demote, &[])), Some((Mark::Demote, vec![])));
        let mut bad = encode(Mark::Expect, &chunks);
        bad.pop();
        assert_eq!(decode(&bad), None, "a short payload");
        bad = encode(Mark::Expect, &chunks);
        bad[1] = 9;
        assert_eq!(decode(&bad), None, "an unknown kind");
        assert_eq!(decode(&encode_distance(3)), None, "a distance message is not a marker");
        assert_eq!(decode(&[]), None);
        let many: Vec<(i32, i32)> = (0..MAX_MARKED as i32 + 50).map(|i| (i, i)).collect();
        assert_eq!(decode(&encode(Mark::Expect, &many)).unwrap().1.len(), MAX_MARKED, "a marker lists at most MAX_MARKED");
    }

    #[test]
    fn register_lists_are_nul_separated() {
        assert!(registers(b"MCRS|Skin\0MCRS|Far"));
        assert!(!registers(b"MCRS|Far2"));
        assert!(!registers(b"MCRS|Chunks"));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
    }

    #[test]
    fn the_radius_is_the_smaller_of_the_server_maximum_and_the_client() {
        assert_eq!(radius(40, 24), 24);
        assert_eq!(radius(20, 32), 20);
        assert_eq!(radius(0, 32), 0, "0 = off");
        assert_eq!(radius(40, 0), 0, "a client that did not say");
        assert_eq!(radius(500, 500), MAX_DISTANCE);
    }

    #[test]
    fn the_ring_is_the_square_shell_past_the_view_nearest_first() {
        assert!(ring_cells((0, 0), 10, 10).is_empty());
        assert!(ring_cells((0, 0), 10, 5).is_empty(), "a radius inside the view");
        let ring = ring_cells((100, -50), 3, 5);
        assert_eq!(ring.len(), 11 * 11 - 7 * 7);
        assert!(ring.iter().all(|&(x, z)| (4..=5).contains(&distance((100, -50), x, z))));
        let d2 = |&(x, z): &(i32, i32)| (x - 100).pow(2) + (z + 50).pow(2);
        assert!(ring.windows(2).all(|w| d2(&w[0]) <= d2(&w[1])), "nearest first");
        let mut sorted = ring.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ring.len(), "no chunk twice");
    }

    #[test]
    fn the_cached_offsets_give_the_ring_the_old_way_for_any_centre() {
        // the ring as it was made before the offsets were shared: the cells sorted by (squared distance, x, z)
        fn old(center: (i32, i32), view: i32, radius: i32) -> Vec<(i32, i32)> {
            if radius <= view {
                return Vec::new();
            }
            let mut v: Vec<(i64, i32, i32)> = Vec::new();
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dz.abs()) > view {
                        v.push(((dx as i64) * (dx as i64) + (dz as i64) * (dz as i64), center.0 + dx, center.1 + dz));
                    }
                }
            }
            v.sort_unstable();
            v.into_iter().map(|(_, x, z)| (x, z)).collect()
        }
        let centres = [(0, 0), (100, -50), (-1, 1), (1_000_000, -1_000_000), (-37, 12_345)];
        // (more radii than the cache keeps, and the same pair twice: a hit, then a miss after the eviction)
        for round in 0..2 {
            for &(view, radius) in &[(3, 5), (10, 80), (2, 2), (10, 3), (0, 1), (4, 40), (10, 24), (6, 17), (1, 9), (8, 33), (5, 11), (9, 20), (7, 14), (3, 5)] {
                for &c in &centres {
                    assert_eq!(ring_cells(c, view, radius), old(c, view, radius), "round {round}, view {view}, radius {radius}, centre {c:?}");
                }
            }
        }
        assert!(ring_offsets(10, 10).is_empty());
        assert_eq!(ring_offsets(3, 5).len(), 11 * 11 - 7 * 7);
    }

    #[test]
    fn the_brake_pulls_the_ring_in_under_load_and_lets_it_out_slowly() {
        let mut b = Brake::default();
        assert_eq!(b.allowed(10, 30), 30, "no load: the full ring");
        for _ in 0..200 {
            b.tick(20.0);
        }
        assert_eq!(b.level(), 0, "a healthy tick never brakes");
        for _ in 0..25 {
            b.tick(60.0);
        }
        assert!(b.level() >= 2, "slow ticks pull the ring in ({})", b.level());
        let l = b.level();
        assert!(b.allowed(10, 30) < 30 && b.allowed(10, 30) >= 10);
        for _ in 0..400 {
            b.tick(60.0);
        }
        assert_eq!(b.level(), Brake::MAX_LEVEL);
        assert_eq!(b.allowed(10, 30), 10, "fully braked: nothing past the view");
        assert!(l <= Brake::MAX_LEVEL);
        // load ends: out one step every OUT_EVERY ticks, not at once
        for _ in 0..40 {
            b.tick(10.0);
        }
        assert!(b.level() >= Brake::MAX_LEVEL - 1, "the mean is still high or the first step is not due");
        for _ in 0..2000 {
            b.tick(10.0);
        }
        assert_eq!(b.level(), 0, "all the way out after a while");
        assert_eq!(b.allowed(10, 10), 10);
        assert_eq!(b.allowed(10, 0), 0);
    }
}
