//! SOD-8 (`docs/research/SODIUM_PLAN.md`, X1): animated sprites uploaded only when something drawn uses them. **Not vanilla**: an extension
//! of the performance layer. Vanilla's `TextureAtlas.bindAndTick` ticks every animated sprite and uploads a changed frame at once
//! (`glTexSubImage2D`); here every sprite still ticks (so the animation phase is vanilla's: the frame a sprite shows at any tick is the one
//! vanilla shows), but the frame is only written to a texture just before a draw that samples that sprite.
//!
//! The textures a frame can sample a block-atlas sprite from, and where each is made current:
//! - **The terrain** (the native Vulkan terrain's own atlas image, or the GL texture for the display lists): the mesher reports per section
//!   and layer which animated sprites its quads sample ([`AnimGrid::scan`], a bit per animator slot); `WorldRenderer::render_pass` folds the
//!   bits of the sections it draws and brings those sprites up to date before the pass is recorded.
//! - **The GL atlas texture** (entities, the hand's overlays, particles, the destroy and portal overlays): every draw that binds it calls
//!   [`use_gl_name`] (a sprite it knows) or [`use_gl_all`] first.
//! - **The context's copies** for the GUI, the held block and the items atlas (`Ctx::bind_atlas_sprite`): brought up to date by the sprite
//!   name the caller asks the coordinates of (`Ctx::sync_lazy_sprite`).
//!
//! The lazy uploads are switched on and off while the game runs: [`enable`] seeds the trackers from the animator (everything current),
//! switching off first brings every destination up to date (the caller does it).
//!
//! The upload counters ([`Stats`]) count the eager path as well, so the two can be compared.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use render_gl::{TessBuffer, Texture};

use crate::atlas::Atlas;

/// The mask of "every animated sprite" (a section whose sprites are not known, a draw that may sample any block sprite).
pub const ALL: u64 = u64::MAX;

/// Whether the Vulkan renderer starts with the lazy uploads on when `MC_LAZY_ANIMATION` does not say (the GL renderer always starts with them off:
/// it runs vanilla's call sequence).
pub const DEFAULT_ON_VULKAN: bool = true;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether the lazy uploads are on for this run (the mesher reads it to decide whether to scan; the game follows it every frame).
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Sets the switch for the whole run (start-up; the benchmark and the differential run toggle it).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// `MC_LAZY_ANIMATION` (`on`/`1`/`true`/`yes`, `off`/`0`/`false`/`no`); anything else or absent is `default`.
pub fn parse(env: Option<&str>, default: bool) -> bool {
    match env.map(|t| t.trim().to_ascii_lowercase()).as_deref() {
        Some("on" | "1" | "true" | "yes") => true,
        Some("off" | "0" | "false" | "no") => false,
        _ => default,
    }
}

// ---- upload counters

static GL_BYTES: AtomicU64 = AtomicU64::new(0);
static GL_COPIES: AtomicU64 = AtomicU64::new(0);
static TERRAIN_BYTES: AtomicU64 = AtomicU64::new(0);
static TERRAIN_COPIES: AtomicU64 = AtomicU64::new(0);
static CTX_BYTES: AtomicU64 = AtomicU64::new(0);
static CTX_COPIES: AtomicU64 = AtomicU64::new(0);

/// The bytes and copies written to the three kinds of destination since the start: the GL atlas texture, the native terrain's atlas
/// image, the context's copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub gl_bytes: u64,
    pub gl_copies: u64,
    pub terrain_bytes: u64,
    pub terrain_copies: u64,
    pub ctx_bytes: u64,
    pub ctx_copies: u64,
}

impl Stats {
    pub fn total_bytes(&self) -> u64 {
        self.gl_bytes + self.terrain_bytes + self.ctx_bytes
    }

    pub fn total_copies(&self) -> u64 {
        self.gl_copies + self.terrain_copies + self.ctx_copies
    }

    /// `self - earlier`.
    pub fn since(&self, earlier: &Stats) -> Stats {
        Stats {
            gl_bytes: self.gl_bytes - earlier.gl_bytes,
            gl_copies: self.gl_copies - earlier.gl_copies,
            terrain_bytes: self.terrain_bytes - earlier.terrain_bytes,
            terrain_copies: self.terrain_copies - earlier.terrain_copies,
            ctx_bytes: self.ctx_bytes - earlier.ctx_bytes,
            ctx_copies: self.ctx_copies - earlier.ctx_copies,
        }
    }
}

pub fn stats() -> Stats {
    Stats {
        gl_bytes: GL_BYTES.load(Ordering::Relaxed),
        gl_copies: GL_COPIES.load(Ordering::Relaxed),
        terrain_bytes: TERRAIN_BYTES.load(Ordering::Relaxed),
        terrain_copies: TERRAIN_COPIES.load(Ordering::Relaxed),
        ctx_bytes: CTX_BYTES.load(Ordering::Relaxed),
        ctx_copies: CTX_COPIES.load(Ordering::Relaxed),
    }
}

/// A frame of `texels` texels went to the GL atlas texture.
pub fn count_gl(texels: usize) {
    GL_BYTES.fetch_add(texels as u64 * 4, Ordering::Relaxed);
    GL_COPIES.fetch_add(1, Ordering::Relaxed);
}

/// A frame of `texels` texels went to the native terrain's atlas image.
pub fn count_terrain(texels: usize) {
    TERRAIN_BYTES.fetch_add(texels as u64 * 4, Ordering::Relaxed);
    TERRAIN_COPIES.fetch_add(1, Ordering::Relaxed);
}

/// A frame of `texels` texels went to one of the context's atlas copies.
pub fn count_ctx(texels: usize) {
    CTX_BYTES.fetch_add(texels as u64 * 4, Ordering::Relaxed);
    CTX_COPIES.fetch_add(1, Ordering::Relaxed);
}

// ---- the mesher's side: which animated sprites do a section's quads sample

/// `GL_QUADS`.
const GL_QUADS: u32 = 7;
const NONE: u8 = u8::MAX;
/// The most cells the grid may have; a bigger atlas than that is scanned as "every sprite" (always correct).
const MAX_CELLS: i64 = 1 << 22;

/// The animated sprites of an atlas on a grid, to tell which of them a quad samples. The bit of an animated sprite is its slot in the
/// atlas animator (the order of `AtlasAnimator::new`), limited to 63: every slot from 63 on shares bit 63.
pub struct AnimGrid {
    /// The cell size in texels: a divisor of the place and size of every animated sprite, so a cell lies wholly in one animated sprite or in none.
    cell: i32,
    cols: i32,
    rows: i32,
    /// Per cell, the bit of the animated sprite it lies in, [`NONE`] where there is none.
    bit: Vec<u8>,
    width: f32,
    height: f32,
    /// No animated sprite at all.
    empty: bool,
    /// Too many cells: every quad stands for every sprite.
    all: bool,
}

fn gcd(a: i32, b: i32) -> i32 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

impl AnimGrid {
    pub fn build(atlas: &Atlas) -> AnimGrid {
        let animated: Vec<&crate::atlas::Sprite> = atlas.sprites.iter().filter(|s| s.anim.is_some()).collect();
        if animated.is_empty() {
            return AnimGrid { cell: 1, cols: 0, rows: 0, bit: Vec::new(), width: 1.0, height: 1.0, empty: true, all: false };
        }
        let cell = animated.iter().fold(0, |g, s| gcd(gcd(gcd(g, s.x), gcd(s.y, s.width)), s.height)).max(1);
        let (cols, rows) = ((atlas.width + cell - 1) / cell, (atlas.height + cell - 1) / cell);
        let mut grid = AnimGrid { cell, cols, rows, bit: Vec::new(), width: atlas.width as f32, height: atlas.height as f32, empty: false, all: false };
        if i64::from(cols) * i64::from(rows) > MAX_CELLS {
            grid.all = true;
            return grid;
        }
        grid.bit = vec![NONE; (cols * rows) as usize];
        for (k, s) in animated.iter().enumerate() {
            let b = k.min(63) as u8;
            for cy in s.y / cell..(s.y + s.height) / cell {
                for cx in s.x / cell..(s.x + s.width) / cell {
                    if cx < cols && cy < rows {
                        grid.bit[(cy * cols + cx) as usize] = b;
                    }
                }
            }
        }
        grid
    }

    /// The bits of the animated sprites that the texels `x0..=x1` by `y0..=y1` (atlas texels, clamped to the atlas) touch.
    fn mask_of_texels(&self, x0: i32, x1: i32, y0: i32, y1: i32) -> u64 {
        let (cx0, cx1) = (x0.max(0) / self.cell, (x1.min(self.cols * self.cell - 1)).max(0) / self.cell);
        let (cy0, cy1) = (y0.max(0) / self.cell, (y1.min(self.rows * self.cell - 1)).max(0) / self.cell);
        let mut mask = 0u64;
        for cy in cy0..=cy1.min(self.rows - 1) {
            for cx in cx0..=cx1.min(self.cols - 1) {
                let b = self.bit[(cy * self.cols + cx) as usize];
                if b != NONE {
                    mask |= 1 << b;
                }
            }
        }
        mask
    }

    /// The animated sprites the quads of a terrain batch sample, as a bit mask ([`ALL`] where that cannot be told). A quad samples the texels
    /// from the one under its smallest texture coordinate to the one under its largest (nearest filtering; the caller widens the answer when
    /// the atlas has mip levels).
    pub fn scan(&self, b: &TessBuffer) -> u64 {
        if self.empty || b.vertex_count <= 0 {
            return 0;
        }
        if self.all || b.mode != GL_QUADS || b.vertex_count % 4 != 0 || b.data.len() < b.vertex_count as usize * 8 {
            return ALL;
        }
        if !b.textured {
            // (texture coordinate (0, 0) for every vertex)
            return self.mask_of_texels(0, 0, 0, 0);
        }
        let mut mask = 0u64;
        let mut last = (i32::MIN, 0, 0, 0);
        for quad in b.data[..b.vertex_count as usize * 8].as_chunks::<32>().0 {
            let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for v in quad.as_chunks::<8>().0 {
                let (u, w) = (f32::from_bits(v[3]), f32::from_bits(v[4]));
                u0 = u0.min(u);
                u1 = u1.max(u);
                v0 = v0.min(w);
                v1 = v1.max(w);
            }
            // (a coordinate outside the atlas wraps: every sprite)
            if !(u0 >= 0.0 && u1 <= 1.0 && v0 >= 0.0 && v1 <= 1.0) {
                return ALL;
            }
            // (a thousandth of a texel of slack either side: the coordinates are inset by a hundredth of one, this only guards the rounding)
            let tx = |t: f32, size: f32, plus: f64| (f64::from(t) * f64::from(size) + plus).floor() as i32;
            let (x0, x1) = (tx(u0, self.width, -0.001), tx(u1, self.width, 0.001));
            let (y0, y1) = (tx(v0, self.height, -0.001), tx(v1, self.height, 0.001));
            let cells = (x0.max(0) / self.cell, x1.max(0) / self.cell, y0.max(0) / self.cell, y1.max(0) / self.cell);
            if cells == (last.0, last.1, last.2, last.3) {
                continue;
            }
            last = cells;
            mask |= self.mask_of_texels(x0, x1, y0, y1);
            if mask == ALL {
                break;
            }
        }
        mask
    }
}

// ---- the game's side: what each destination holds

/// What the thread's textures hold of the animated sprites of the blocks atlas.
#[derive(Default)]
struct Hub {
    on: bool,
    atlas: Option<Arc<Atlas>>,
    /// The GL atlas texture.
    tex: Option<Texture>,
    /// Per animator slot: the sprite, the strip frame the animation shows, the frame in the GL texture, the frame in the terrain's image.
    sprite: Vec<usize>,
    shown: Vec<usize>,
    gl: Vec<usize>,
    terrain: Vec<usize>,
}

thread_local! {
    static HUB: RefCell<Hub> = RefCell::new(Hub::default());
    /// `Hub::on`, readable without the borrow (every draw site asks).
    static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread's game runs the lazy uploads now (the hub is set up).
pub fn active() -> bool {
    ON.with(|o| o.get())
}

/// Starts the lazy uploads: `frames` are the animator's `(sprite index, strip frame)` for every slot (see `AtlasAnimator::strip_frames`).
/// With `current` every destination holds those frames already (the eager path kept them so); else they hold the first frames
/// (a texture just made).
pub fn enable(atlas: Arc<Atlas>, tex: Texture, frames: &[(usize, usize)], current: bool) {
    HUB.with(|h| {
        let mut h = h.borrow_mut();
        h.atlas = Some(atlas);
        h.tex = Some(tex);
        h.sprite = frames.iter().map(|f| f.0).collect();
        h.shown = frames.iter().map(|f| f.1).collect();
        let held: Vec<usize> = if current { h.shown.clone() } else { vec![0; frames.len()] };
        h.gl = held.clone();
        h.terrain = held;
        h.on = true;
    });
    ON.with(|o| o.set(true));
}

/// Stops the lazy uploads (the caller has brought every destination up to date: [`flush_all_gl`], [`take_terrain`]).
pub fn disable() {
    HUB.with(|h| *h.borrow_mut() = Hub::default());
    ON.with(|o| o.set(false));
}

/// [`disable`] when the hub is bound to the GL atlas texture `tex` (its world renderer is gone): a newer game's hub is left alone.
pub fn disable_for(tex: Texture) {
    if HUB.with(|h| h.borrow().tex == Some(tex)) {
        disable();
    }
}

/// The GL atlas texture was made again from the first frames (and the terrain's image fed again): `tex` is the new texture, both
/// destinations hold frame 0 of everything, and what the animation shows now is pending.
pub fn refed(tex: Texture) {
    HUB.with(|h| {
        let mut h = h.borrow_mut();
        if !h.on {
            return;
        }
        h.tex = Some(tex);
        let n = h.shown.len();
        h.gl = vec![0; n];
        h.terrain = vec![0; n];
    });
}

/// A new stitch (a resource reload): the atlas, and the animator that starts over (`frames`, all at frame 0); `tex` is the new texture.
pub fn new_atlas(atlas: Arc<Atlas>, tex: Texture, frames: &[(usize, usize)]) {
    HUB.with(|h| {
        let mut h = h.borrow_mut();
        if !h.on {
            return;
        }
        h.atlas = Some(atlas);
        h.tex = Some(tex);
        h.sprite = frames.iter().map(|f| f.0).collect();
        h.shown = frames.iter().map(|f| f.1).collect();
        h.gl = vec![0; frames.len()];
        h.terrain = vec![0; frames.len()];
    });
}

/// A tick moved the animation: `(sprite index, strip frame)` for the sprites that show another frame now.
pub fn note_shown(changed: &[(usize, usize)]) {
    HUB.with(|h| {
        let mut h = h.borrow_mut();
        if !h.on {
            return;
        }
        for &(sprite, frame) in changed {
            if let Some(k) = h.sprite.iter().position(|&s| s == sprite) {
                h.shown[k] = frame;
            }
        }
    });
}

/// The slots a mask stands for, with the work `f` does on each of them that is behind in the destination `which` (0 GL, 1 terrain).
fn behind(h: &Hub, mask: u64, which: usize) -> Vec<usize> {
    let held = if which == 0 { &h.gl } else { &h.terrain };
    (0..h.shown.len()).filter(|&k| mask & (1u64 << k.min(63)) != 0 && h.shown[k] != held[k]).collect()
}

/// Brings the sprites of `mask` up to date in the GL atlas texture. Call before the draw that samples them (and before the draw's own
/// `glBindTexture` of the atlas: this binds it).
pub fn use_gl_mask(mask: u64) {
    if !active() || mask == 0 {
        return;
    }
    HUB.with(|h| {
        let mut h = h.borrow_mut();
        let slots = behind(&h, mask, 0);
        if slots.is_empty() {
            return;
        }
        let (Some(atlas), Some(tex)) = (h.atlas.clone(), h.tex) else { return };
        tex.bind();
        for k in slots {
            let s = &atlas.sprites[h.sprite[k]];
            crate::atlas::upload_sub(&s.frames[h.shown[k]], s.width, s.height, s.x, s.y);
            count_gl(s.frames[h.shown[k]].len());
            h.gl[k] = h.shown[k];
        }
    });
}

/// The bits of the animated sprites among the blocks-atlas sprites called `names` (`None` and a name the atlas does not have: not animated).
pub fn mask_of_names<'a>(names: impl Iterator<Item = Option<&'a str>>) -> u64 {
    if !active() {
        return 0;
    }
    HUB.with(|h| {
        let h = h.borrow();
        let Some(atlas) = h.atlas.as_ref() else { return ALL };
        let (mut mask, mut last) = (0u64, std::ptr::null::<u8>());
        for name in names.flatten() {
            // (the particles of one break share one name: the lookup is made once for a run)
            if std::ptr::eq(name.as_ptr(), last) {
                continue;
            }
            last = name.as_ptr();
            if let Some(k) = atlas.sprite_index(name).and_then(|i| h.sprite.iter().position(|&s| s == i)) {
                mask |= 1u64 << k.min(63);
            }
        }
        mask
    })
}

/// [`use_gl_mask`] of every animated sprite: a draw that may sample any block sprite.
pub fn use_gl_all() {
    use_gl_mask(ALL);
}

/// [`use_gl_mask`] of the sprite called `name` (a sprite that is not animated: nothing).
pub fn use_gl_name(name: &str) {
    if !active() {
        return;
    }
    let mask = HUB.with(|h| {
        let h = h.borrow();
        let atlas = h.atlas.as_ref()?;
        let i = atlas.sprite_index(name)?;
        let k = h.sprite.iter().position(|&s| s == i)?;
        Some(1u64 << k.min(63))
    });
    if let Some(m) = mask {
        use_gl_mask(m);
    }
}

/// Brings every sprite up to date in the GL texture (switching the lazy uploads off, or a texture that is read back).
pub fn flush_all_gl() {
    use_gl_mask(ALL);
}

/// The bits of the animated sprites that the terrain's image (`native`) or the GL texture is behind with.
pub fn pending_mask(native: bool) -> u64 {
    if !active() {
        return 0;
    }
    HUB.with(|h| {
        let h = h.borrow();
        let held = if native { &h.terrain } else { &h.gl };
        (0..h.shown.len()).filter(|&k| h.shown[k] != held[k]).fold(0u64, |m, k| m | (1u64 << k.min(63)))
    })
}

/// The sprites of `mask` that the terrain's image is behind with, as `(sprite index, strip frame)`; the caller hands them to the sink
/// (`WorldRenderer::atlas_sprites_changed`). The terrain counts as up to date with them.
pub fn take_terrain(mask: u64) -> Vec<(usize, usize)> {
    if !active() || mask == 0 {
        return Vec::new();
    }
    HUB.with(|h| {
        let mut h = h.borrow_mut();
        let slots = behind(&h, mask, 1);
        let mut out = Vec::with_capacity(slots.len());
        for k in slots {
            out.push((h.sprite[k], h.shown[k]));
            h.terrain[k] = h.shown[k];
        }
        out
    })
}

/// The atlas the lazy uploads read the frames from.
pub fn atlas() -> Option<Arc<Atlas>> {
    HUB.with(|h| h.borrow().atlas.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::{Atlas, Sprite, SpriteAnim};

    fn animated(name: &str, x: i32, y: i32, size: i32) -> Sprite {
        let mut s = Sprite::test_sprite(name, x, y, size);
        s.anim = Some(SpriteAnim { index: vec![0, 1], time: vec![-1, -1], default_time: 1, explicit: false });
        s
    }

    /// 64 x 64 atlas of 16 x 16 tiles: still (0,0), water (16,0) animated, lava (32,16) animated, stone (48,48).
    fn atlas() -> Atlas {
        Atlas::test_atlas(64, 64, vec![Sprite::test_sprite("still", 0, 0, 16), animated("water", 16, 0, 16), animated("lava", 32, 16, 16), Sprite::test_sprite("stone", 48, 48, 16)])
    }

    fn quad(u: [f32; 4], v: [f32; 4]) -> TessBuffer {
        let mut data = Vec::new();
        for i in 0..4 {
            data.extend_from_slice(&[0, 0, 0, u[i].to_bits(), v[i].to_bits(), 0, 0, 0]);
        }
        TessBuffer { data, vertex_count: 4, mode: GL_QUADS, textured: true, colored: false, has_brightness: false, has_normals: false }
    }

    /// A quad over one sprite's rectangle (inset like the atlas does) marks that sprite's bit and no other.
    #[test]
    fn a_quad_marks_the_sprite_it_samples() {
        let g = AnimGrid::build(&atlas());
        let inset = 0.01 / 64.0;
        let rect = |x: i32, y: i32| quad([x as f32 / 64.0 + inset, (x + 16) as f32 / 64.0 - inset, (x + 16) as f32 / 64.0 - inset, x as f32 / 64.0 + inset], [y as f32 / 64.0 + inset, y as f32 / 64.0 + inset, (y + 16) as f32 / 64.0 - inset, (y + 16) as f32 / 64.0 - inset]);
        assert_eq!(g.scan(&rect(0, 0)), 0, "a still sprite");
        assert_eq!(g.scan(&rect(16, 0)), 1, "water is slot 0");
        assert_eq!(g.scan(&rect(32, 16)), 2, "lava is slot 1");
        assert_eq!(g.scan(&rect(48, 48)), 0);
    }

    /// A quad across two sprites marks both; one with a coordinate outside the atlas marks them all; an atlas without animation marks nothing.
    #[test]
    fn spanning_wrapping_and_empty() {
        let g = AnimGrid::build(&atlas());
        assert_eq!(g.scan(&quad([0.01, 0.4, 0.4, 0.01], [0.3, 0.3, 0.4, 0.4])), 0, "x 0..25 y 19..25: the cells under the still sprite and the stone row, no animated sprite");
        let both = quad([0.25 + 0.01, 0.55, 0.55, 0.25 + 0.01], [0.01, 0.01, 0.4, 0.4]);
        assert_eq!(g.scan(&both), 0b11, "x 17..35 y 0..25: water and lava");
        assert_eq!(g.scan(&quad([0.0, 1.5, 1.5, 0.0], [0.0, 0.0, 0.1, 0.1])), ALL);
        let plain = Atlas::test_atlas(64, 64, vec![Sprite::test_sprite("a", 0, 0, 16)]);
        assert_eq!(AnimGrid::build(&plain).scan(&both), 0);
    }

    /// The slots from 63 on share bit 63.
    #[test]
    fn many_slots_share_the_last_bit() {
        let sprites: Vec<Sprite> = (0..70).map(|i| animated(&format!("s{i}"), (i % 10) * 16, (i / 10) * 16, 16)).collect();
        let a = Atlas::test_atlas(160, 112, sprites);
        let g = AnimGrid::build(&a);
        let tile = |i: i32| {
            let (x, y) = ((i % 10) * 16 + 4, (i / 10) * 16 + 4);
            quad([x as f32 / 160.0, (x + 4) as f32 / 160.0, (x + 4) as f32 / 160.0, x as f32 / 160.0], [y as f32 / 112.0, y as f32 / 112.0, (y + 4) as f32 / 112.0, (y + 4) as f32 / 112.0])
        };
        assert_eq!(g.scan(&tile(5)), 1 << 5);
        assert_eq!(g.scan(&tile(63)), 1 << 63);
        assert_eq!(g.scan(&tile(69)), 1 << 63);
    }

    /// What each destination holds is tracked per animator slot: a tick makes both behind; bringing one up to date leaves the other behind; a texture made
    /// again from the first frames is behind with everything the animation shows; switching off forgets it all. (The GL writes are the live differential's.)
    #[test]
    fn the_hub_tracks_what_each_destination_holds() {
        let atlas = Arc::new(atlas());
        // slots: water (sprite 1), lava (sprite 2)
        assert!(!active() && pending_mask(true) == 0 && take_terrain(ALL).is_empty());
        enable(atlas.clone(), Texture(3), &[(1, 0), (2, 0)], true);
        assert!(active() && pending_mask(true) == 0 && pending_mask(false) == 0, "seeded current");
        note_shown(&[(1, 1)]);
        assert_eq!((pending_mask(true), pending_mask(false)), (0b01, 0b01));
        assert!(take_terrain(0b10).is_empty(), "lava is not behind");
        assert_eq!(take_terrain(0b11), vec![(1, 1)]);
        assert_eq!((pending_mask(true), pending_mask(false)), (0, 0b01), "the GL texture is still behind");
        note_shown(&[(2, 1), (1, 0)]);
        assert_eq!((pending_mask(true), pending_mask(false)), (0b11, 0b10), "water went back to the frame the GL texture holds");
        assert_eq!(take_terrain(ALL), vec![(1, 0), (2, 1)]);
        refed(Texture(4));
        assert_eq!((pending_mask(true), pending_mask(false)), (0b10, 0b10), "first frames again: only what left frame 0 is pending");
        new_atlas(atlas.clone(), Texture(5), &[(1, 0), (2, 0)]);
        assert_eq!((pending_mask(true), pending_mask(false)), (0, 0), "a new stitch starts over");
        assert!(Arc::ptr_eq(&super::atlas().unwrap(), &atlas));
        disable();
        assert!(!active() && pending_mask(false) == 0 && take_terrain(ALL).is_empty() && super::atlas().is_none());
    }

    /// The names of the sprites a draw uses give their slots' bits; a still sprite, a missing name and `None` give none; the slots from 63 on share bit 63.
    #[test]
    fn names_give_the_bits_of_the_animated_sprites() {
        let atlas = Arc::new(atlas());
        enable(atlas, Texture(1), &[(1, 0), (2, 0)], true);
        let m = |names: &[Option<&str>]| mask_of_names(names.iter().copied());
        assert_eq!(m(&[Some("water")]), 0b01);
        assert_eq!(m(&[Some("lava"), Some("still"), None, Some("nothing")]), 0b10);
        assert_eq!(m(&[Some("water"), Some("lava")]), 0b11);
        assert_eq!(m(&[]), 0);
        disable();
        assert_eq!(m(&[Some("water")]), 0, "nothing while the lazy uploads are off");
    }

    #[test]
    fn parse_env() {
        assert!(parse(Some("On"), false) && parse(Some("1"), false));
        assert!(!parse(Some("off"), true) && !parse(Some("no"), true));
        assert!(parse(None, true) && !parse(None, false) && parse(Some("maybe"), true));
    }
}
