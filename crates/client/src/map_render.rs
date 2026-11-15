//! Filled maps in the client: `MapRenderer.render` (the 128 x 128 colour texture from `SavedMapData.colors` through the
//! `MapColor` palette and the shade of each pixel, then the decorations from `map_icons.png`), the held map of
//! `ItemInHandRenderer.renderHand` (two arms holding the map over `map_background.png`), and the map in an item frame
//! (`ItemFrameRenderer.renderDisplayItem`, drawn by `vehicle_render`).
//!
//! The map's data is the client world's own (`World::maps`), filled only by the server's map packets 131 (`handleMapData` ->
//! `SavedMapData.update`): `FilledMapItem.tick` is `!isMultiplayer`, so the client never paints it. A map the client has no data of
//! (`getSavedMapData` is null on a client) draws only the background.

use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::world::MapData;
use render_gl::{gl, Texture};
use std::cell::RefCell;

const MAP_BACKGROUND: &str = "textures/map/map_background.png";
const MAP_ICONS: &str = "textures/map/map_icons.png";

/// `MapColor.BY_ID[id].color` for the 14 colours the array holds (ids 0 to 13; the rest of its 16 entries are null).
pub const PALETTE: [i32; 14] = [0, 8368696, 16247203, 10987431, 16711680, 10526975, 10987431, 31744, 16777215, 10791096, 12020271, 7368816, 4210943, 6837042];

/// The ARGB pixel of the map's colour byte `value` at texel `index` (`MapRenderer.render`'s loop body): an unpainted cell is a
/// faint black chequer (alpha 16 and 24), else the palette colour of `value / 4` scaled by the shade `value & 3`
/// (180, 220, 255, 220 of 255).
pub fn pixel(index: usize, value: u8) -> u32 {
    // (the colours are Java bytes: a negative one gives a negative id, an ArrayIndexOutOfBoundsException; an id past the palette is a null
    // `MapColor`: both throw in the original; a server's bad colour byte must not crash the client, the cell is drawn unpainted)
    let v = value as i8 as i32;
    let id = v / 4;
    if id == 0 || !(0..PALETTE.len() as i32).contains(&id) {
        return ((((index + index / 128) & 1) * 8 + 16) << 24) as u32;
    }
    let color = PALETTE[id as usize];
    let shade = v & 3;
    let mut m = 220;
    if shade == 2 {
        m = 255;
    }
    if shade == 0 {
        m = 180;
    }
    let r = (color >> 16 & 0xFF) * m / 255;
    let g = (color >> 8 & 0xFF) * m / 255;
    let b = (color & 0xFF) * m / 255;
    (0xFF000000u32 as i32 | r << 16 | g << 8 | b) as u32
}

/// All 16384 pixels of a map.
pub fn pixels(colors: &[u8]) -> Vec<u32> {
    (0..16384).map(|i| pixel(i, colors[i])).collect()
}

thread_local! {
    /// `MapRenderer.texture`: one 128 x 128 `DynamicTexture`, re-uploaded for each map drawn.
    static TEXTURE: RefCell<Option<Texture>> = const { RefCell::new(None) };
    /// MAP-TEX (Vulkan): a texture per map id, uploaded only when the map's colours change.
    static CACHE: RefCell<TexCache<Texture>> = RefCell::new(TexCache::new(CACHE_CAP));
    /// MAP-TEX: the stamp of each map's colours as the packet 131 handler last left them (`note_update`): (stamp, address of the colours).
    static STAMPS: RefCell<std::collections::HashMap<i32, (u64, usize)>> = RefCell::new(std::collections::HashMap::new());
}

/// `DynamicTexture.upload()`: the ARGB pixels as `GL_BGRA` / `GL_UNSIGNED_INT_8_8_8_8_REV`, bound.
fn upload(pixels: &[u32]) {
    TEXTURE.with(|t| {
        let tex = *t.borrow_mut().get_or_insert_with(|| Texture::blank(128, 128));
        tex.bind();
        upload_bound(pixels);
    });
}

/// The pixels into the bound 128 x 128 texture.
fn upload_bound(pixels: &[u32]) {
    unsafe {
        gl::TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 128, 128, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, pixels.as_ptr() as *const _);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// MAP-TEX (CLIENT-PLAN-2 item 3, Vulkan only). Vanilla's `MapRenderer` re-uploads one shared 128 x 128 texture for every map it draws, every frame.
// In the Vulkan emulator an upload to a texture the frame has already sampled ends the rendering scope (a GPU drain), copies 64 KB into the
// command queue and rebuilds the 16 384 pixels first: a wall of N maps costs N - 1 scope breaks a frame. Here each map id has a texture of its
// own and it is written only when the map's colours changed; the same pixels are sampled by the same draws in the same order. The OpenGL renderer
// (the parity path) keeps vanilla's per-draw upload. `MC_MAP_TEX=0` turns it off (an A/B knob); `MC_MAP_TEX_CHECK=1` hashes the colours at every
// draw and panics when a map's colours changed without a new stamp.

/// The most map textures kept (the least recently drawn goes first): 256 x 64 KiB.
const CACHE_CAP: usize = 256;

/// What a cached texture was made from: a stamp the packet handler gave the colours (`note_update`), or, for data nobody stamped (a scene's), their hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Stamp(u64),
    Hash(u64),
}

struct Entry<H> {
    handle: H,
    key: Key,
    /// The hash of the colours at the upload (only kept while `MC_MAP_TEX_CHECK` is on).
    checked: Option<u64>,
    used: u64,
}

/// What a lookup found.
#[derive(Debug, PartialEq, Eq)]
enum Probe<H> {
    /// The texture holds the colours: bind it.
    Hit(H),
    /// There is a texture for this map but it holds older colours: write them into it.
    Stale(H),
    /// No texture yet.
    Miss,
}

/// A texture handle per map id, least recently used out first (pure: the handles are made and deleted by the caller).
struct TexCache<H> {
    entries: std::collections::HashMap<i32, Entry<H>>,
    clock: u64,
    cap: usize,
}

impl<H: Copy> TexCache<H> {
    fn new(cap: usize) -> Self {
        Self { entries: std::collections::HashMap::new(), clock: 0, cap }
    }

    fn probe(&mut self, id: i32, key: Key) -> Probe<H> {
        self.clock += 1;
        match self.entries.get_mut(&id) {
            Some(e) => {
                e.used = self.clock;
                if e.key == key {
                    Probe::Hit(e.handle)
                } else {
                    Probe::Stale(e.handle)
                }
            }
            None => Probe::Miss,
        }
    }

    /// Records that map `id`'s texture `handle` holds the colours of `key`. Returns the textures to delete: the one this replaces, and the least
    /// recently used ones when there are more than the cap.
    fn store(&mut self, id: i32, key: Key, handle: H, checked: Option<u64>) -> Vec<H> {
        self.clock += 1;
        let mut gone = Vec::new();
        // (a refresh keeps its handle: the caller passes the same one, so the entry this replaces has nothing to delete)
        self.entries.insert(id, Entry { handle, key, checked, used: self.clock });
        while self.entries.len() > self.cap {
            let Some((&oldest, _)) = self.entries.iter().filter(|(k, _)| **k != id).min_by_key(|(_, e)| e.used) else { break };
            if let Some(e) = self.entries.remove(&oldest) {
                gone.push(e.handle);
            }
        }
        gone
    }

    /// Every handle, forgetting them (the world is gone).
    fn drain(&mut self) -> Vec<H> {
        self.entries.drain().map(|(_, e)| e.handle).collect()
    }
}

fn mt_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("MC_MAP_TEX").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false")))
}

fn mt_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_MAP_TEX_CHECK").is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true")))
}

/// A hash of a map's colours (FxHash-like over 8-byte words: about 2 microseconds for 16 KiB).
fn hash_colors(c: &[u8]) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ c.len() as u64;
    let (words, rest) = c.as_chunks::<8>();
    for w in words {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(*w)).wrapping_mul(K);
    }
    for &b in rest {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(K);
    }
    h
}

/// The packet 131 handler applied an update to map `id`'s data: its colours have a new stamp (nothing is written to the GPU here).
pub fn note_update(id: i32, data: &MapData) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let stamp = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    STAMPS.with(|s| s.borrow_mut().insert(id, (stamp, data.colors.as_ptr() as usize)));
}

/// The world is gone (a new game starts): the stamps and the textures go.
pub fn reset() {
    STAMPS.with(|s| s.borrow_mut().clear());
    for t in CACHE.with(|c| c.borrow_mut().drain()) {
        t.delete();
    }
}

/// The key of map `id`'s colours now: the stamp `note_update` gave this very data, else the hash of the colours.
fn key_of(id: i32, data: &MapData) -> Key {
    let ptr = data.colors.as_ptr() as usize;
    match STAMPS.with(|s| s.borrow().get(&id).copied()) {
        Some((stamp, at)) if at == ptr => Key::Stamp(stamp),
        _ => Key::Hash(hash_colors(&data.colors)),
    }
}

/// Binds the texture of map `id`, written first when it is new or its colours changed (the Vulkan path of [`render`]).
fn bind_cached(id: i32, data: &MapData) {
    let key = key_of(id, data);
    let check = mt_check();
    let fresh_hash = || hash_colors(&data.colors);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        match c.probe(id, key) {
            Probe::Hit(t) => {
                if check {
                    let now = fresh_hash();
                    let had = c.entries.get(&id).and_then(|e| e.checked);
                    assert!(had.is_none_or(|h| h == now), "MAP-TEX: map {id} changed its colours without a new stamp (hash {had:?} -> {now})");
                }
                t.bind();
            }
            Probe::Stale(t) => {
                t.bind();
                upload_bound(&pixels(&data.colors));
                c.store(id, key, t, check.then(fresh_hash));
            }
            Probe::Miss => {
                let t = Texture::blank(128, 128);
                t.bind();
                upload_bound(&pixels(&data.colors));
                for old in c.store(id, key, t, check.then(fresh_hash)) {
                    old.delete();
                }
                // (a deleted texture may have been the bound one: this one is)
                t.bind();
            }
        }
    });
}

/// The texture rectangle of a decoration icon (`type`: column `type % 4`, row `type / 4` of the 4 x 4 sheet).
pub fn icon_uv(kind: i32) -> (f32, f32, f32, f32) {
    ((kind % 4) as f32 / 4.0, (kind / 4) as f32 / 4.0, (kind % 4 + 1) as f32 / 4.0, (kind / 4 + 1) as f32 / 4.0)
}

/// `MapRenderer.render(player, textureManager, data)`: the colours as one quad over (0, 0)-(128, 128) at z -0.01 (blended
/// `ONE, ONE_MINUS_SRC_ALPHA`, no alpha test), then each decoration: a 2 x 2 quad of its icon at `(x / 2 + 64, z / 2 + 64)`,
/// turned by `rotation * 360 / 16`, scaled (4, 4, 3), a hair higher than the one before. `id` is the map's id (MAP-TEX: its texture).
pub fn render(ctx: &mut Ctx, id: i32, data: &MapData) {
    if mt_enabled() && crate::vk_backend::emu_active() {
        bind_cached(id, data);
    } else {
        upload(&pixels(&data.colors));
    }
    let (x, y, o) = (0.0f32, 0.0f32, 0.0f32);
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(1, 771);
        gl::Disable(gl::ALPHA_TEST);
    }
    let t = &mut ctx.tess;
    t.begin();
    t.vertex_uv((x + 0.0 + o) as f64, (y + 128.0 - o) as f64, -0.01f32 as f64, 0.0, 1.0);
    t.vertex_uv((x + 128.0 - o) as f64, (y + 128.0 - o) as f64, -0.01f32 as f64, 1.0, 1.0);
    t.vertex_uv((x + 128.0 - o) as f64, (y + 0.0 + o) as f64, -0.01f32 as f64, 1.0, 0.0);
    t.vertex_uv((x + 0.0 + o) as f64, (y + 0.0 + o) as f64, -0.01f32 as f64, 0.0, 0.0);
    t.end();
    unsafe {
        gl::Enable(gl::ALPHA_TEST);
        gl::Disable(gl::BLEND);
    }
    ctx.bind(MAP_ICONS);
    for (n, (_, d)) in data.decorations.iter().enumerate() {
        unsafe {
            gl::PushMatrix();
            gl::Translatef(x + d.x as f32 / 2.0 + 64.0, y + d.z as f32 / 2.0 + 64.0, -0.02);
            gl::Rotatef((d.rotation as i32 * 360) as f32 / 16.0, 0.0, 0.0, 1.0);
            gl::Scalef(4.0, 4.0, 3.0);
            gl::Translatef(-0.125, 0.125, 0.0);
        }
        let (u0, v0, u1, v1) = icon_uv(d.kind as i32);
        let z = (n as f32 * 0.001f32) as f64;
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(-1.0, 1.0, z, u0 as f64, v0 as f64);
        t.vertex_uv(1.0, 1.0, z, u1 as f64, v0 as f64);
        t.vertex_uv(1.0, -1.0, z, u1 as f64, v1 as f64);
        t.vertex_uv(-1.0, -1.0, z, u0 as f64, v1 as f64);
        t.end();
        unsafe { gl::PopMatrix() };
    }
}

/// The map's background: `map_background.png` under (-7, -7)-(135, 135), facing -z (normal (0, 0, -1)).
pub fn render_background(ctx: &mut Ctx) {
    ctx.bind(MAP_BACKGROUND);
    unsafe { gl::Normal3f(0.0, 0.0, -1.0) };
    let b = 7.0;
    let t = &mut ctx.tess;
    t.begin();
    t.vertex_uv(0.0 - b, 128.0 + b, 0.0, 0.0, 1.0);
    t.vertex_uv(128.0 + b, 128.0 + b, 0.0, 1.0, 1.0);
    t.vertex_uv(128.0 + b, 0.0 - b, 0.0, 1.0, 0.0);
    t.vertex_uv(0.0 - b, 0.0 - b, 0.0, 0.0, 0.0);
    t.end();
}

/// `ItemInHandRenderer`'s equip animation: the stack shown in the hand, its slot, `handHeight` and `lastHandHeight`.
#[derive(Default, Debug)]
pub struct HandState {
    pub item: Option<ItemStack>,
    pub slot: usize,
    pub height: f32,
    pub last_height: f32,
}

fn same_stack(a: &Option<ItemStack>, b: &Option<ItemStack>) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

impl HandState {
    /// `ItemInHandRenderer.onBlockUsed()` / `onItemUsed()`: the hand drops and comes up again.
    pub fn on_item_used(&mut self) {
        self.height = 0.0;
    }

    /// The stack in the hand was changed in place by the client's own `useOn` (flint and steel wears): Java still holds the very same
    /// object, so the hand does not re-equip. (A stack the server's slot packet replaces is another object: `tick` compares it.)
    pub fn adopt_in_place(&mut self, slot: usize, stack: &ItemStack) {
        if self.slot == slot && self.item.as_ref().is_some_and(|h| h.id == stack.id) {
            self.item = Some(stack.clone());
        }
    }

    /// `ItemInHandRenderer.tick()`: `handHeight` moves towards 1 (by at most 0.4) while the stack in the hand is the selected one
    /// (the same slot, or any slot with the same item and damage), towards 0 while it is not; below 0.1 the hand takes the new
    /// stack. (Java compares the stacks by identity: a stack that changed size is the same one, here the same item and damage.)
    pub fn tick(&mut self, selected: Option<&ItemStack>, slot: usize) {
        self.last_height = self.height;
        let selected = selected.cloned();
        // (identity: the same slot holding the same stack)
        let identical = self.slot == slot && same_stack(&selected, &self.item);
        let mut same = identical;
        if self.item.is_none() && selected.is_none() {
            same = true;
        }
        if let (Some(s), Some(h)) = (selected.as_ref(), self.item.as_ref()) {
            if !identical && s.id == h.id && s.metadata == h.metadata {
                self.item = Some(s.clone());
                same = true;
            }
        }
        let target = if same { 1.0f32 } else { 0.0 };
        self.height += (target - self.height).clamp(-0.4, 0.4);
        if self.height < 0.1 {
            self.item = selected;
            self.slot = slot;
        }
    }
}

/// `MathHelper.sqrt`: the float of the double root.
fn sqrt(x: f32) -> f32 {
    (x as f64).sqrt() as f32
}

/// What the held map's pose reads: `handHeight` (interpolated), the pitch of this frame and the swing progress.
#[derive(Clone, Copy, Debug)]
pub struct HandPose {
    pub height: f32,
    pub pitch: f32,
    pub swing: f32,
}

/// The two translations and rotations of `renderHand`'s map branch up to the arms: how far the map comes up as the head tilts.
/// Returns `(pitch_lift, translation)`: `var33` and the (x, y, z) of the first `glTranslatef`.
pub fn hand_lift(pose: &HandPose) -> (f32, (f32, f32, f32)) {
    use mc_core::math_helper::{cos, sin};
    let pi = std::f32::consts::PI;
    let swing = pose.swing;
    let var40 = sin(swing * pi);
    let var48 = sin(sqrt(swing) * pi);
    let var32 = (1.0 - pose.pitch / 45.0 + 0.1).clamp(0.0, 1.0);
    let var33 = -cos(var32 * pi) * 0.5 + 0.5;
    let _ = (var40, var48);
    (var33, (-var48 * 0.4, sin(sqrt(swing) * pi * 2.0) * 0.2, -var40 * 0.2))
}

/// `ItemInHandRenderer.renderHand`'s map branch: both arms of the player (the skin bound, `renderRightArm` twice, mirrored)
/// holding the map, which swings with the attack animation and rises while the head tilts down; the background and, when the
/// map's data is known, its colours and decorations.
pub fn render_held_map(ctx: &mut Ctx, pose: &HandPose, id: i32, data: Option<&MapData>) {
    use mc_core::math_helper::sin;
    let pi = std::f32::consts::PI;
    let scale = 0.8f32;
    let (lift, (tx, ty, tz)) = hand_lift(pose);
    unsafe {
        gl::PushMatrix();
        gl::Translatef(tx, ty, tz);
        gl::Translatef(0.0, 0.0f32 - (1.0 - pose.height) * 1.2 - lift * 0.5 + 0.04, -0.9 * scale);
        gl::Rotatef(90.0, 0.0, 1.0, 0.0);
        gl::Rotatef(lift * -85.0, 0.0, 0.0, 1.0);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
    }
    crate::entity_render::bind_local_skin(ctx);
    for k in 0..2 {
        let side = (k * 2 - 1) as f32;
        unsafe {
            gl::PushMatrix();
            gl::Translatef(-0.0, -0.6, 1.1 * side);
            gl::Rotatef(-45.0 * side, 1.0, 0.0, 0.0);
            gl::Rotatef(-90.0, 0.0, 0.0, 1.0);
            gl::Rotatef(59.0, 0.0, 0.0, 1.0);
            gl::Rotatef(-65.0 * side, 0.0, 1.0, 0.0);
            gl::Scalef(1.0, 1.0, 1.0);
        }
        crate::entity_render::render_right_arm(ctx);
        unsafe { gl::PopMatrix() };
    }
    let var42 = pose.swing;
    let var48 = sin(var42 * var42 * pi);
    let var57 = sin(sqrt(var42) * pi);
    unsafe {
        gl::Rotatef(-var48 * 20.0, 0.0, 1.0, 0.0);
        gl::Rotatef(-var57 * 20.0, 0.0, 0.0, 1.0);
        gl::Rotatef(-var57 * 80.0, 1.0, 0.0, 0.0);
        let s = 0.38f32;
        gl::Scalef(s, s, s);
        gl::Rotatef(90.0, 0.0, 1.0, 0.0);
        gl::Rotatef(180.0, 0.0, 0.0, 1.0);
        gl::Translatef(-1.0, -1.0, 0.0);
        let s = 0.015625f32;
        gl::Scalef(s, s, s);
    }
    render_background(ctx);
    if let Some(d) = data {
        render(ctx, id, d);
    }
    unsafe { gl::PopMatrix() };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_data(fill: impl Fn(usize) -> u8) -> MapData {
        let mut m = mc_core::world::World::new(true).client_map_data(0).clone();
        for (i, c) in m.colors.iter_mut().enumerate() {
            *c = fill(i);
        }
        m
    }

    /// MAP-TEX's cache: a map's texture is a hit while its key holds, stale (to be written again, in place) when the key moved, absent before its
    /// first draw; the least recently drawn one goes first when there are more than the cap, never the one just stored; draining gives them all.
    #[test]
    fn the_cache_hits_goes_stale_and_evicts_the_least_recently_drawn() {
        let mut c: TexCache<u32> = TexCache::new(3);
        assert_eq!(c.probe(7, Key::Stamp(1)), Probe::Miss);
        assert!(c.store(7, Key::Stamp(1), 70, None).is_empty());
        assert_eq!(c.probe(7, Key::Stamp(1)), Probe::Hit(70));
        // the colours changed: the same texture, written again
        assert_eq!(c.probe(7, Key::Stamp(2)), Probe::Stale(70));
        assert!(c.store(7, Key::Stamp(2), 70, None).is_empty());
        assert_eq!(c.probe(7, Key::Stamp(2)), Probe::Hit(70));
        // a hash key is another key than a stamp, even of the same number
        assert_eq!(c.probe(7, Key::Hash(2)), Probe::Stale(70));
        for (id, h) in [(8, 80), (9, 90)] {
            assert_eq!(c.probe(id, Key::Hash(5)), Probe::Miss);
            assert!(c.store(id, Key::Hash(5), h, None).is_empty());
        }
        // 7 was drawn before 8 and 9; with 7 drawn again the oldest is 8
        assert_eq!(c.probe(7, Key::Stamp(2)), Probe::Hit(70));
        assert_eq!(c.probe(10, Key::Hash(5)), Probe::Miss);
        assert_eq!(c.store(10, Key::Hash(5), 100, None), vec![80]);
        assert_eq!(c.probe(8, Key::Hash(5)), Probe::Miss);
        // a cap of 1 keeps the map just stored
        let mut one: TexCache<u32> = TexCache::new(1);
        assert!(one.store(1, Key::Stamp(1), 10, None).is_empty());
        assert_eq!(one.store(2, Key::Stamp(1), 20, None), vec![10]);
        assert_eq!(one.probe(2, Key::Stamp(1)), Probe::Hit(20));
        let mut all = c.drain();
        all.sort_unstable();
        assert_eq!(all, vec![70, 90, 100]);
        assert_eq!(c.probe(7, Key::Stamp(2)), Probe::Miss);
    }

    /// The hash tells colours apart: every single byte of the 16 KiB counts, and the same colours give the same hash.
    #[test]
    fn the_hash_sees_every_byte() {
        let base = vec![0u8; 16384];
        let h0 = hash_colors(&base);
        assert_eq!(h0, hash_colors(&vec![0u8; 16384]));
        for at in [0usize, 1, 7, 8, 127, 128, 8191, 16383] {
            let mut b = base.clone();
            b[at] = 4;
            assert_ne!(hash_colors(&b), h0, "byte {at}");
        }
        // (a length that is no multiple of 8: the tail counts, and the length does)
        assert_ne!(hash_colors(&[1, 2, 3]), hash_colors(&[1, 2, 4]));
        assert_ne!(hash_colors(&[1, 2, 3]), hash_colors(&[1, 2, 3, 0]));
    }

    /// A map's key is the stamp the packet handler gave this very data; data nobody stamped, or another allocation (a new world's map of the same
    /// id), is keyed by its colours, so a stale stamp can never show the wrong texture.
    #[test]
    fn a_stamp_belongs_to_the_data_it_was_given_for() {
        reset();
        let a = map_data(|i| (i % 50) as u8);
        let key0 = key_of(5, &a);
        assert!(matches!(key0, Key::Hash(_)));
        note_update(5, &a);
        let k1 = key_of(5, &a);
        assert!(matches!(k1, Key::Stamp(_)));
        assert_eq!(k1, key_of(5, &a), "unchanged: the same key");
        note_update(5, &a);
        assert_ne!(k1, key_of(5, &a), "another update: another stamp");
        // another allocation with the same id: hashed, not the old stamp
        let b = map_data(|i| (i % 40) as u8);
        assert_ne!(a.colors.as_ptr(), b.colors.as_ptr());
        assert!(matches!(key_of(5, &b), Key::Hash(_)));
        assert_ne!(key_of(5, &b), key_of(5, &a));
        // the same colours in another allocation hash the same
        let c = map_data(|i| (i % 50) as u8);
        assert_eq!(key_of(6, &c), key_of(6, &c));
        assert_eq!(hash_colors(&a.colors), hash_colors(&c.colors));
        reset();
        assert!(matches!(key_of(5, &a), Key::Hash(_)), "a new game forgets the stamps");
    }

    /// A stack worn in place by the client's own `useOn` (flint and steel) is the same object for the hand: no re-equip. A stack in another
    /// slot or of another item is not adopted.
    #[test]
    fn a_stack_worn_in_place_does_not_make_the_hand_dip() {
        let mut h = HandState::default();
        let fresh = ItemStack::new(259, 1, 0);
        for _ in 0..4 {
            h.tick(Some(&fresh), 0);
        }
        assert_eq!(h.height, 1.0);
        let worn = ItemStack::new(259, 1, 1);
        h.adopt_in_place(0, &worn);
        h.tick(Some(&worn), 0);
        assert_eq!(h.height, 1.0, "the damage changed in place: still the held stack");
        // the same change arriving from the server (a different object) lowers the hand
        let mut g = HandState::default();
        for _ in 0..4 {
            g.tick(Some(&fresh), 0);
        }
        g.tick(Some(&worn), 0);
        assert!(g.height < 1.0);
        // another slot or another item is not adopted
        let mut k = HandState::default();
        for _ in 0..4 {
            k.tick(Some(&fresh), 0);
        }
        k.adopt_in_place(1, &worn);
        k.tick(Some(&worn), 0);
        assert!(k.height < 1.0, "the slot differs");
        let mut m = HandState::default();
        for _ in 0..4 {
            m.tick(Some(&fresh), 0);
        }
        m.adopt_in_place(0, &ItemStack::new(267, 1, 1));
        m.tick(Some(&ItemStack::new(267, 1, 1)), 0);
        assert!(m.height < 1.0, "another item");
    }

    /// `MapRenderer.render`'s pixel for every kind of colour byte: nothing (a chequer of alpha 16 / 24), and the palette entry at
    /// the four shades (180, 220, 255, 220 of 255).
    #[test]
    fn pixels_follow_the_palette_and_shade() {
        assert_eq!(pixel(0, 0), 16 << 24);
        assert_eq!(pixel(1, 0), 24 << 24);
        // the next row starts with the other phase: (index + index / 128) & 1
        assert_eq!(pixel(128, 0), 24 << 24);
        assert_eq!(pixel(129, 0), 16 << 24);
        // grass (8368696 = 0x7FB238): id 1, shades 0..3 are 4..7
        let g = (0x7F, 0xB2, 0x38);
        let rgb = |v: u32| (v >> 16 & 0xFF, v >> 8 & 0xFF, v & 0xFF);
        for (value, m) in [(4u8, 180u32), (5, 220), (6, 255), (7, 220)] {
            let p = pixel(0, value);
            assert_eq!(p >> 24, 0xFF);
            assert_eq!(rgb(p), (g.0 * m / 255, g.1 * m / 255, g.2 * m / 255), "value {value}");
        }
        // water (4210943 = 0x4040FF): id 12, shade 2 is the plain colour
        assert_eq!(pixel(5, 12 * 4 + 2), 0xFF4040FF);
        // the last colour the table has
        assert_eq!(rgb(pixel(0, 13 * 4 + 2)), (0x68, 0x53, 0x32));
    }

    /// A colour byte past the palette (an `ArrayIndexOutOfBoundsException` or a null `MapColor` in the original) is drawn as an unpainted
    /// cell, not a crash (crash audit 1115 #5).
    #[test]
    fn an_unknown_colour_is_drawn_unpainted() {
        for v in [14 * 4, 15 * 4 + 1, 100, 127, 0x80, 0xFF] {
            assert_eq!(pixel(0, v), pixel(0, 0), "colour byte {v}");
        }
    }

    /// The icon sheet is 4 x 4: type 0 is the white arrow, 1 the green frame marker, 6 the "off the edge" marker.
    #[test]
    fn decoration_icons() {
        assert_eq!(icon_uv(0), (0.0, 0.0, 0.25, 0.25));
        assert_eq!(icon_uv(1), (0.25, 0.0, 0.5, 0.25));
        assert_eq!(icon_uv(6), (0.5, 0.25, 0.75, 0.5));
    }

    /// The equip animation: a new item lowers the hand (1 -> 0.6 -> 0.2 -> 0) and the hand takes it below 0.1, then rises again
    /// (0.4, 0.8, 1); another slot with the same item does not.
    #[test]
    fn the_hand_is_lowered_for_a_new_item() {
        let map = |meta: i32| Some(ItemStack::new(358, 1, meta));
        let mut h = HandState { item: map(0), slot: 0, height: 1.0, last_height: 1.0 };
        h.tick(map(0).as_ref(), 0);
        assert_eq!(h.height, 1.0);
        // another slot, the same map: nothing happens
        h.tick(map(0).as_ref(), 3);
        assert_eq!((h.height, h.last_height), (1.0, 1.0));
        // another map (damage is the map's id): lowered, swapped below 0.1, raised
        let mut heights = Vec::new();
        for _ in 0..6 {
            h.tick(map(1).as_ref(), 3);
            heights.push((h.height * 10.0).round() as i32);
        }
        assert_eq!(heights, [6, 2, 0, 4, 8, 10]);
        assert_eq!(h.item.as_ref().map(|s| s.metadata), Some(1));
        // the same item changing size keeps the hand where it is
        let mut stack = ItemStack::new(1, 5, 0);
        let mut h = HandState { item: Some(stack.clone()), slot: 2, height: 1.0, last_height: 1.0 };
        stack.size = 4;
        h.tick(Some(&stack), 2);
        assert_eq!(h.height, 1.0);
        assert_eq!(h.item.as_ref().map(|s| s.size), Some(4));
        // empty hands stay up
        let mut h = HandState { height: 1.0, ..Default::default() };
        h.tick(None, 0);
        assert_eq!(h.height, 1.0);
    }

    /// The held map is tucked away (`var33` 1: dropped half a unit and turned 85 degrees) while the head is level or up and
    /// raised into reading position (0) once it tilts down 50 degrees; a swing in progress pulls it in (x, z negative).
    #[test]
    fn the_held_map_is_raised_as_the_head_tilts_down() {
        let at = |pitch: f32, swing: f32| hand_lift(&HandPose { height: 1.0, pitch, swing });
        assert_eq!(at(0.0, 0.0).0, 1.0);
        let (down, up) = (at(60.0, 0.0).0, at(-30.0, 0.0).0);
        assert!(down < 0.001 && up > 0.999, "{down} {up}");
        let mid = at(22.5, 0.0).0;
        assert!(mid > 0.1 && mid < 0.9, "{mid}");
        let (_, (x, _, z)) = at(0.0, 0.5);
        assert!(x < 0.0 && z < 0.0, "{x} {z}");
        assert_eq!(at(0.0, 0.0).1, (0.0, 0.0, 0.0));
    }
}
