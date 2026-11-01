//! `MCRS|Chunks` (HZ-2, the "Auto" value of `chunk_send_rate`): client-paced chunk sending. A Rust client lists the channel in its `REGISTER`
//! message; a server whose `chunk-send-rate` is Auto then follows every batch of chunks it sends (one tick's worth) with a small marker, and the
//! client answers with how many sections still wait to be meshed and how fast it has been meshing. The server sends more chunks a tick while the
//! client keeps up and fewer (or none for a moment) when its backlog grows, so a fast machine fills its view quickly and a slow one never
//! builds an unbounded queue. Without the channel (a vanilla client, an older Rust client) or with a fixed rate the server sends the fixed
//! number a tick as before, and not one extra byte.
//!
//! server -> client `[VERSION][1][seq u32][chunks u16]` (a batch was just sent, `seq` counts from 1); client -> server
//! `[VERSION][2][seq u32][backlog u32][throughput u32]` (all batches up to `seq` were received; `backlog` sections wait, `throughput` sections
//! were meshed a second, both as of the client's last frame). All big endian. Anything else is ignored.

use std::collections::VecDeque;

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Chunks";
/// The payload format.
pub const VERSION: u8 = 1;
const KIND_BATCH: u8 = 1;
const KIND_ACK: u8 = 2;
/// A `REGISTER` over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 16 * 1024;

/// The first rate (chunks a tick) of a player.
pub const START_RATE: f32 = 16.0;
/// The most chunks a tick (vanilla's modern ceiling).
pub const MAX_RATE: f32 = 64.0;
/// The least: a slow client is still sent something every tick it is not held.
pub const MIN_RATE: f32 = 2.0;
/// Batches that may wait for their ack before nothing more is sent (a thin link shows up here: its acks come late).
pub const MAX_UNACKED: usize = 8;
/// The rate grows while the client would be done with its backlog (and what is on its way) within this many seconds ...
pub const GROW_BELOW_S: f32 = 0.25;
/// ... shrinks above this ...
pub const SHRINK_ABOVE_S: f32 = 1.0;
/// ... and nothing is sent at all above this (until the estimate has aged below it or an ack lowers it).
pub const HOLD_ABOVE_S: f32 = 2.0;
/// A client's reported throughput below this counts as this much (it is low when it has had little to do; sections a second).
pub const FLOOR_THROUGHPUT: u32 = 200;
/// What a chunk in flight adds to the client's work (visible sections of an average column).
pub const SECTIONS_PER_CHUNK: f32 = 6.0;
/// The raw bytes of a chunk before any batch has been measured.
pub const INITIAL_BYTES_PER_CHUNK: f32 = 60_000.0;
/// A held player is sent one chunk after this many ticks without a batch, so that an answer comes.
pub const PROBE_TICKS: i32 = 20;
/// The most seconds of work an ack can claim (a client reporting more is treated as this much).
pub const MAX_DRAIN_S: f32 = 10.0;
/// A server tick, in seconds.
pub const TICK_S: f32 = 0.05;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// A batch marker: the server sent `chunks` chunks as number `seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    pub seq: u32,
    pub chunks: u16,
}

/// The client's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ack {
    pub seq: u32,
    /// Sections waiting to be meshed.
    pub backlog: u32,
    /// Sections meshed a second lately.
    pub throughput: u32,
}

pub fn encode_batch(b: &Batch) -> Vec<u8> {
    let mut v = vec![VERSION, KIND_BATCH];
    v.extend_from_slice(&b.seq.to_be_bytes());
    v.extend_from_slice(&b.chunks.to_be_bytes());
    v
}

/// The marker of a payload; `None` for another length, VERSION or kind.
pub fn decode_batch(d: &[u8]) -> Option<Batch> {
    match d {
        [VERSION, KIND_BATCH, a, b, c, e, f, g] => Some(Batch { seq: u32::from_be_bytes([*a, *b, *c, *e]), chunks: u16::from_be_bytes([*f, *g]) }),
        _ => None,
    }
}

pub fn encode_ack(a: &Ack) -> Vec<u8> {
    let mut v = vec![VERSION, KIND_ACK];
    v.extend_from_slice(&a.seq.to_be_bytes());
    v.extend_from_slice(&a.backlog.to_be_bytes());
    v.extend_from_slice(&a.throughput.to_be_bytes());
    v
}

/// The ack of a payload; `None` for another length, VERSION or kind.
pub fn decode_ack(d: &[u8]) -> Option<Ack> {
    if d.len() != 14 || d[0] != VERSION || d[1] != KIND_ACK {
        return None;
    }
    let int = |o: usize| u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    Some(Ack { seq: int(2), backlog: int(6), throughput: int(10) })
}

/// One player's send rate, adapted to its acks. Pure state: the server calls [`Pacer::budget`] before choosing the chunks of a tick,
/// [`Pacer::sent`] after sending them and [`Pacer::ack`] when the client answers; `tick` is the server's tick counter.
#[derive(Clone, Debug)]
pub struct Pacer {
    rate: f32,
    seq: u32,
    unacked: VecDeque<Batch>,
    /// The client's estimated seconds of work as of the last ack, and the tick of it (it ages while nothing new comes).
    drain_s: f32,
    drain_tick: i32,
    /// The tick of the last batch.
    sent_tick: i32,
    bytes_per_chunk: f32,
}

impl Default for Pacer {
    fn default() -> Self {
        Self { rate: START_RATE, seq: 0, unacked: VecDeque::new(), drain_s: 0.0, drain_tick: 0, sent_tick: i32::MIN / 2, bytes_per_chunk: INITIAL_BYTES_PER_CHUNK }
    }
}

impl Pacer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The current rate (chunks a tick; fractions are rounded down when sending).
    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// Batches sent and not yet acknowledged.
    pub fn unacked(&self) -> usize {
        self.unacked.len()
    }

    /// The client's estimated seconds of work now (the last ack's, aged by the ticks since).
    pub fn drain_seconds(&self, tick: i32) -> f32 {
        (self.drain_s - (tick - self.drain_tick).max(0) as f32 * TICK_S).max(0.0)
    }

    /// How many chunks may go out this tick: 0 holds back (too many batches unacknowledged, or the client has too much work). `bytes_cap` is
    /// the raw bytes a tick a slow link may be sent (0: none).
    pub fn budget(&self, tick: i32, bytes_cap: usize) -> usize {
        if self.unacked.len() >= MAX_UNACKED {
            return 0;
        }
        // (a held player is still sent one chunk a second: its answer is the fresh estimate that ends the hold)
        if self.drain_seconds(tick) > HOLD_ABOVE_S {
            return usize::from(tick - self.sent_tick >= PROBE_TICKS);
        }
        let mut n = self.rate.floor() as usize;
        if bytes_cap > 0 {
            n = n.min((bytes_cap as f32 / self.bytes_per_chunk) as usize);
        }
        n.max(1)
    }

    /// `chunks` chunks of `raw_bytes` bytes (before compression) were sent: the marker to send after them.
    pub fn sent(&mut self, tick: i32, chunks: usize, raw_bytes: usize) -> Batch {
        self.sent_tick = tick;
        self.seq = self.seq.wrapping_add(1).max(1);
        let b = Batch { seq: self.seq, chunks: chunks.min(u16::MAX as usize) as u16 };
        self.unacked.push_back(b);
        if chunks > 0 && raw_bytes > 0 {
            self.bytes_per_chunk = self.bytes_per_chunk * 0.7 + (raw_bytes as f32 / chunks as f32) * 0.3;
        }
        b
    }

    /// The client received every batch up to `a.seq`. False (nothing changes) when no batch waits for it.
    pub fn ack(&mut self, tick: i32, a: &Ack) -> bool {
        if !self.unacked.iter().any(|b| b.seq == a.seq) {
            return false;
        }
        while let Some(b) = self.unacked.pop_front() {
            if b.seq == a.seq {
                break;
            }
        }
        let on_the_way: f32 = self.unacked.iter().map(|b| b.chunks as f32).sum::<f32>() * SECTIONS_PER_CHUNK;
        let throughput = a.throughput.max(FLOOR_THROUGHPUT) as f32;
        let d = ((a.backlog as f32 + on_the_way) / throughput).min(MAX_DRAIN_S);
        self.drain_s = d;
        self.drain_tick = tick;
        if d < GROW_BELOW_S {
            self.rate = (self.rate + (self.rate * 0.25).max(2.0)).min(MAX_RATE);
        } else if d > SHRINK_ABOVE_S {
            self.rate = (self.rate * 0.7).max(MIN_RATE);
        }
        true
    }
}

/// The client's meter: sections meshed over the last second, from samples of a running total (`now` in seconds, any origin).
#[derive(Clone, Debug, Default)]
pub struct Meter {
    samples: VecDeque<(f64, u64)>,
}

impl Meter {
    /// Sections meshed a second over the last ~1 s, given the total meshed so far at `now`. Call it once a frame.
    pub fn rate(&mut self, now: f64, total: u64) -> u32 {
        self.samples.push_back((now, total));
        while self.samples.len() > 2 && now - self.samples[1].0 >= 1.0 {
            self.samples.pop_front();
        }
        let (t0, n0) = self.samples[0];
        let dt = now - t0;
        if dt < 0.05 {
            return 0;
        }
        (total.saturating_sub(n0) as f64 / dt).round() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_messages_round_trip_and_bad_payloads_are_refused() {
        let b = Batch { seq: 70_000, chunks: 64 };
        assert_eq!(decode_batch(&encode_batch(&b)), Some(b));
        let a = Ack { seq: 70_000, backlog: 12_345, throughput: 999 };
        assert_eq!(decode_ack(&encode_ack(&a)), Some(a));
        assert_eq!(decode_batch(&encode_ack(&a)), None, "a kind mixed up");
        assert_eq!(decode_ack(&encode_batch(&b)), None);
        assert_eq!(decode_batch(&[]), None);
        assert_eq!(decode_ack(&encode_ack(&a)[..13]), None);
        let mut bad = encode_ack(&a);
        bad[0] = 2;
        assert_eq!(decode_ack(&bad), None, "an unknown VERSION");
        let mut bad = encode_batch(&b);
        bad[0] = 0;
        assert_eq!(decode_batch(&bad), None);
    }

    #[test]
    fn register_lists_are_nul_separated() {
        assert!(registers(b"MCRS|Skin\0MCRS|Chunks"));
        assert!(registers(b"MCRS|Chunks"));
        assert!(!registers(b"MCRS|Chunks2"));
        assert!(!registers(b"MCRS|Skin"));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
    }

    fn ack_for(p: &mut Pacer, tick: i32, backlog: u32, throughput: u32) -> bool {
        let seq = p.seq;
        p.ack(tick, &Ack { seq, backlog, throughput })
    }

    #[test]
    fn the_rate_starts_at_16_grows_while_the_backlog_is_small_and_stops_at_the_cap() {
        let mut p = Pacer::new();
        assert_eq!(p.budget(0, 0), 16);
        let mut last = p.rate();
        for t in 0..40 {
            let n = p.budget(t, 0);
            p.sent(t, n, 0);
            assert!(ack_for(&mut p, t, 10, 3000));
            assert!(p.rate() >= last, "never shrinks while the client is idle");
            last = p.rate();
        }
        assert_eq!(p.rate(), MAX_RATE);
        assert_eq!(p.budget(40, 0), 64);
    }

    #[test]
    fn the_rate_shrinks_when_the_backlog_grows_and_a_huge_one_holds_sending() {
        let mut p = Pacer::new();
        p.sent(0, 16, 0);
        // 600 sections at 400 a second: 1.5 s of work -> shrink
        assert!(ack_for(&mut p, 0, 600, 400));
        assert!((p.rate() - 11.2).abs() < 0.01, "{}", p.rate());
        for t in 1..30 {
            p.sent(t, 1, 0);
            ack_for(&mut p, t, 600, 400);
        }
        assert_eq!(p.rate(), MIN_RATE, "bounded below");
        assert!(p.budget(30, 0) >= 1);
        // 4000 sections at 400/s: 10 s of work -> hold; one chunk a second still goes out so that an answer can come
        p.sent(100, 1, 0);
        ack_for(&mut p, 100, 4000, 400);
        assert_eq!(p.budget(100, 0), 0);
        assert_eq!(p.budget(119, 0), 0);
        assert_eq!(p.budget(120, 0), 1, "the probe");
        p.sent(120, 1, 0);
        assert_eq!(p.budget(121, 0), 0);
    }

    #[test]
    fn a_hold_ends_by_itself_as_the_estimate_ages() {
        let mut p = Pacer::new();
        p.sent(0, 1, 0);
        ack_for(&mut p, 0, 100_000, 200); // an absurd 500 s of work, taken as 10 s
        assert_eq!(p.drain_seconds(0), MAX_DRAIN_S);
        assert_eq!(p.budget(10, 0), 0);
        assert!(p.drain_seconds(100) > HOLD_ABOVE_S);
        assert!(p.budget(100, 0) <= 1, "still held (a probe at most)");
        assert!(p.budget(170, 0) >= 2, "8.5 s later it sends at its rate again");
    }

    #[test]
    fn without_acks_the_unacknowledged_limit_stops_sending_and_an_ack_frees_it() {
        let mut p = Pacer::new();
        for t in 0..MAX_UNACKED as i32 {
            assert!(p.budget(t, 0) > 0);
            p.sent(t, 16, 0);
        }
        assert_eq!(p.unacked(), MAX_UNACKED);
        assert_eq!(p.budget(9, 0), 0, "a client that never answers is sent no more");
        assert!(ack_for_seq(&mut p, 3, 10, 3000));
        assert_eq!(p.unacked(), MAX_UNACKED - 3, "a cumulative ack frees the batches up to it");
        assert!(p.budget(10, 0) > 0);
        assert!(!ack_for_seq(&mut p, 3, 10, 3000), "an ack twice");
        assert!(!ack_for_seq(&mut p, 999, 10, 3000), "an ack for a batch never sent");
    }

    fn ack_for_seq(p: &mut Pacer, seq: u32, backlog: u32, throughput: u32) -> bool {
        p.ack(10, &Ack { seq, backlog, throughput })
    }

    #[test]
    fn a_bytes_cap_limits_the_chunks_of_a_tick_by_what_the_chunks_weigh() {
        let mut p = Pacer::new();
        p.rate = 64.0;
        assert_eq!(p.budget(0, 0), 64);
        assert_eq!(p.budget(0, 600_000), 10, "60 kB a chunk at first");
        for t in 0..20 {
            p.sent(t, 4, 4 * 30_000);
            p.unacked.clear();
        }
        let n = p.budget(25, 600_000);
        assert!((18..=21).contains(&n), "30 kB chunks: {n}");
        assert_eq!(p.budget(25, 1), 1, "at least one chunk");
    }

    #[test]
    fn the_meter_reports_sections_a_second_over_the_last_second() {
        let mut m = Meter::default();
        assert_eq!(m.rate(0.0, 0), 0);
        let mut total = 0;
        let mut r = 0;
        for f in 1..=100 {
            total += 10; // 10 a frame at 100 fps = 1000 a second
            r = m.rate(f as f64 * 0.01, total);
        }
        assert!((950..=1050).contains(&r), "{r}");
        // idle for two seconds: the rate falls to 0
        for f in 101..=300 {
            r = m.rate(f as f64 * 0.01, total);
        }
        assert_eq!(r, 0);
    }

    /// A tick-by-tick model of one fill: `chunks` columns to send, a client that meshes `throughput` sections a second and answers a batch
    /// two ticks (100 ms) after it was sent, seeing the sections that arrived by then. Returns (ticks until the last chunk was sent,
    /// ticks until the client had meshed everything, the most sections ever waiting).
    fn fill(auto: Option<Pacer>, fixed: usize, chunks: usize, sections_per_chunk: f64, throughput: f64) -> (i32, i32, f64) {
        let mut p = auto;
        let (mut left, mut backlog, mut peak) = (chunks, 0.0f64, 0.0f64);
        let mut arriving: VecDeque<(i32, f64)> = VecDeque::new();
        let mut acks: VecDeque<(i32, u32)> = VecDeque::new();
        let (mut sent_at, mut done_at) = (0, 0);
        let mut meshed_total = 0.0f64;
        for tick in 0..20_000 {
            // the client's frame work for this tick
            while arriving.front().is_some_and(|a| a.0 <= tick) {
                backlog += arriving.pop_front().unwrap().1;
            }
            let did = backlog.min(throughput * TICK_S as f64);
            backlog -= did;
            meshed_total += did;
            peak = peak.max(backlog);
            let tp = if did > 0.0 { throughput as u32 } else { 0 };
            while acks.front().is_some_and(|a| a.0 <= tick) {
                let (_, seq) = acks.pop_front().unwrap();
                if let Some(p) = p.as_mut() {
                    p.ack(tick, &Ack { seq, backlog: backlog.round() as u32, throughput: tp });
                }
            }
            // the server's tick
            if left > 0 {
                let n = match p.as_ref() {
                    Some(p) => p.budget(tick, 0),
                    None => fixed,
                }
                .min(left);
                if n > 0 {
                    left -= n;
                    arriving.push_back((tick + 1, n as f64 * sections_per_chunk));
                    if let Some(p) = p.as_mut() {
                        let b = p.sent(tick, n, 0);
                        acks.push_back((tick + 2, b.seq));
                    }
                    if left == 0 {
                        sent_at = tick;
                    }
                }
            } else if backlog < 0.5 && arriving.is_empty() {
                done_at = tick;
                break;
            }
        }
        let _ = meshed_total;
        (sent_at, done_at, peak)
    }

    #[test]
    fn a_fast_client_fills_the_view_sooner_than_the_fixed_rate_and_a_slow_one_never_builds_a_huge_queue() {
        // view 12: 625 columns of ~6.6 sections
        let s = |t: i32| t as f64 * TICK_S as f64;
        let (fast_sent, fast_done, fast_peak) = fill(Some(Pacer::new()), 0, 625, 6.6, 6000.0);
        let (fx_sent, fx_done, fx_peak) = fill(None, 12, 625, 6.6, 6000.0);
        eprintln!("fast client (6000 sections/s): auto sent {:.2}s done {:.2}s peak {:.0} | fixed 12: sent {:.2}s done {:.2}s peak {:.0}", s(fast_sent), s(fast_done), fast_peak, s(fx_sent), s(fx_done), fx_peak);
        assert!(fast_sent < fx_sent, "auto sends the view faster than 12 a tick: {fast_sent} vs {fx_sent}");
        assert!(fast_done <= fx_done);
        assert!(s(fast_sent) < 2.0, "view 12 in under 2 s for a fast client: {}", s(fast_sent));

        for slow in [1500.0, 600.0, 300.0] {
            let (sent, done, peak) = fill(Some(Pacer::new()), 0, 625, 6.6, slow);
            let (fsent, fdone, fpeak) = fill(None, 12, 625, 6.6, slow);
            eprintln!("slow client ({slow} sections/s): auto sent {:.2}s done {:.2}s peak {:.0} | fixed 12: sent {:.2}s done {:.2}s peak {:.0}", s(sent), s(done), peak, s(fsent), s(fdone), fpeak);
            // the queue stays near the hold line (2 s of work) plus the batches in flight, however slow the client is
            let bound = slow * (HOLD_ABOVE_S as f64 + 0.5) + 2.0 * MAX_RATE as f64 * 6.6;
            assert!(peak <= bound, "{slow}/s: backlog {peak} over {bound}");
            if slow < 1000.0 {
                // (a client the fixed 12 a tick out-runs: it queues more there)
                assert!(peak < fpeak, "{slow}/s: the fixed rate queues more ({fpeak}) than auto ({peak})");
            }
            // and it is not slower to finish than the fixed rate, within a small margin (the client is the bottleneck either way)
            assert!(done as f64 <= fdone as f64 * 1.1 + 4.0, "{slow}/s: auto done at {done} ticks, fixed at {fdone}");
        }
    }
}
