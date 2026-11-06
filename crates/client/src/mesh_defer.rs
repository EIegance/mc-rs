//! PERF-STREAM (the performance layer): picks left to the mesh workers instead of being meshed on the frame thread.
//!
//! `compile_dirty` takes the sections `MeshQueue::take_next` picks (vanilla's `compileChunks` order) and uses a mesh made ahead
//! (`mesh_ahead.rs`) where one is ready; without the layer a pick is meshed inline, which costs 0.3 to 6 ms for a full section,
//! a whole frame or more at 500+ fps. Here such a pick is handed to a worker at the head of its queue (or left to the job it already
//! has) and the section waits in [`Deferred`]; its mesh is integrated (uploaded, in pick order) in a later pass of the same or a later
//! frame once the job is done. The mesh is checked as every mesh made ahead is (`MeshAhead::take`: the copy equals the world now),
//! so what is drawn in the end is the mesh `compile_chunk` makes of the world at that moment, byte for byte; only the frame it
//! appears in moves (by one or two at most, on a machine whose workers keep up).
//!
//! Only fill waits (`MeshQueue::pick_is_fill`: a section never compiled and not marked by a block change); an edit's section (compiled
//! before, or marked by a block change, the player's or a server's, and the light changes round it) is meshed in its frame as vanilla does.
//!
//! A section is still meshed inline when the worker cannot help (no column, no block: the compile only scans it), when the pool is
//! full, when its job was refused [`MAX_TRIES`] times (the world keeps changing under the copy), and when it has waited
//! [`MAX_WAIT`] (workers that get no core on a busy machine: the frame thread does not wait for them longer than that).
//! A section marked again while it waits leaves the list (it is dirty again and is picked again); the list is emptied with the
//! queue (a reload, a new dimension). `MC_MESH_DEFER=0` turns it off (every miss inline, as before).

use crate::mesh_ahead::JobState;
use crate::mesh_queue::Key;
use std::time::{Duration, Instant};

/// The longest a section waits for its worker before the frame thread meshes it itself.
pub const MAX_WAIT: Duration = Duration::from_millis(100);
/// `mesh_inline_cap`: the time the frame thread may spend meshing waiting sections itself in one frame (the section that crosses it is finished).
pub const INLINE_CAP: Duration = Duration::from_millis(2);

/// Whether the frame thread may mesh another waiting section itself: always without the cap, else while the frame's inline time is under it.
pub fn inline_allowed(cap: bool, spent: Duration) -> bool {
    !cap || spent < INLINE_CAP
}
/// How often a section's job may be made again after its copy was found stale (or the job was lost) before it is meshed inline.
pub const MAX_TRIES: u8 = 3;

/// Whether picks are deferred (`MC_MESH_DEFER=0`: no, for A/B runs).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("MC_MESH_DEFER").is_ok_and(|v| v == "0"))
}

/// The most sections that may wait at once: the frame's pick loop stops taking new picks beyond it (they stay in the queue, in
/// order), so the workers' queue never fills with them.
pub fn max_pending(workers: usize) -> usize {
    4 * workers.max(1) + 8
}

/// One waiting section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub key: Key,
    /// When it was picked.
    pub since: Instant,
    /// Jobs made for it again (stale copy, lost job).
    pub tries: u8,
}

/// What to do with a waiting section now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Its job is done: take the mesh (if the check refuses it, [`Deferred::retry`]).
    Integrate,
    /// Its job is queued or running: wait.
    Wait,
    /// It has no job any more (evicted): make one again.
    Rush,
    /// Mesh it on the frame thread now.
    Inline,
}

/// The step for a section whose job is in `state`.
pub fn step(state: JobState, e: &Entry, now: Instant) -> Step {
    let waited = now.saturating_duration_since(e.since) >= MAX_WAIT;
    match state {
        JobState::Done => Step::Integrate,
        JobState::Busy if waited => Step::Inline,
        JobState::Busy => Step::Wait,
        JobState::None if waited || e.tries >= MAX_TRIES => Step::Inline,
        JobState::None => Step::Rush,
    }
}

/// The sections waiting for their worker, in pick order.
#[derive(Default)]
pub struct Deferred {
    list: Vec<Entry>,
}

impl Deferred {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// A pick that now waits (picked at `now`).
    pub fn push(&mut self, key: Key, now: Instant) {
        if !self.list.iter().any(|e| e.key == key) {
            self.list.push(Entry { key, since: now, tries: 0 });
        }
    }

    /// Back into the list after a pass that did not finish it (keeps the order of [`Deferred::take_all`]).
    pub fn keep(&mut self, e: Entry) {
        self.list.push(e);
    }

    /// One more try for a section whose job came back stale or was lost: false when it has had its tries (mesh it inline).
    pub fn retry(e: &mut Entry) -> bool {
        e.tries = e.tries.saturating_add(1);
        e.tries < MAX_TRIES
    }

    /// The whole list, for a pass (`keep` puts back what still waits).
    pub fn take_all(&mut self) -> Vec<Entry> {
        std::mem::take(&mut self.list)
    }

    /// Sections marked dirty again (`MeshQueue`'s touched list) leave: the queue has them again and their old job is dropped.
    pub fn forget(&mut self, touched: &[Key]) {
        if self.list.is_empty() || touched.is_empty() {
            return;
        }
        if touched.len() <= 16 {
            self.list.retain(|e| !touched.contains(&e.key));
        } else {
            let set: std::collections::HashSet<Key> = touched.iter().copied().collect();
            self.list.retain(|e| !set.contains(&e.key));
        }
    }

    #[cfg(test)]
    pub fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.list.iter().map(|e| e.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inline_cap_stops_the_frame_threads_meshing_at_two_milliseconds() {
        assert!(inline_allowed(true, Duration::ZERO), "the first section of a frame is always meshed");
        assert!(inline_allowed(true, INLINE_CAP - Duration::from_micros(1)));
        assert!(!inline_allowed(true, INLINE_CAP));
        assert!(!inline_allowed(true, Duration::from_millis(12)));
        assert!(inline_allowed(false, Duration::from_secs(1)), "off: as before, no limit");
        assert_eq!(INLINE_CAP, Duration::from_millis(2));
    }

    #[test]
    fn a_waiting_section_is_integrated_waited_for_or_meshed_inline() {
        let t0 = Instant::now();
        let e = Entry { key: (1, 2, 3), since: t0, tries: 0 };
        let soon = t0 + Duration::from_millis(5);
        let late = t0 + MAX_WAIT;
        assert_eq!(step(JobState::Done, &e, soon), Step::Integrate);
        assert_eq!(step(JobState::Done, &e, late), Step::Integrate, "a done job is used however long it took");
        assert_eq!(step(JobState::Busy, &e, soon), Step::Wait);
        assert_eq!(step(JobState::Busy, &e, late), Step::Inline, "the frame thread does not wait for a starved worker forever");
        assert_eq!(step(JobState::None, &e, soon), Step::Rush, "a lost job is made again");
        assert_eq!(step(JobState::None, &e, late), Step::Inline);
        let spent = Entry { tries: MAX_TRIES, ..e };
        assert_eq!(step(JobState::None, &spent, soon), Step::Inline, "no endless retries");
    }

    #[test]
    fn retries_run_out() {
        let mut e = Entry { key: (0, 0, 0), since: Instant::now(), tries: 0 };
        let mut n = 0;
        while Deferred::retry(&mut e) {
            n += 1;
            assert!(n < 10);
        }
        assert_eq!(n as u8, MAX_TRIES - 1);
    }

    #[test]
    fn the_list_keeps_pick_order_and_drops_marked_sections() {
        let now = Instant::now();
        let mut d = Deferred::default();
        for k in [(0, 0, 0), (1, 0, 0), (2, 0, 0), (1, 0, 0)] {
            d.push(k, now);
        }
        assert_eq!(d.len(), 3, "a section waits once");
        d.forget(&[(1, 0, 0)]);
        assert_eq!(d.keys().collect::<Vec<_>>(), vec![(0, 0, 0), (2, 0, 0)]);
        // a big touched list (a chunk arrived) takes the set path
        let touched: Vec<Key> = (0..40).map(|i| (i, 5, 0)).chain([(2, 0, 0)]).collect();
        d.forget(&touched);
        assert_eq!(d.keys().collect::<Vec<_>>(), vec![(0, 0, 0)]);
        // a pass takes everything and puts back what still waits, in order
        d.push((7, 0, 0), now);
        d.push((8, 0, 0), now);
        let all = d.take_all();
        assert!(d.is_empty());
        for e in all.into_iter().filter(|e| e.key != (7, 0, 0)) {
            d.keep(e);
        }
        assert_eq!(d.keys().collect::<Vec<_>>(), vec![(0, 0, 0), (8, 0, 0)]);
        d.clear();
        assert!(d.is_empty());
        d.forget(&[(0, 0, 0)]);
    }

    #[test]
    fn the_wait_list_is_bounded_by_the_workers() {
        assert_eq!(max_pending(0), 12, "a pool has at least one worker");
        assert!(max_pending(15) <= 15 * 16 + 64 - 8, "under the pool's capacity, so a rush is never refused for room by the waiting ones alone");
    }
}
