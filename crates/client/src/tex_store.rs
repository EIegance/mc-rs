//! The client's named GPU textures (`Ctx.textures`). `render_gl::Texture` is a bare GL name with no `Drop`, so a texture that leaves the map
//! must be deleted by hand or it stays on the GPU for the whole run (memory-growth audit 2026-11-11: the Easel's preview re-render and a shared
//! skin update leaked one texture each time). This map frees whatever it drops: a removed or replaced entry, a cleared map.
//!
//! On the Vulkan backend `glDeleteTextures` retires the image to the emulator's graveyard (`emu::calls::c_delete_textures` ->
//! `retire_image`), which destroys it once the frames in flight are done with it, so freeing here is safe at any point of a frame.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What a stored value does when the map lets it go.
pub trait Free {
    fn free(self);
}

impl Free for render_gl::Texture {
    fn free(self) {
        self.delete();
    }
}

/// A `HashMap<String, T>` that frees every value it drops.
pub struct TexMap<T: Free> {
    map: HashMap<String, T>,
    /// When a *volatile* entry (a painting's picture, a pack's entity texture: see [`Self::mark_used`]) was last bound; entries without a
    /// stamp are never evicted for being idle.
    used: HashMap<String, Instant>,
}

impl<T: Free> Default for TexMap<T> {
    fn default() -> Self {
        Self { map: HashMap::new(), used: HashMap::new() }
    }
}

impl<T: Free> TexMap<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.map.get(key)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Stores `value`; the one it replaces is freed.
    pub fn insert(&mut self, key: String, value: T) {
        self.used.remove(&key);
        if let Some(old) = self.map.insert(key, value) {
            old.free();
        }
    }

    /// Drops the entry and frees it. `true` when there was one.
    pub fn remove(&mut self, key: &str) -> bool {
        self.used.remove(key);
        match self.map.remove(key) {
            Some(old) => {
                old.free();
                true
            }
            None => false,
        }
    }

    /// Drops and frees every entry whose key starts with `prefix`; the number freed.
    pub fn remove_prefix(&mut self, prefix: &str) -> usize {
        let keys: Vec<String> = self.map.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
        for k in &keys {
            self.remove(k);
        }
        keys.len()
    }

    /// Notes that the entry `key` is bound at `now` (a no-op for a key that is not stored): it becomes evictable by [`Self::evict_idle`].
    pub fn mark_used(&mut self, key: &str, now: Instant) {
        if self.map.contains_key(key) {
            match self.used.get_mut(key) {
                Some(t) => *t = now,
                None => {
                    self.used.insert(key.to_string(), now);
                }
            }
        }
    }

    /// Frees the stamped entries not bound for `max_age`; the number freed.
    pub fn evict_idle(&mut self, now: Instant, max_age: Duration) -> usize {
        let idle: Vec<String> = self.used.iter().filter(|(_, t)| now.saturating_duration_since(**t) >= max_age).map(|(k, _)| k.clone()).collect();
        for k in &idle {
            self.remove(k);
        }
        idle.len()
    }

    /// Drops and frees everything (a resource reload).
    pub fn clear(&mut self) {
        self.used.clear();
        for (_, t) in self.map.drain() {
            t.free();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static FREED: Cell<usize> = const { Cell::new(0) };
    }

    struct Fake;
    impl Free for Fake {
        fn free(self) {
            FREED.with(|f| f.set(f.get() + 1));
        }
    }

    fn freed() -> usize {
        FREED.with(|f| f.get())
    }

    #[test]
    fn a_removed_texture_is_freed_once() {
        FREED.with(|f| f.set(0));
        let mut m = TexMap::new();
        m.insert("a".into(), Fake);
        assert!(m.remove("a"));
        assert!(!m.remove("a"));
        assert_eq!(freed(), 1);
        assert!(m.is_empty());
    }

    #[test]
    fn a_replaced_texture_is_freed() {
        FREED.with(|f| f.set(0));
        let mut m = TexMap::new();
        m.insert("a".into(), Fake);
        m.insert("a".into(), Fake);
        assert_eq!((freed(), m.len()), (1, 1));
    }

    #[test]
    fn a_drag_of_preview_renders_keeps_one_texture() {
        // the Easel: each render makes a new key and drops the previous one
        FREED.with(|f| f.set(0));
        let mut m = TexMap::new();
        let mut shown: Option<String> = None;
        for i in 0..300 {
            let key = format!("ca:preview{i}");
            m.insert(key.clone(), Fake);
            if let Some(old) = shown.replace(key) {
                m.remove(&old);
            }
        }
        assert_eq!((m.len(), freed()), (1, 299));
    }

    #[test]
    fn idle_stamped_entries_are_evicted_and_unstamped_ones_stay() {
        FREED.with(|f| f.set(0));
        let mut m = TexMap::new();
        let t0 = Instant::now();
        for k in ["ca:a", "ca:b", "gui"] {
            m.insert(k.into(), Fake);
        }
        m.mark_used("ca:a", t0);
        m.mark_used("ca:b", t0);
        m.mark_used("nothing", t0);
        m.mark_used("ca:b", t0 + Duration::from_secs(200));
        let five = Duration::from_secs(300);
        assert_eq!(m.evict_idle(t0 + Duration::from_secs(299), five), 0);
        assert_eq!(m.evict_idle(t0 + Duration::from_secs(301), five), 1, "only ca:a: ca:b was bound later");
        assert!(!m.contains_key("ca:a") && m.contains_key("ca:b") && m.contains_key("gui"));
        assert_eq!(m.evict_idle(t0 + Duration::from_secs(10_000), five), 1);
        assert_eq!((m.len(), freed()), (1, 2), "the unstamped GUI texture stays");
    }

    #[test]
    fn clear_and_prefix_free_what_they_drop() {
        FREED.with(|f| f.set(0));
        let mut m = TexMap::new();
        for k in ["ca:1", "ca:2", "content:x", "gui"] {
            m.insert(k.into(), Fake);
        }
        assert_eq!(m.remove_prefix("ca:"), 2);
        assert_eq!(freed(), 2);
        m.clear();
        assert_eq!((m.len(), freed()), (0, 4));
    }
}
