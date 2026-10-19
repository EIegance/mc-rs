//! Vertex buffers kept between chunk compiles (slice VK-A, not vanilla). `compile_chunk_in` begins every section with the buffer of
//! an earlier one (the `Tesselator` would otherwise grow a new vector by doubling, a dozen reallocations per section) and a
//! `CompiledChunk` gives its layers' buffers back when it is dropped. The pool is shared by the main thread and the meshing
//! workers; it keeps a few buffers of a bounded size only.

use std::sync::Mutex;

/// Buffers kept at most.
const MAX_KEPT: usize = 32;
/// The largest buffer kept, in `u32` words (1 MB): a rare huge section is freed instead of held.
const MAX_WORDS: usize = 1 << 18;

/// A set of kept buffers.
struct Pool(Mutex<Vec<Vec<u32>>>);

impl Pool {
    const fn new() -> Self {
        Pool(Mutex::new(Vec::new()))
    }

    fn take(&self) -> Vec<u32> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).pop().unwrap_or_default()
    }

    fn give(&self, mut v: Vec<u32>) {
        if v.capacity() == 0 || v.capacity() > MAX_WORDS {
            return;
        }
        v.clear();
        let mut p = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if p.len() < MAX_KEPT {
            p.push(v);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

static POOL: Pool = Pool::new();

/// A `Tesselator` whose vertex buffer comes from the pool and goes back to it when it is dropped: for the draws that made a new one
/// every frame (the sky, the clouds, the rain) and grew its buffer from nothing each time. Its state is a new tesselator's.
pub struct PooledTess(render_gl::Tesselator, &'static Pool);

/// A fresh [`PooledTess`].
pub fn tesselator() -> PooledTess {
    tesselator_in(&POOL)
}

fn tesselator_in(pool: &'static Pool) -> PooledTess {
    let mut t = render_gl::Tesselator::new();
    drop(t.set_buffer(pool.take()));
    PooledTess(t, pool)
}

impl std::ops::Deref for PooledTess {
    type Target = render_gl::Tesselator;
    fn deref(&self) -> &render_gl::Tesselator {
        &self.0
    }
}

impl std::ops::DerefMut for PooledTess {
    fn deref_mut(&mut self) -> &mut render_gl::Tesselator {
        &mut self.0
    }
}

impl Drop for PooledTess {
    fn drop(&mut self) {
        // (a batch left open by a panic would make `set_buffer` panic again: the buffer is simply dropped)
        if !std::thread::panicking() {
            self.1.give(self.0.set_buffer(Vec::new()));
        }
    }
}

/// An empty buffer: a kept one with its capacity, or a new one.
pub fn take() -> Vec<u32> {
    POOL.take()
}

/// Keeps `v` (emptied) for the next [`take`], unless it has no capacity, is too big or the pool is full.
pub fn give(v: Vec<u32>) {
    POOL.give(v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_come_back_empty_with_their_capacity_and_the_pool_is_bounded() {
        let pool = Pool::new();
        // nothing kept: a new, empty buffer
        assert_eq!(pool.take().capacity(), 0);
        // a used buffer is cleared and kept
        let mut v = Vec::with_capacity(100);
        v.extend([1u32, 2, 3]);
        pool.give(v);
        let w = pool.take();
        assert!(w.is_empty());
        assert!(w.capacity() >= 100);
        assert_eq!(pool.take().capacity(), 0, "taken once");
        // no capacity and too big buffers are not kept
        pool.give(Vec::new());
        pool.give(Vec::with_capacity(MAX_WORDS + 1));
        assert_eq!(pool.len(), 0);
        // the largest allowed size is kept; at most MAX_KEPT
        for _ in 0..MAX_KEPT + 5 {
            pool.give(Vec::with_capacity(MAX_WORDS));
        }
        assert_eq!(pool.len(), MAX_KEPT);
    }

    /// A pooled tesselator starts with a kept buffer and hands its buffer back when it is dropped.
    #[test]
    fn a_pooled_tesselator_takes_and_returns_a_buffer() {
        static TEST_POOL: Pool = Pool::new();
        TEST_POOL.give(Vec::with_capacity(1000));
        assert_eq!(TEST_POOL.len(), 1);
        let mut t = tesselator_in(&TEST_POOL);
        assert_eq!(TEST_POOL.len(), 0, "the kept buffer is the tesselator's now");
        // (look at the buffer, then put it back)
        let inner = t.set_buffer(Vec::new());
        assert!(inner.capacity() >= 1000);
        drop(inner);
        t.set_buffer(Vec::with_capacity(500));
        drop(t);
        assert_eq!(TEST_POOL.len(), 1, "the buffer came back");
        assert!(TEST_POOL.take().capacity() >= 500);
    }
}
