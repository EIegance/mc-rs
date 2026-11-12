//! The subsystem tag of the Vulkan emulator's profile (`MC_EMU_PROFILE=1`, docs/CLIENT_PERF_VULKAN.md 6.1a): the caller says which part of
//! the frame it is drawing, and `render-vk`'s emulator charges the CPU time, draws and calls it spends to that tag. One relaxed
//! atomic store per change; nothing reads it unless the emulator's profile is on, and the GL path never looks at it.
//!
//! The client sets it in two ways: `frame_log::span` (the spans of `MC_FRAME_LOG`: `gui`, `terrain`, `entities`, `particles`) tags
//! what runs inside, and a call site may tag itself with [`Scope::new`] (text, hud, sky, block entities, hand ...). A tag lasts until
//! the scope ends, then the previous one comes back.

use std::sync::atomic::{AtomicU8, Ordering};

/// What is being drawn. `Other` is everything not tagged (the retirement plan's "leftovers").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Tag {
    Other = 0,
    Gui,
    Text,
    Hud,
    Sky,
    /// Terrain through the emulator (until the native terrain path of VK9 exists).
    Terrain,
    Entities,
    BlockEntities,
    Hand,
    Particles,
    /// Entity shadows (`EntityRenderer.renderShadow`; part of the `entities` span).
    Shadows,
    /// Name tags over entities (`LivingEntityRenderer.renderNameTag`, the background; the letters are `text`).
    NameTags,
}

/// The number of tags (the profile's table size).
pub const COUNT: usize = 12;

impl Tag {
    pub const ALL: [Tag; COUNT] =
        [Tag::Other, Tag::Gui, Tag::Text, Tag::Hud, Tag::Sky, Tag::Terrain, Tag::Entities, Tag::BlockEntities, Tag::Hand, Tag::Particles, Tag::Shadows, Tag::NameTags];

    pub fn name(self) -> &'static str {
        match self {
            Tag::Other => "other",
            Tag::Gui => "gui",
            Tag::Text => "text",
            Tag::Hud => "hud",
            Tag::Sky => "sky",
            Tag::Terrain => "terrain",
            Tag::Entities => "entities",
            Tag::BlockEntities => "block_entities",
            Tag::Hand => "hand",
            Tag::Particles => "particles",
            Tag::Shadows => "shadows",
            Tag::NameTags => "name_tags",
        }
    }

    fn from_u8(v: u8) -> Tag {
        Tag::ALL.get(v as usize).copied().unwrap_or(Tag::Other)
    }

    /// The tag of a frame-log span name (`frame_log::span`), if that span names a subsystem.
    pub fn from_span(name: &str) -> Option<Tag> {
        Some(match name {
            "gui" => Tag::Gui,
            "terrain" => Tag::Terrain,
            "entities" => Tag::Entities,
            "particles" => Tag::Particles,
            _ => return None,
        })
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// P-0: a function the renderer installs to hear of every change of the frame thread's tag (the render thread's per-subsystem time is
/// attributed by a mark queued at each change, `render_vk::emu::rt_stats`). Not called for a worker of the entity pool (its tag is its own).
static HOOK: std::sync::OnceLock<fn(Tag)> = std::sync::OnceLock::new();

/// Installs the hook (once; the second call is ignored).
pub fn set_hook(f: fn(Tag)) {
    let _ = HOOK.set(f);
}

#[inline]
fn notify(tag: Tag) {
    if let Some(f) = HOOK.get() {
        f(tag);
    }
}

thread_local! {
    /// GP-3 C8: a worker thread of the entity pool has a tag of its own (the value, or [`NO_LOCAL`]): it records commands for the frame's
    /// thread, whose tag is the global one, and must not move that.
    static LOCAL: std::cell::Cell<u8> = const { std::cell::Cell::new(NO_LOCAL) };
}

/// [`LOCAL`] when this thread has no tag of its own.
const NO_LOCAL: u8 = 255;

/// This thread (a worker of the entity pool) keeps its own tag from now on (`on`, starting from `start`) instead of the global one, or goes
/// back to the global one.
pub fn set_local(on: bool, start: Tag) {
    LOCAL.with(|l| l.set(if on { start as u8 } else { NO_LOCAL }));
}

/// The tag in force now.
#[inline]
pub fn get() -> Tag {
    match LOCAL.with(|l| l.get()) {
        NO_LOCAL => Tag::from_u8(CURRENT.load(Ordering::Relaxed)),
        t => Tag::from_u8(t),
    }
}

/// Sets the tag and returns the one it replaces.
#[inline]
pub fn set(tag: Tag) -> Tag {
    LOCAL.with(|l| match l.get() {
        NO_LOCAL => {
            let old = Tag::from_u8(CURRENT.swap(tag as u8, Ordering::Relaxed));
            if old != tag {
                notify(tag);
            }
            old
        }
        old => {
            l.set(tag as u8);
            Tag::from_u8(old)
        }
    })
}

/// A span of the frame log enters: the tag of that span name if it has one (else the tag stays). Returns what to give [`restore`].
#[inline]
pub fn enter_span(name: &str) -> Tag {
    match Tag::from_span(name) {
        Some(t) => set(t),
        None => get(),
    }
}

/// Puts a tag back (the value [`enter_span`] or [`set`] returned).
#[inline]
pub fn restore(prev: Tag) {
    LOCAL.with(|l| match l.get() {
        NO_LOCAL => {
            if CURRENT.swap(prev as u8, Ordering::Relaxed) != prev as u8 {
                notify(prev);
            }
        }
        _ => l.set(prev as u8),
    });
}

/// Tags the draws made while it lives; the previous tag comes back when it is dropped.
pub struct Scope(Tag);

impl Scope {
    #[inline]
    pub fn new(tag: Tag) -> Scope {
        Scope(set(tag))
    }
}

impl Drop for Scope {
    #[inline]
    fn drop(&mut self) {
        restore(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_restores_the_previous_tag() {
        // (one test touches the global: the others in this crate never read it)
        set(Tag::Other);
        {
            let _a = Scope::new(Tag::Gui);
            assert_eq!(get(), Tag::Gui);
            {
                let _b = Scope::new(Tag::Text);
                assert_eq!(get(), Tag::Text);
            }
            assert_eq!(get(), Tag::Gui);
        }
        assert_eq!(get(), Tag::Other);
        let prev = enter_span("entities");
        assert_eq!((prev, get()), (Tag::Other, Tag::Entities));
        // a span without a tag leaves it alone
        let prev2 = enter_span("remesh");
        assert_eq!((prev2, get()), (Tag::Entities, Tag::Entities));
        restore(prev2);
        restore(prev);
        assert_eq!(get(), Tag::Other);
    }

    #[test]
    fn a_thread_with_a_local_tag_leaves_the_global_one_alone() {
        std::thread::spawn(|| {
            set_local(true, Tag::Entities);
            let _a = Scope::new(Tag::Shadows);
            assert_eq!(get(), Tag::Shadows);
            drop(_a);
            assert_eq!(get(), Tag::Entities);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn every_tag_has_a_distinct_name_and_index() {
        for (i, t) in Tag::ALL.iter().enumerate() {
            assert_eq!(*t as usize, i);
            for u in &Tag::ALL[i + 1..] {
                assert_ne!(t.name(), u.name());
            }
        }
        assert_eq!(Tag::ALL.len(), COUNT);
        assert_eq!(Tag::from_u8(200), Tag::Other);
        assert_eq!(Tag::from_span("gui"), Some(Tag::Gui));
        assert_eq!(Tag::from_span("swap"), None);
    }
}
