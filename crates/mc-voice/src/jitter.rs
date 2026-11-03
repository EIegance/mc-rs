//! The jitter buffer of ONE speaker (PLAN section 3): packets arrive late, out of order, twice or not at all; the buffer hands the decoder one
//! decision per 20 ms tick - play the packet, recover a lost frame from the next packet's FEC data, conceal it, or stay silent.
//!
//! - **Ordered**: packets are keyed by an extended sequence number (the `u32` wire value wraps).
//! - **Adaptive target** of 40 to 120 ms: the 95th percentile of the arrival delay (over the last 100 packets, against the fastest transit seen)
//!   plus one frame. It rises at once and falls one frame per 50 packets.
//! - **A gap** of one frame is recovered from the in-band FEC of the following packet, a longer one is concealed frame by frame (a gap of more than
//!   5 frames is skipped).
//! - **An empty buffer** conceals up to two frames without moving the play position (the late packet then plays when it arrives, the buffer is
//!   deeper by the stall), then rebuffers: it waits for the target again; 400 ms without any packet ends the talk spurt (`Idle`).
//! - **Resync**: more than 300 ms of audio queued (a burst after a stall, a faster sender clock) drops the oldest down to the target.
//! - The sender's last frame of a talk spurt carries [`FLAG_END`]: the buffer goes `Idle` right after playing it.
//!
//! The buffer holds no audio decoder: it is driven by the caller's clock (`now_ms`, any monotonic millisecond clock) and is unit-tested with
//! hand-made arrival times.

use std::collections::{BTreeMap, VecDeque};

pub const FRAME_MS: u64 = 20;
/// The last frame of a talk spurt.
pub const FLAG_END: u8 = 1;

pub const MIN_TARGET_FRAMES: u32 = 2;
pub const MAX_TARGET_FRAMES: u32 = 6;
const INITIAL_TARGET_FRAMES: u32 = 3;
/// More than this many frames queued ahead of the play position is a burst: resync.
const RESYNC_FRAMES: u64 = 15;
/// A gap longer than this many frames is skipped instead of concealed.
const MAX_CONCEAL_GAP: u64 = 5;
/// Frames concealed on an empty buffer before rebuffering.
const MAX_UNDERRUN_PLC: u32 = 2;
/// No packet for this long ends the talk spurt.
const IDLE_TIMEOUT_MS: u64 = 400;
/// Delay samples kept for the percentile, and the transits kept for the baseline.
const DELAY_WINDOW: usize = 100;
const TRANSIT_WINDOW: usize = 200;
/// A sequence number this far ahead (frames) of the play position starts a new spurt.
const NEW_SPURT_AHEAD: u64 = 150;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub seq: u32,
    pub flags: u8,
    pub data: Vec<u8>,
}

/// What the decoder does for this tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Decode this packet.
    Play(Vec<u8>),
    /// The frame is lost; recover it from the FEC data of this (the following) packet, which plays on the next tick.
    Recover(Vec<u8>),
    /// The frame is lost and nothing follows: packet loss concealment.
    Conceal,
    /// Nothing to play (no speaker, or filling the buffer).
    Silence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JitterStats {
    pub received: u64,
    pub late: u64,
    pub duplicates: u64,
    /// Frames recovered from FEC / concealed (gap or empty buffer).
    pub fec: u64,
    pub plc: u64,
    pub underruns: u64,
    pub resyncs: u64,
    pub spurts: u64,
    /// Frames played from packets.
    pub played: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Buffering,
    Playing,
}

pub struct JitterBuffer {
    state: State,
    queue: BTreeMap<u64, Packet>,
    /// The extended sequence number of the frame to play next.
    next: u64,
    target_frames: u32,
    shrink_votes: u32,
    delays: VecDeque<f32>,
    transits: VecDeque<f64>,
    since_update: u32,
    last_arrival_ms: u64,
    buffering_since_ms: u64,
    underrun_plc: u32,
    pub stats: JitterStats,
    /// The wire sequence number of the last frame handed out as `Play` or `Recover` (for latency measurements).
    pub last_seq: u32,
}

impl Default for JitterBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl JitterBuffer {
    pub fn new() -> Self {
        JitterBuffer {
            state: State::Idle,
            queue: BTreeMap::new(),
            next: 1 << 32,
            target_frames: INITIAL_TARGET_FRAMES,
            shrink_votes: 0,
            delays: VecDeque::new(),
            transits: VecDeque::new(),
            since_update: 0,
            last_arrival_ms: 0,
            buffering_since_ms: 0,
            underrun_plc: 0,
            stats: JitterStats::default(),
            last_seq: 0,
        }
    }

    /// The speaker is talking (a talk spurt is in progress, even while the buffer fills).
    pub fn is_active(&self) -> bool {
        self.state != State::Idle
    }

    pub fn target_ms(&self) -> u64 {
        self.target_frames as u64 * FRAME_MS
    }

    /// Milliseconds of audio waiting in the buffer.
    pub fn buffered_ms(&self) -> u64 {
        self.queue.len() as u64 * FRAME_MS
    }

    fn extend(&self, seq: u32) -> u64 {
        let d = seq.wrapping_sub(self.next as u32) as i32 as i64;
        (self.next as i64 + d).max(0) as u64
    }

    fn start_spurt(&mut self, ext: u64, now_ms: u64) {
        self.queue.clear();
        self.next = ext;
        self.state = State::Buffering;
        self.buffering_since_ms = now_ms;
        self.underrun_plc = 0;
        self.delays.clear();
        self.transits.clear();
        self.since_update = 0;
        self.stats.spurts += 1;
    }

    /// A packet arrived at `now_ms`.
    pub fn push(&mut self, p: Packet, now_ms: u64) {
        self.stats.received += 1;
        self.last_arrival_ms = now_ms;
        if self.state == State::Idle {
            // a new talk spurt: the sequence number is taken as it is (the high word keeps room below it for reordering)
            let ext = (1u64 << 32) + p.seq as u64;
            self.start_spurt(ext, now_ms);
        }
        let ext = self.extend(p.seq);
        match self.state {
            State::Playing => {
                if ext < self.next {
                    self.stats.late += 1;
                    return;
                }
                if ext >= self.next + NEW_SPURT_AHEAD {
                    // the sender went far ahead (a silence the DTX / gate hid): a new spurt
                    self.start_spurt(ext, now_ms);
                }
            }
            State::Buffering => {
                if ext + 50 < self.next {
                    // far in the past: the sender restarted
                    self.start_spurt(ext, now_ms);
                } else if ext >= self.next + NEW_SPURT_AHEAD {
                    self.start_spurt(ext, now_ms);
                }
            }
            State::Idle => {}
        }
        if self.queue.contains_key(&ext) {
            self.stats.duplicates += 1;
            return;
        }
        self.observe(ext, now_ms);
        self.queue.insert(ext, p);
    }

    /// The delay estimate: how much later than the fastest packet this one came.
    fn observe(&mut self, ext: u64, now_ms: u64) {
        let transit = now_ms as f64 - ext as f64 * FRAME_MS as f64;
        self.transits.push_back(transit);
        if self.transits.len() > TRANSIT_WINDOW {
            self.transits.pop_front();
        }
        let base = self.transits.iter().cloned().fold(f64::MAX, f64::min);
        self.delays.push_back((transit - base) as f32);
        if self.delays.len() > DELAY_WINDOW {
            self.delays.pop_front();
        }
        self.since_update += 1;
        if self.since_update >= 10 && self.delays.len() >= 20 {
            self.since_update = 0;
            let mut v: Vec<f32> = self.delays.iter().cloned().collect();
            v.sort_by(|a, b| a.total_cmp(b));
            let p95 = v[((v.len() as f32 * 0.95).ceil() as usize).clamp(1, v.len()) - 1];
            let want = (((p95 + FRAME_MS as f32) / FRAME_MS as f32).ceil() as u32).clamp(MIN_TARGET_FRAMES, MAX_TARGET_FRAMES);
            if want >= self.target_frames {
                self.target_frames = want;
                self.shrink_votes = 0;
            } else {
                self.shrink_votes += 1;
                if self.shrink_votes >= 5 {
                    self.target_frames -= 1;
                    self.shrink_votes = 0;
                }
            }
        }
    }

    /// A burst (more than 300 ms queued ahead of the play position): drop the oldest down to the target.
    fn trim(&mut self) {
        if let Some((&last, _)) = self.queue.last_key_value() {
            if last >= self.next && last - self.next >= RESYNC_FRAMES {
                let keep_from = (last + 1).saturating_sub(self.target_frames as u64);
                self.queue.retain(|&k, _| k >= keep_from);
                self.next = keep_from;
                self.stats.resyncs += 1;
            }
        }
    }

    /// Frames in the queue that follow each other from the oldest one.
    fn contiguous(&self) -> u32 {
        let mut n = 0;
        let mut expect = match self.queue.keys().next() {
            Some(&k) => k,
            None => return 0,
        };
        for &k in self.queue.keys() {
            if k != expect {
                break;
            }
            n += 1;
            expect += 1;
        }
        n
    }

    /// The decision for the tick at `now_ms` (call once per 20 ms).
    pub fn pop(&mut self, now_ms: u64) -> Next {
        if self.state == State::Buffering {
            let ready = self.contiguous() >= self.target_frames
                || self.queue.values().any(|p| p.flags & FLAG_END != 0)
                || (!self.queue.is_empty() && now_ms.saturating_sub(self.buffering_since_ms) >= self.target_ms() + FRAME_MS);
            if ready {
                // play from the oldest packet there is (the ones before it never came)
                if let Some((&first, _)) = self.queue.first_key_value() {
                    self.next = first;
                }
                self.state = State::Playing;
                self.underrun_plc = 0;
            } else {
                if self.queue.is_empty() && now_ms.saturating_sub(self.last_arrival_ms) >= IDLE_TIMEOUT_MS {
                    self.state = State::Idle;
                }
                return Next::Silence;
            }
        }
        if self.state != State::Playing {
            return Next::Silence;
        }
        self.trim();
        let next = self.next;
        if let Some(p) = self.queue.remove(&next) {
            self.last_seq = p.seq;
            self.next += 1;
            self.underrun_plc = 0;
            self.stats.played += 1;
            if p.flags & FLAG_END != 0 {
                self.state = State::Idle;
                self.queue.clear();
            }
            return Next::Play(p.data);
        }
        // the frame at `next` is missing
        if let Some((&first, _)) = self.queue.first_key_value() {
            // later packets are here: a gap
            let gap = first - next;
            if gap > MAX_CONCEAL_GAP {
                self.next = first - 1;
                return self.recover(first);
            }
            if gap == 1 {
                return self.recover(first);
            }
            self.next += 1;
            self.stats.plc += 1;
            return Next::Conceal;
        }
        // an empty buffer
        if self.underrun_plc == 0 {
            self.stats.underruns += 1;
        }
        if self.underrun_plc < MAX_UNDERRUN_PLC {
            self.underrun_plc += 1;
            self.stats.plc += 1;
            return Next::Conceal;
        }
        if now_ms.saturating_sub(self.last_arrival_ms) >= IDLE_TIMEOUT_MS {
            self.state = State::Idle;
        } else {
            self.state = State::Buffering;
            self.buffering_since_ms = now_ms;
        }
        Next::Silence
    }

    /// Recovers the frame at `next` from the packet `following` (still queued; it plays on the next tick).
    fn recover(&mut self, following: u64) -> Next {
        let data = self.queue.get(&following).map(|p| p.data.clone()).unwrap_or_default();
        self.last_seq = (self.next as u32).wrapping_add(0);
        self.next += 1;
        self.stats.fec += 1;
        Next::Recover(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(seq: u32) -> Packet {
        Packet { seq, flags: 0, data: vec![seq as u8] }
    }

    fn last(seq: u32) -> Packet {
        Packet { seq, flags: FLAG_END, data: vec![seq as u8] }
    }

    /// Drives a buffer: packets `(arrival ms, packet)`, ticks every 20 ms from `t0`; returns the decisions.
    fn run(arrivals: &[(u64, Packet)], t0: u64, ticks: u64) -> (Vec<Next>, JitterBuffer) {
        let mut jb = JitterBuffer::new();
        let mut out = Vec::new();
        let mut a = arrivals.to_vec();
        a.sort_by_key(|(t, _)| *t);
        let mut i = 0;
        for k in 0..ticks {
            let now = t0 + k * 20;
            while i < a.len() && a[i].0 <= now {
                jb.push(a[i].1.clone(), a[i].0);
                i += 1;
            }
            out.push(jb.pop(now));
        }
        (out, jb)
    }

    fn played(out: &[Next]) -> Vec<u8> {
        out.iter().filter_map(|n| if let Next::Play(d) = n { Some(d[0]) } else { None }).collect()
    }

    fn on_time(n: u32, first: u32) -> Vec<(u64, Packet)> {
        (0..n).map(|i| (i as u64 * 20, pkt(first + i))).collect()
    }

    #[test]
    fn a_clean_stream_plays_in_order_after_the_initial_fill() {
        let (out, jb) = run(&on_time(20, 100), 0, 24);
        // the first one plays once 3 frames (60 ms) are in
        assert_eq!(&out[..3], &[Next::Silence, Next::Silence, Next::Play(vec![100])]);
        assert_eq!(played(&out), (100u32..120).map(|v| v as u8).collect::<Vec<_>>());
        // (the two concealed frames are the empty-buffer rule after the last packet)
        assert_eq!((jb.stats.late, jb.stats.fec, jb.stats.duplicates), (0, 0, 0));
        assert!(jb.stats.plc <= 2);
    }

    #[test]
    fn packets_out_of_order_inside_the_buffer_play_in_order() {
        let mut a = on_time(12, 0);
        // 4 and 5 swap, 8 comes 30 ms late (still before its tick)
        a[4].0 = 100;
        a[5].0 = 80;
        a[8].0 += 30;
        let (out, jb) = run(&a, 0, 16);
        assert_eq!(played(&out), (0..12).collect::<Vec<u8>>());
        assert_eq!(jb.stats.late, 0);
    }

    #[test]
    fn duplicates_are_dropped() {
        let mut a = on_time(10, 0);
        a.push((50, pkt(2)));
        a.push((90, pkt(4)));
        let (out, jb) = run(&a, 0, 14);
        assert_eq!(played(&out), (0..10).collect::<Vec<u8>>());
        assert_eq!(jb.stats.duplicates, 2);
    }

    #[test]
    fn a_single_lost_packet_is_recovered_from_the_next_ones_fec() {
        let mut a = on_time(12, 0);
        a.remove(5);
        let (out, jb) = run(&a, 0, 16);
        // 0..5 play, then Recover(data of 6), then 6 plays
        let at = out.iter().position(|n| matches!(n, Next::Recover(_))).expect("a recovery");
        assert_eq!(out[at], Next::Recover(vec![6]));
        assert_eq!(out[at + 1], Next::Play(vec![6]));
        assert_eq!(out[at - 1], Next::Play(vec![4]));
        assert_eq!(jb.stats.fec, 1);
        assert!(jb.stats.plc <= 2, "only the tail after the last packet: {:?}", jb.stats);
    }

    #[test]
    fn a_burst_of_losses_is_concealed_then_recovered() {
        let mut a = on_time(16, 0);
        a.retain(|(_, p)| !(5..=7).contains(&p.seq));
        let (out, jb) = run(&a, 0, 20);
        let kinds: Vec<&str> = out
            .iter()
            .map(|n| match n {
                Next::Play(_) => "P",
                Next::Recover(_) => "R",
                Next::Conceal => "C",
                Next::Silence => "S",
            })
            .collect();
        let s = kinds.join("");
        // 0..4, then the lost 5, 6 concealed (the first on an empty buffer), 7 recovered from 8, then 8.. play
        assert!(s.contains("PPPPPC") && s.contains("RP"), "{s}");
        assert_eq!(jb.stats.fec, 1);
        assert!((2..=5).contains(&jb.stats.plc), "{:?}", jb.stats);
        let p = played(&out);
        assert_eq!(p, [0u8, 1, 2, 3, 4, 8, 9, 10, 11, 12, 13, 14, 15]);
    }

    #[test]
    fn a_long_gap_is_skipped_not_concealed_forever() {
        let mut a = on_time(30, 0);
        a.retain(|(_, p)| !(5..=17).contains(&p.seq));
        let (out, jb) = run(&a, 0, 36);
        // at most 5 frames concealed worth of waiting: the play position jumps to just before the next packet
        assert!(jb.stats.plc <= 5, "{}", jb.stats.plc);
        assert_eq!(*played(&out).last().unwrap(), 29);
    }

    #[test]
    fn a_late_packet_after_its_tick_is_dropped_and_counted() {
        let mut a = on_time(14, 0);
        // packet 6 arrives 200 ms late, after the buffer concealed over its slot
        a[6].0 += 200;
        let (out, jb) = run(&a, 0, 20);
        assert_eq!(jb.stats.late, 1);
        assert!(!played(&out).contains(&6));
        assert!(played(&out).contains(&7) && played(&out).contains(&13));
    }

    #[test]
    fn an_empty_buffer_conceals_two_frames_then_rebuffers_and_plays_on() {
        // packets 0..8 on time, then a stall of 300 ms, then 8.. arrive
        let mut a: Vec<(u64, Packet)> = on_time(8, 0);
        a.extend((8..20).map(|i| (160 + 300 + (i as u64 - 8) * 20, pkt(i))));
        let (out, jb) = run(&a, 0, 35);
        assert_eq!(jb.stats.underruns, 1);
        assert_eq!(jb.stats.plc, 2);
        // every packet from 8 on still plays (the position did not move during the stall)
        let p = played(&out);
        assert_eq!(p, (0..20).collect::<Vec<u8>>());
    }

    #[test]
    fn the_end_flag_returns_to_idle_and_a_new_spurt_starts_clean() {
        let mut a: Vec<(u64, Packet)> = (0..6).map(|i| (i as u64 * 20, if i == 5 { last(i) } else { pkt(i) })).collect();
        // a second spurt much later (sequence numbers continue)
        a.extend((6..14).map(|i| (2000 + (i as u64 - 6) * 20, pkt(i))));
        let (out, jb) = run(&a, 0, 140);
        assert_eq!(jb.stats.spurts, 2);
        assert_eq!(played(&out), (0..14).collect::<Vec<u8>>());
        // between the spurts there is nothing but silence
        assert!(out[12..90].iter().all(|n| *n == Next::Silence), "no concealment after an END");
    }

    #[test]
    fn without_an_end_flag_the_spurt_ends_after_the_idle_timeout() {
        let a = on_time(6, 0);
        let (out, jb) = run(&a, 0, 60);
        assert!(!jb.is_active());
        // after the last packet plays: at most two concealed frames (the empty-buffer rule), then silence
        let tail: Vec<&Next> = out[10..].iter().collect();
        assert!(tail.iter().filter(|n| ***n == Next::Conceal).count() <= 2);
        assert_eq!(jb.stats.plc, 2);
    }

    #[test]
    fn a_burst_after_a_stall_is_trimmed_to_the_target() {
        // 5 packets on time, then nothing for 700 ms, then 35 packets at once
        let mut a = on_time(5, 0);
        a.extend((5..40).map(|i| (800u64, pkt(i))));
        let (out, jb) = run(&a, 0, 70);
        assert!(jb.stats.resyncs >= 1 || jb.stats.late > 0 || played(&out).len() < 40, "{:?}", jb.stats);
        // the last packet plays within about target + 1 frames of the burst, not 35 frames later
        let burst_tick = 40; // 800 ms
        let at = out.iter().position(|n| *n == Next::Play(vec![39])).expect("the last packet plays");
        assert!(at < burst_tick + 12, "played at tick {at}");
    }

    #[test]
    fn the_sequence_number_wraps_around_u32() {
        let a: Vec<(u64, Packet)> = (0..10).map(|i| (i as u64 * 20, pkt(u32::MAX - 4 + i))).collect();
        let (out, jb) = run(&a, 0, 14);
        assert_eq!(played(&out), (0..10).map(|i| (u32::MAX - 4 + i) as u8).collect::<Vec<u8>>());
        assert_eq!(jb.stats.late, 0);
    }

    #[test]
    fn the_target_grows_with_jitter_and_shrinks_slowly_when_it_calms_down() {
        let mut jb = JitterBuffer::new();
        let mut rng = 12345u32;
        let mut next_rand = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng
        };
        // 300 packets with up to 100 ms of extra delay
        for i in 0..300u32 {
            let jitter = (next_rand() % 100) as u64;
            jb.push(pkt(i), i as u64 * 20 + jitter);
        }
        assert!(jb.target_ms() >= 100, "{}", jb.target_ms());
        // then a quiet network: it comes down, one frame at a time, but not at once
        for i in 300..320u32 {
            jb.push(pkt(i), i as u64 * 20);
        }
        assert!(jb.target_ms() >= 100, "still cautious after 20 calm packets: {}", jb.target_ms());
        for i in 320..900u32 {
            jb.push(pkt(i), i as u64 * 20);
        }
        assert!(jb.target_ms() <= 60, "{}", jb.target_ms());
        assert!(jb.target_ms() >= 40);
    }
}
