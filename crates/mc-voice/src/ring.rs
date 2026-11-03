//! A lock-free single-producer single-consumer ring of `f32` samples: the microphone callback pushes into one, the voice thread reads it;
//! the voice thread pushes decoded speech into another, the output callback of the mixer reads it. No locks and no allocation after
//! creation, so neither audio callback can be blocked by the other side. Safe code only: the samples are stored as `AtomicU32` bits.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

pub struct Ring {
    buf: Vec<AtomicU32>,
    mask: usize,
    /// Total samples ever written / read (they wrap at `usize::MAX`, which is not reached in practice on 64 bit).
    head: AtomicUsize,
    tail: AtomicUsize,
    /// Samples the producer had to drop because the ring was full.
    dropped: AtomicUsize,
}

impl Ring {
    /// A ring that holds at least `capacity` samples.
    pub fn new(capacity: usize) -> Arc<Ring> {
        let n = capacity.max(2).next_power_of_two();
        Arc::new(Ring { buf: (0..n).map(|_| AtomicU32::new(0)).collect(), mask: n - 1, head: AtomicUsize::new(0), tail: AtomicUsize::new(0), dropped: AtomicUsize::new(0) })
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Samples waiting to be read.
    pub fn len(&self) -> usize {
        self.head.load(Ordering::Acquire).wrapping_sub(self.tail.load(Ordering::Acquire))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Free room for the producer.
    pub fn space(&self) -> usize {
        self.capacity() - self.len()
    }

    /// Samples the producer dropped for lack of room since the start.
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Producer: appends as many of `data` as fit and returns how many were written (the rest is counted as dropped).
    pub fn push(&self, data: &[f32]) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let room = self.capacity() - head.wrapping_sub(tail);
        let n = data.len().min(room);
        for (i, s) in data[..n].iter().enumerate() {
            self.buf[(head.wrapping_add(i)) & self.mask].store(s.to_bits(), Ordering::Relaxed);
        }
        self.head.store(head.wrapping_add(n), Ordering::Release);
        if n < data.len() {
            self.dropped.fetch_add(data.len() - n, Ordering::Relaxed);
        }
        n
    }

    /// Consumer: reads up to `out.len()` samples and returns how many.
    pub fn pop(&self, out: &mut [f32]) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let n = out.len().min(head.wrapping_sub(tail));
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = f32::from_bits(self.buf[(tail.wrapping_add(i)) & self.mask].load(Ordering::Relaxed));
        }
        self.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    /// Consumer: the sample `offset` places after the oldest one, without consuming (None when it is not there yet).
    pub fn peek(&self, offset: usize) -> Option<f32> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if offset >= head.wrapping_sub(tail) {
            return None;
        }
        Some(f32::from_bits(self.buf[(tail.wrapping_add(offset)) & self.mask].load(Ordering::Relaxed)))
    }

    /// Consumer: drops the oldest `n` samples (as many as there are).
    pub fn skip(&self, n: usize) {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let n = n.min(head.wrapping_sub(tail));
        self.tail.store(tail.wrapping_add(n), Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_come_out_in_order_across_the_wrap() {
        let r = Ring::new(8);
        assert_eq!(r.capacity(), 8);
        let mut next_in = 0.0f32;
        let mut next_out = 0.0f32;
        for round in 0..50 {
            let n = 1 + (round % 7);
            let data: Vec<f32> = (0..n).map(|_| { next_in += 1.0; next_in }).collect();
            assert_eq!(r.push(&data), n);
            let mut out = vec![0.0; n];
            assert_eq!(r.pop(&mut out), n);
            for v in out {
                next_out += 1.0;
                assert_eq!(v, next_out);
            }
        }
        assert!(r.is_empty());
    }

    #[test]
    fn a_full_ring_drops_the_excess_and_counts_it() {
        let r = Ring::new(4);
        assert_eq!(r.push(&[1.0, 2.0, 3.0]), 3);
        assert_eq!(r.push(&[4.0, 5.0, 6.0]), 1);
        assert_eq!((r.len(), r.space(), r.dropped()), (4, 0, 2));
        let mut out = [0.0; 8];
        assert_eq!(r.pop(&mut out), 4);
        assert_eq!(&out[..4], &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(r.pop(&mut out), 0);
    }

    #[test]
    fn peek_and_skip_do_not_disturb_the_order() {
        let r = Ring::new(16);
        r.push(&[1.0, 2.0, 3.0, 4.0]);
        assert_eq!((r.peek(0), r.peek(3), r.peek(4)), (Some(1.0), Some(4.0), None));
        r.skip(2);
        assert_eq!(r.peek(0), Some(3.0));
        r.skip(100);
        assert!(r.is_empty());
    }

    #[test]
    fn a_producer_and_a_consumer_thread_lose_nothing() {
        let r = Ring::new(64);
        let p = r.clone();
        let t = std::thread::spawn(move || {
            let mut i = 0u32;
            while i < 20_000 {
                let chunk: Vec<f32> = (i..(i + 10).min(20_000)).map(|v| v as f32).collect();
                let n = p.push(&chunk);
                i += n as u32;
                if n < chunk.len() {
                    // (a producer that must not drop retries; the counter tallies the refused samples)
                    std::thread::yield_now();
                }
            }
        });
        let mut got = 0u32;
        let mut buf = [0.0f32; 16];
        while got < 20_000 {
            let n = r.pop(&mut buf);
            for v in &buf[..n] {
                assert_eq!(*v, got as f32);
                got += 1;
            }
            if n == 0 {
                std::thread::yield_now();
            }
        }
        t.join().unwrap();
    }
}
