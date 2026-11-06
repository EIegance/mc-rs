//! C10: the HUD's command stream, recorded once and queued again while its inputs are the same (`hud_cache`, not vanilla, default on).
//!
//! `GameGui.render`'s hotbar, crosshair, status bars, items and experience bar are a function of the player's slots, vitals, the window and a
//! few options; they make the same few hundred GL commands frame after frame. With the Vulkan renderer's emulator thread the commands the game
//! makes are queue entries (a thunk and the closure's words, `render_vk::emu::thread`); a segment of the HUD is run once under a recording, and
//! while its [`Key`] (every input the segment reads) is unchanged the recorded entries are queued again byte for byte instead of making the
//! commands from the game state. The worker sees the same commands in the same order, so the picture is the same.
//!
//! What is in a key and what is left out (read from the code, `Game::render_hud`):
//! - the segments never read the partial tick except the slot "pop" (a stack just picked up, squashed for 5 ticks): its key carries the
//!   partial tick bits while a pop is on, nothing otherwise;
//! - the status bars read the tick counter only for the low-health shake, the regeneration jump and the hungry shake, so the key carries
//!   `gui_ticks` only in those states; the shake's `Random` is seeded from it and draws nothing else;
//! - the enchantment glint reads the clock every frame: a hotbar with a glinting stack is not cached (the items segment runs live), the other
//!   segments still are;
//! - the boss bar's timer counts down every call: the caller makes that call every frame and the key carries its result;
//! - a recording is only kept when it held no sync point, no texture or display list made, freed or uploaded, and no closure that owns memory
//!   (the emulator spoils it, `Emu::stream_taint`), and is only used while the emulator's texture/list generation, the options' epoch and
//!   [`invalidate`] (a resource or language reload, a font switch) are the ones it was made under.
//!
//! `MC_HUD_CACHE_CHECK=1`: a segment whose key is unchanged is made live again under a recording and compared with the stored one (the live
//! commands are what is drawn); each difference is logged (the first 20). A word of a closure can be padding, which a copy does not keep, so a
//! difference is reported with its entry and is only a bug if it repeats on the same entry.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use mc_core::item::ItemStack;

#[cfg(feature = "vulkan")]
pub type Stream = render_vk::emu::thread::StreamRec;
/// No Vulkan in this build: nothing is recorded.
#[cfg(not(feature = "vulkan"))]
pub struct Stream;

/// Counts the things the segments' commands depend on that no key carries: a resource or language reload, the font's switches.
static GEN: AtomicU64 = AtomicU64::new(0);

/// A resource reload, a language or font change: every recording is stale.
pub fn invalidate() {
    GEN.fetch_add(1, Ordering::Relaxed);
}

/// The segments of the HUD that are cached.
pub const SEGMENTS: usize = 3;

/// The inputs of a segment, as words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Key(Vec<u64>);

impl Key {
    pub fn new() -> Key {
        Key(Vec::with_capacity(48))
    }

    pub fn u(&mut self, v: u64) -> &mut Key {
        self.0.push(v);
        self
    }

    pub fn i(&mut self, v: i32) -> &mut Key {
        self.u(v as u32 as u64)
    }

    pub fn b(&mut self, v: bool) -> &mut Key {
        self.u(v as u64)
    }

    pub fn f(&mut self, v: f32) -> &mut Key {
        self.u(v.to_bits() as u64)
    }

    pub fn s(&mut self, v: &str) -> &mut Key {
        let (a, b) = hash2(v.bytes());
        self.u(v.len() as u64).u(a).u(b)
    }

    /// A stack: id, size, damage and a 128-bit hash of the tag (everything the item's picture reads is one of those).
    pub fn stack(&mut self, s: &Option<ItemStack>) -> &mut Key {
        match s {
            None => self.u(u64::MAX),
            Some(st) => {
                self.i(st.id).i(st.size).i(st.metadata);
                match st.nbt.as_ref() {
                    None => self.u(0),
                    Some(n) => {
                        let mut h = Hash2::default();
                        let _ = write!(h, "{n:?}");
                        let (a, b) = (h.a, h.b);
                        self.u(1).u(a).u(b)
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub fn words(&self) -> &[u64] {
        &self.0
    }
}

/// Two independent 64-bit FNV-style hashes of a byte stream.
#[derive(Clone, Copy)]
struct Hash2 {
    a: u64,
    b: u64,
}

impl Default for Hash2 {
    fn default() -> Self {
        Hash2 { a: 0xcbf2_9ce4_8422_2325, b: 0x9e37_79b9_7f4a_7c15 }
    }
}

impl Hash2 {
    fn byte(&mut self, c: u8) {
        self.a = (self.a ^ c as u64).wrapping_mul(0x0000_0100_0000_01b3);
        self.b = (self.b.rotate_left(5) ^ c as u64).wrapping_mul(0x9e37_79b1_85eb_ca87);
    }
}

impl std::fmt::Write for Hash2 {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        s.bytes().for_each(|c| self.byte(c));
        Ok(())
    }
}

fn hash2(bytes: impl Iterator<Item = u8>) -> (u64, u64) {
    let mut h = Hash2::default();
    bytes.for_each(|c| h.byte(c));
    (h.a, h.b)
}

struct Seg<S> {
    key: Vec<u64>,
    rec: Option<S>,
}

/// What the HUD keeps between frames: the last recording of each segment.
pub struct Cache<S = Stream> {
    segs: [Seg<S>; SEGMENTS],
}

impl<S> Default for Cache<S> {
    fn default() -> Self {
        Cache { segs: std::array::from_fn(|_| Seg { key: Vec::new(), rec: None }) }
    }
}

/// What the cache needs of the renderer: record the commands made by a stretch of code, queue a recording again.
pub trait Recorder {
    type Rec;
    /// What a recording is valid for (the textures and lists it names).
    fn generation(&self) -> (u64, u64);
    /// Starts recording; false when nothing can be recorded.
    fn begin(&self) -> bool;
    /// Ends the recording; None when it cannot be replayed.
    fn end(&self) -> Option<Self::Rec>;
    /// Queues a recording again; false when that is not possible.
    fn replay(&self, r: &Self::Rec) -> bool;
    /// The first entry in which two recordings differ.
    fn difference(a: &Self::Rec, b: &Self::Rec) -> Option<usize>;
    fn entries(r: &Self::Rec) -> usize;
    /// The words of the entry in which they differ, for the log.
    fn describe(a: &Self::Rec, b: &Self::Rec, entry: usize) -> String;
}

static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static BYPASS: AtomicU64 = AtomicU64::new(0);
static SPOILED: AtomicU64 = AtomicU64::new(0);
static MISMATCH: AtomicU64 = AtomicU64::new(0);
static CHECKED: AtomicU64 = AtomicU64::new(0);

/// (segments replayed, recorded, drawn live without a key or a worker, recordings that could not be kept) since the start.
pub fn counts() -> (u64, u64, u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed), BYPASS.load(Ordering::Relaxed), SPOILED.load(Ordering::Relaxed))
}

/// (segments compared in the check mode, of them different) since the start.
pub fn check_counts() -> (u64, u64) {
    (CHECKED.load(Ordering::Relaxed), MISMATCH.load(Ordering::Relaxed))
}

/// `MC_HUD_CACHE_CHECK=1` (or `script`).
pub fn check_mode() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("MC_HUD_CACHE_CHECK").is_ok_and(|v| matches!(v.trim(), "1" | "script")))
}

/// `MC_HUD_CACHE_CHECK=script`: the HUD's inputs are driven through a fixed script (damage and its blink, eating, hunger, regeneration, poison,
/// experience, the selected slot, picking up, a glinting stack, the air) so the check mode meets every state; a debugging aid, off otherwise.
pub fn script() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("MC_HUD_CACHE_CHECK").is_ok_and(|v| v.trim() == "script"))
}

/// What the script keeps between frames: the inputs it drives.
struct ScriptState {
    selected: i32,
    bars: crate::survival::Bars,
    hotbar: [Option<ItemStack>; 9],
    pops: [i32; 9],
}

/// One frame of the script: drives the HUD's inputs (`selected`, the vitals, the hotbar, the pops, the tick counter). Every 4 frames ONE input
/// changes (the rest stay), so a key that left that input out meets an equal key with a different stream and the check reports it.
pub fn script_frame(selected: &mut i32, bars: &mut crate::survival::Bars, hotbar: &mut [Option<ItemStack>; 9], pops: &mut [i32; 9], ticks: &mut i32) {
    static FRAME: AtomicU64 = AtomicU64::new(0);
    static STATE: std::sync::Mutex<Option<ScriptState>> = std::sync::Mutex::new(None);
    static SEED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let f = FRAME.fetch_add(1, Ordering::Relaxed);
    let seed = *SEED.get_or_init(|| std::env::var("MC_HUD_CACHE_SEED").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0));
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| ScriptState { selected: *selected, bars: *bars, hotbar: hotbar.clone(), pops: *pops });
    let phase = f / 4;
    if f.is_multiple_of(4) && phase > 0 {
        let mut x = phase.wrapping_add(seed << 32).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0xdead_beef;
        let mut next = |n: u32| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as i32
        };
        // (the pops of the last change run out: one phase)
        st.pops = [0; 9];
        let slot = next(9) as usize;
        let choice = next(16);
        match choice {
            0 => st.selected = next(9),
            1 => {
                st.bars.prev_health = st.bars.health;
                st.bars.health = 1 + next(20);
            }
            2 => {
                st.bars.blink = !st.bars.blink;
                st.bars.prev_health = (st.bars.health + 1 + next(6)).min(20);
            }
            3 => st.bars.food = next(21),
            4 => st.bars.saturation = [0.0, 2.5, 5.0][next(3) as usize],
            5 => st.bars.xp_level = [0, 1, 7, 30, 150][next(5) as usize],
            6 => st.bars.xp_progress = next(100) as f32 / 99.0,
            7 => st.bars.breath = [300, 240, 120, 31, 0][next(5) as usize],
            8 => st.bars.regeneration = !st.bars.regeneration,
            9 => st.bars.poison = !st.bars.poison,
            10 => st.bars.wither = !st.bars.wither,
            11 => st.bars.hunger = !st.bars.hunger,
            12 => st.bars.absorption = next(7) as f32,
            13 => {
                st.hotbar[slot] = match next(5) {
                    0 => None,
                    1 => Some(ItemStack::new(4, 1 + next(64), 0)),
                    2 => Some(ItemStack::new(276 + next(3), 1, next(100))),
                    3 => Some(ItemStack::new(297, 1 + next(64), 0)),
                    _ => Some(ItemStack::new(1, 1 + next(64), 0)),
                }
            }
            14 => {
                // (a glinting stack in one slot, or back to a plain one: that segment is not cached while it is there)
                st.hotbar[slot] = if st.hotbar[slot].as_ref().is_some_and(crate::item_render::has_enchantment_glint) {
                    None
                } else {
                    let mut sword = ItemStack::new(276, 1, 0);
                    mc_core::enchant::add_enchantment(&mut sword, 16, 2);
                    Some(sword)
                };
            }
            _ => st.pops[slot] = 1 + next(5),
        }
    }
    *selected = st.selected;
    *bars = st.bars;
    *hotbar = st.hotbar.clone();
    *pops = st.pops;
    // (the tick counter moves half way between two changes: the shakes of the low-health and hungry bars move without any other input, and a change of an input meets the same ticks as the frame before)
    *ticks = 1000 + ((f + 2) / 4 * 7) as i32;
}

#[cfg(feature = "vulkan")]
mod backend {
    use super::Stream;
    use std::sync::Arc;

    pub struct Emu(Arc<render_vk::emu::Emu>);

    pub fn emu() -> Option<Emu> {
        render_vk::emu::active().filter(|e| e.threaded()).map(Emu)
    }

    impl super::Recorder for Emu {
        type Rec = Stream;
        fn generation(&self) -> (u64, u64) {
            self.0.stream_generation()
        }
        fn begin(&self) -> bool {
            self.0.stream_begin()
        }
        fn end(&self) -> Option<Stream> {
            self.0.stream_end()
        }
        fn replay(&self, r: &Stream) -> bool {
            self.0.stream_replay(r)
        }
        fn difference(a: &Stream, b: &Stream) -> Option<usize> {
            a.first_difference(b)
        }
        fn entries(r: &Stream) -> usize {
            r.entries()
        }
        fn describe(a: &Stream, b: &Stream, entry: usize) -> String {
            a.describe(b, entry)
        }
    }
}

/// Without Vulkan there is no emulator thread to record from: every segment is drawn live.
#[cfg(not(feature = "vulkan"))]
mod backend {
    use super::Stream;

    pub struct Emu;

    pub fn emu() -> Option<Emu> {
        None
    }

    impl super::Recorder for Emu {
        type Rec = Stream;
        fn generation(&self) -> (u64, u64) {
            (0, 0)
        }
        fn begin(&self) -> bool {
            false
        }
        fn end(&self) -> Option<Stream> {
            None
        }
        fn replay(&self, _: &Stream) -> bool {
            false
        }
        fn difference(_: &Stream, _: &Stream) -> Option<usize> {
            None
        }
        fn entries(_: &Stream) -> usize {
            0
        }
        fn describe(_: &Stream, _: &Stream, _: usize) -> String {
            String::new()
        }
    }
}

/// Makes segment `seg` of the HUD: `draw` runs live when the setting is off, there is no key (the segment animates every frame), or there is no
/// emulator worker; otherwise the recording of the last frame is queued again when `key` is unchanged, and `draw` runs under a new recording
/// when it is not.
pub fn run(cache: &RefCell<Cache>, seg: usize, key: Option<Key>, draw: impl FnOnce()) {
    if !crate::ext_options::hud_cache() {
        return draw();
    }
    run_with(backend::emu().as_ref(), check_mode(), cache, seg, key, draw)
}

/// [`run`] over any recorder (the tests' fake one), with the setting on.
pub fn run_with<R: Recorder>(rec: Option<&R>, check_mode: bool, cache: &RefCell<Cache<R::Rec>>, seg: usize, key: Option<Key>, draw: impl FnOnce()) {
    let (Some(mut key), Some(emu)) = (key, rec) else {
        BYPASS.fetch_add(1, Ordering::Relaxed);
        return draw();
    };
    let (id, res) = emu.generation();
    key.u(GEN.load(Ordering::Relaxed)).u(crate::gfx_options::epoch()).u(id).u(res);
    let hit = {
        let c = cache.borrow();
        c.segs[seg].rec.is_some() && c.segs[seg].key == key.0
    };
    let check = hit && check_mode;
    if check_mode && (HITS.load(Ordering::Relaxed) + MISSES.load(Ordering::Relaxed)) % 60 == 59 {
        let (hits, misses, bypass, spoiled) = counts();
        let (checked, different) = check_counts();
        eprintln!("[hud_cache] segments: {hits} replayed, {misses} recorded ({spoiled} not kept), {bypass} live; check: {checked} compared, {different} different");
    }
    if hit && !check {
        let replayed = {
            let c = cache.borrow();
            c.segs[seg].rec.as_ref().is_some_and(|r| emu.replay(r))
        };
        if replayed {
            HITS.fetch_add(1, Ordering::Relaxed);
            return;
        }
    }
    let recording = emu.begin();
    draw();
    let new = if recording { emu.end() } else { None };
    if new.is_none() {
        SPOILED.fetch_add(1, Ordering::Relaxed);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    let mut c = cache.borrow_mut();
    if check {
        CHECKED.fetch_add(1, Ordering::Relaxed);
        match (c.segs[seg].rec.as_ref(), new.as_ref()) {
            (Some(old), Some(new)) => {
                if let Some(at) = R::difference(old, new) {
                    let n = MISMATCH.fetch_add(1, Ordering::Relaxed);
                    if n < 20 {
                        eprintln!("[hud_cache] segment {seg}: the recording differs from the commands made again at entry {at} of {} / {}: {}", R::entries(old), R::entries(new), R::describe(old, new, at));
                    }
                }
            }
            _ => {
                let n = MISMATCH.fetch_add(1, Ordering::Relaxed);
                if n < 20 {
                    eprintln!("[hud_cache] segment {seg}: same key, but the commands made again could not be recorded");
                }
            }
        }
    }
    c.segs[seg] = Seg { key: key.0, rec: new };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(words: &[u64]) -> Key {
        let mut k = Key::new();
        for w in words {
            k.u(*w);
        }
        k
    }

    #[test]
    fn keys_compare_by_every_word() {
        assert_eq!(key(&[1, 2, 3]), key(&[1, 2, 3]));
        assert_ne!(key(&[1, 2, 3]), key(&[1, 2, 4]));
        assert_ne!(key(&[1, 2]), key(&[1, 2, 0]));
        let mut a = Key::new();
        a.f(0.5).i(-1).b(true).s("x");
        let mut b = Key::new();
        b.f(0.5).i(-1).b(true).s("y");
        assert_ne!(a, b);
        assert_eq!(a.words().len(), 6);
        // floats compare by their bits: -0.0 is not 0.0 (the commands would carry the sign)
        let (mut p, mut n) = (Key::new(), Key::new());
        p.f(0.0);
        n.f(-0.0);
        assert_ne!(p, n);
    }

    #[test]
    fn a_stack_key_follows_everything_the_picture_reads() {
        let k = |s: Option<ItemStack>| {
            let mut k = Key::new();
            k.stack(&s);
            k
        };
        let sword = ItemStack::new(276, 1, 0);
        assert_eq!(k(None), k(None));
        assert_ne!(k(None), k(Some(sword.clone())));
        assert_eq!(k(Some(sword.clone())), k(Some(sword.clone())));
        assert_ne!(k(Some(sword.clone())), k(Some(ItemStack::new(276, 2, 0))));
        assert_ne!(k(Some(sword.clone())), k(Some(ItemStack::new(276, 1, 5))));
        assert_ne!(k(Some(sword.clone())), k(Some(ItemStack::new(277, 1, 0))));
        let mut enchanted = sword.clone();
        mc_core::enchant::add_enchantment(&mut enchanted, 16, 2);
        assert_ne!(k(Some(sword.clone())), k(Some(enchanted.clone())));
        let mut other = sword;
        mc_core::enchant::add_enchantment(&mut other, 16, 3);
        assert_ne!(k(Some(enchanted.clone())), k(Some(other)));
        let mut same = ItemStack::new(276, 1, 0);
        mc_core::enchant::add_enchantment(&mut same, 16, 2);
        assert_eq!(k(Some(enchanted)), k(Some(same)));
    }

    /// A recorder that keeps the commands as numbers, to prove the cache's logic.
    #[derive(Default)]
    struct Fake {
        log: RefCell<Vec<u32>>,
        recording: RefCell<Option<Vec<u32>>>,
        spoil: std::cell::Cell<bool>,
        res: std::cell::Cell<u64>,
    }

    impl Fake {
        fn cmd(&self, c: u32) {
            self.log.borrow_mut().push(c);
            if let Some(r) = self.recording.borrow_mut().as_mut() {
                r.push(c);
            }
        }
    }

    impl Recorder for Fake {
        type Rec = Vec<u32>;
        fn generation(&self) -> (u64, u64) {
            (1, self.res.get())
        }
        fn begin(&self) -> bool {
            *self.recording.borrow_mut() = Some(Vec::new());
            true
        }
        fn end(&self) -> Option<Vec<u32>> {
            let r = self.recording.borrow_mut().take();
            r.filter(|_| !self.spoil.get())
        }
        fn replay(&self, r: &Vec<u32>) -> bool {
            self.log.borrow_mut().extend(r);
            true
        }
        fn difference(a: &Vec<u32>, b: &Vec<u32>) -> Option<usize> {
            (a != b).then(|| a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len())))
        }
        fn entries(r: &Vec<u32>) -> usize {
            r.len()
        }
        fn describe(_: &Vec<u32>, _: &Vec<u32>, _: usize) -> String {
            String::new()
        }
    }

    /// An equal key queues the recorded commands again (the draw closure does not run); a changed key, a changed generation, or a recording
    /// that was spoiled makes the commands again; no key draws live every time.
    #[test]
    fn equal_keys_replay_and_changed_ones_record_again() {
        let f = Fake::default();
        let cache: RefCell<Cache<Vec<u32>>> = RefCell::new(Cache::default());
        let frame = |k: Option<&[u64]>, tag: u32| {
            let mut ran = false;
            run_with(Some(&f), false, &cache, 0, k.map(key), || {
                ran = true;
                f.cmd(tag);
                f.cmd(tag + 1);
            });
            ran
        };
        assert!(frame(Some(&[1]), 10), "first time: made and recorded");
        assert!(!frame(Some(&[1]), 99), "the same key: replayed, the draw did not run");
        assert!(!frame(Some(&[1]), 99));
        assert_eq!(*f.log.borrow(), vec![10, 11, 10, 11, 10, 11], "the replay is the recorded commands");
        assert!(frame(Some(&[2]), 20), "a changed key: made again");
        assert!(!frame(Some(&[2]), 99));
        assert_eq!(f.log.borrow()[6..], [20, 21, 20, 21]);
        assert!(frame(Some(&[1]), 30), "the old key is gone: the last recording is the one kept");
        // a texture or list made or freed since: made again
        f.res.set(5);
        assert!(frame(Some(&[1]), 40));
        assert!(!frame(Some(&[1]), 99));
        // a recording that was spoiled is not kept: the next frame makes the commands again
        f.spoil.set(true);
        assert!(frame(Some(&[7]), 50));
        assert!(frame(Some(&[7]), 60), "nothing was kept");
        f.spoil.set(false);
        assert!(frame(Some(&[7]), 70));
        assert!(!frame(Some(&[7]), 99));
        // no key (a glint): always live, and the segments are independent
        assert!(frame(None, 80));
        assert!(frame(None, 90));
        let mut other = false;
        run_with(Some(&f), false, &cache, 1, Some(key(&[7])), || other = true);
        assert!(other, "segment 1 has its own recording");
    }

    /// The check mode makes the commands again for an equal key (the live ones are drawn) and compares them with the recording.
    #[test]
    fn the_check_mode_draws_live_and_counts_a_difference() {
        let f = Fake::default();
        let cache: RefCell<Cache<Vec<u32>>> = RefCell::new(Cache::default());
        let before = check_counts();
        let mut ran = 0;
        for tag in [1u32, 1, 2] {
            run_with(Some(&f), true, &cache, 2, Some(key(&[3])), || {
                ran += 1;
                f.cmd(tag);
            });
        }
        assert_eq!(ran, 3, "the live commands are what is drawn");
        let after = check_counts();
        assert_eq!((after.0 - before.0, after.1 - before.1), (2, 1), "two compared, the one with other commands differs");
    }

    /// With no emulator worker (a unit test, the GL renderer) every segment is drawn live, every time, key or not.
    #[test]
    fn without_a_worker_the_segment_is_drawn_live() {
        let cache = RefCell::new(Cache::default());
        let mut drawn = 0;
        for _ in 0..3 {
            run(&cache, 0, Some(key(&[1])), || drawn += 1);
            run(&cache, 1, None, || drawn += 1);
        }
        assert_eq!(drawn, 6);
    }
}
