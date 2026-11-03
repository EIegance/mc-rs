//! A seeded network simulator for the tests and the `voice_loopback` harness: a one-way link with a base delay, uniform jitter, independent
//! loss and Gilbert-Elliott burst loss, reordering, duplication and a bandwidth cap. The same seed always gives the same delivery.

use std::collections::BinaryHeap;
use std::cmp::Reverse;

/// The two-state burst loss model: a good state with little loss and a bad state with a lot; `p_gb` / `p_bg` are the per-packet chances to
/// switch good -> bad / bad -> good.
#[derive(Clone, Copy, Debug)]
pub struct GilbertElliott {
    pub p_gb: f32,
    pub p_bg: f32,
    pub loss_good: f32,
    pub loss_bad: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct NetConfig {
    /// The one-way delay every packet has (ms).
    pub base_ms: f32,
    /// Extra delay, uniform in `0..jitter_ms`.
    pub jitter_ms: f32,
    /// Independent loss, 0 to 1.
    pub loss: f32,
    pub burst: Option<GilbertElliott>,
    /// The chance a packet is held back by `reorder_ms` more (so a later one overtakes it).
    pub reorder: f32,
    pub reorder_ms: f32,
    /// The chance a packet is delivered twice (the copy 0 to 20 ms later).
    pub duplicate: f32,
    /// A bottleneck in bytes per second; packets queue behind each other, and are dropped when the queue holds more than `queue_ms` of data.
    pub bandwidth: Option<f32>,
    pub queue_ms: f32,
}

impl Default for NetConfig {
    fn default() -> Self {
        NetConfig { base_ms: 30.0, jitter_ms: 0.0, loss: 0.0, burst: None, reorder: 0.0, reorder_ms: 60.0, duplicate: 0.0, bandwidth: None, queue_ms: 200.0 }
    }
}

impl NetConfig {
    /// The sweep of the loopback harness: independent loss of `percent` per cent, 20 ms of jitter, a little reordering.
    pub fn lossy(percent: f32) -> Self {
        NetConfig { jitter_ms: 20.0, loss: percent / 100.0, reorder: 0.02, ..NetConfig::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetStats {
    pub sent: u64,
    pub lost: u64,
    pub duplicated: u64,
    pub delivered: u64,
}

pub struct NetSim<T> {
    cfg: NetConfig,
    rng: u64,
    bad: bool,
    link_free_us: u64,
    seq: u64,
    pending: BinaryHeap<Reverse<(u64, u64)>>,
    items: std::collections::HashMap<u64, T>,
    pub stats: NetStats,
}

impl<T: Clone> NetSim<T> {
    pub fn new(cfg: NetConfig, seed: u64) -> Self {
        NetSim { cfg, rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, bad: false, link_free_us: 0, seq: 0, pending: BinaryHeap::new(), items: Default::default(), stats: NetStats::default() }
    }

    /// xorshift64*: uniform in `[0, 1)`.
    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let v = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Sends `item` of `bytes` bytes at `now_ms`.
    pub fn send(&mut self, now_ms: f64, bytes: usize, item: T) {
        self.stats.sent += 1;
        // loss
        let mut lost = self.rand() < self.cfg.loss;
        if let Some(b) = self.cfg.burst {
            let flip = if self.bad { b.p_bg } else { b.p_gb };
            if self.rand() < flip {
                self.bad = !self.bad;
            }
            let p = if self.bad { b.loss_bad } else { b.loss_good };
            lost |= self.rand() < p;
        }
        let now_us = (now_ms * 1000.0) as u64;
        // the bottleneck
        let mut depart_us = now_us;
        if let Some(bw) = self.cfg.bandwidth {
            let start = self.link_free_us.max(now_us);
            if (start - now_us) as f32 / 1000.0 > self.cfg.queue_ms {
                lost = true;
            } else {
                let tx = (bytes as f32 / bw * 1.0e6) as u64;
                self.link_free_us = start + tx;
                depart_us = start + tx;
            }
        }
        if lost {
            self.stats.lost += 1;
            return;
        }
        let mut delay_ms = self.cfg.base_ms + self.rand() * self.cfg.jitter_ms;
        if self.rand() < self.cfg.reorder {
            delay_ms += self.cfg.reorder_ms;
        }
        let arrive = depart_us + (delay_ms * 1000.0) as u64;
        let dup = self.rand() < self.cfg.duplicate;
        let dup_extra = (self.rand() * 20_000.0) as u64;
        if dup {
            self.stats.duplicated += 1;
            self.enqueue(arrive + dup_extra, item.clone());
        }
        self.enqueue(arrive, item);
    }

    fn enqueue(&mut self, arrive_us: u64, item: T) {
        self.seq += 1;
        self.items.insert(self.seq, item);
        self.pending.push(Reverse((arrive_us, self.seq)));
    }

    /// Everything that has arrived by `now_ms`, in arrival order, with the arrival time in ms.
    pub fn recv(&mut self, now_ms: f64) -> Vec<(f64, T)> {
        let now_us = (now_ms * 1000.0) as u64;
        let mut out = Vec::new();
        while let Some(&Reverse((t, id))) = self.pending.peek() {
            if t > now_us {
                break;
            }
            self.pending.pop();
            if let Some(item) = self.items.remove(&id) {
                self.stats.delivered += 1;
                out.push((t as f64 / 1000.0, item));
            }
        }
        out
    }

    /// Packets still on the wire.
    pub fn in_flight(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cfg: NetConfig, seed: u64, n: u32) -> (Vec<(f64, u32)>, NetStats) {
        let mut sim = NetSim::new(cfg, seed);
        let mut got = Vec::new();
        for i in 0..n {
            sim.send(i as f64 * 20.0, 100, i);
            got.extend(sim.recv(i as f64 * 20.0));
        }
        got.extend(sim.recv(1.0e9));
        (got, sim.stats)
    }

    #[test]
    fn a_clean_link_delivers_everything_in_order_after_the_base_delay() {
        let (got, st) = run(NetConfig { base_ms: 40.0, ..NetConfig::default() }, 1, 100);
        assert_eq!(got.len(), 100);
        assert!(got.windows(2).all(|w| w[0].1 + 1 == w[1].1));
        assert!((got[10].0 - (200.0 + 40.0)).abs() < 0.01);
        assert_eq!((st.lost, st.duplicated), (0, 0));
    }

    #[test]
    fn the_same_seed_gives_the_same_delivery_and_another_seed_a_different_one() {
        let cfg = NetConfig { jitter_ms: 30.0, loss: 0.1, reorder: 0.1, duplicate: 0.05, ..NetConfig::default() };
        let a = run(cfg, 7, 500);
        let b = run(cfg, 7, 500);
        let c = run(cfg, 8, 500);
        assert_eq!(a.0, b.0);
        assert_ne!(a.0, c.0);
    }

    #[test]
    fn independent_loss_is_near_its_rate() {
        for pct in [5.0f32, 15.0, 30.0] {
            let (got, st) = run(NetConfig::lossy(pct), 3, 4000);
            let rate = st.lost as f32 / 4000.0 * 100.0;
            assert!((rate - pct).abs() < 2.0, "{pct}: {rate}");
            assert!(got.len() as u64 >= 4000 - st.lost);
        }
    }

    #[test]
    fn burst_loss_comes_in_runs() {
        let cfg = NetConfig { burst: Some(GilbertElliott { p_gb: 0.02, p_bg: 0.3, loss_good: 0.0, loss_bad: 0.9 }), ..NetConfig::default() };
        let (got, _) = run(cfg, 5, 6000);
        let seen: std::collections::HashSet<u32> = got.iter().map(|g| g.1).collect();
        let (mut runs, mut lost, mut prev_lost) = (0, 0, false);
        for i in 0..6000u32 {
            let l = !seen.contains(&i);
            if l {
                lost += 1;
                if !prev_lost {
                    runs += 1;
                }
            }
            prev_lost = l;
        }
        assert!(lost > 100, "{lost}");
        // independent loss at the same rate would have far more (shorter) runs
        assert!(lost as f32 / runs as f32 > 2.0, "mean run {}", lost as f32 / runs as f32);
    }

    #[test]
    fn reordering_and_duplicates_happen_and_are_counted() {
        let cfg = NetConfig { reorder: 0.2, reorder_ms: 50.0, duplicate: 0.1, ..NetConfig::default() };
        let (got, st) = run(cfg, 9, 1000);
        assert!(got.windows(2).any(|w| w[1].1 < w[0].1), "some packet overtook another");
        assert!(st.duplicated > 50);
        assert_eq!(got.len() as u64, 1000 + st.duplicated - st.lost);
    }

    #[test]
    fn a_bandwidth_cap_delays_and_then_drops() {
        // 100 byte packets every 20 ms = 5000 B/s offered; a 2000 B/s link cannot carry it
        let cfg = NetConfig { bandwidth: Some(2000.0), queue_ms: 100.0, ..NetConfig::default() };
        let (got, st) = run(cfg, 2, 200);
        assert!(st.lost > 50, "{}", st.lost);
        // what is delivered arrives later and later until the queue limit
        assert!(got.len() < 150);
    }
}
