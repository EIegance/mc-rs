//! The client's named GPU textures (`Ctx.textures`). `render_gl::Texture` is a bare GL name with no `Drop`, so a texture that leaves the map
//! must be deleted by hand or it stays on the GPU for the whole run (memory-growth audit 2026-11-11: the Easel's preview re-render and a shared
//! skin update leaked one texture each time). This map frees whatever it drops: a removed or replaced entry, a cleared map.
//!
//! On the Vulkan backend `glDeleteTextures` retires the image to the emulator's graveyard (`emu::calls::c_delete_textures` ->
//! `retire_image`), which destroys it once the frames in flight are done with it, so freeing here is safe at any point of a frame.

use std::collections::HashMap;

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
}

impl<T: Free> Default for TexMap<T> {
    fn default() -> Self {
        Self { map: HashMap::new() }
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

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Stores `value`; the one it replaces is freed.
    pub fn insert(&mut self, key: String, value: T) {
        if let Some(old) = self.map.insert(key, value) {
            old.free();
        }
    }

    /// Drops the entry and frees it. `true` when there was one.
    pub fn remove(&mut self, key: &str) -> bool {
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

    /// Drops and frees everything (a resource reload).
    pub fn clear(&mut self) {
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
