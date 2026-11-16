#![allow(dead_code, clippy::all)] // D155 step 4: transcribed from vanilla, not wired in yet (WIP)
//! The block texture atlas as `TextureAtlas` (type 0) builds it (D155 part 2b): every sprite the blocks register
//! (`block_render_table::ATLAS_SPRITES`), loaded as `TextureAtlasSprite.load` does (an animated sprite is a
//! vertical strip of square frames), placed by a port of `Stitcher` (sorted by height, width, name; regions split
//! as the original does), with `TextureAtlasSprite.init`'s texture coordinates (`uMin = x / w + 0.01 / w` ...).
//! Checked against the original client's `atlas.txt` of a scene capture (see the test).
#![allow(clippy::precedence, clippy::identity_op, clippy::if_same_then_else, clippy::manual_range_patterns, clippy::needless_range_loop, clippy::manual_clamp, dead_code)]

use crate::block_render_table::ATLAS_SPRITES;
use render_gl::{gl, Image, Texture};
use std::collections::HashMap;

/// FNV-1a for the sprite names (`Atlas::sprite` hashes a name per face meshed; only lookups, never iterated).
#[derive(Default)]
pub struct NameHasher(u64);

impl std::hash::Hasher for NameHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf2_9ce4_8422_2325 } else { self.0 };
        for &b in bytes {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
    }
}

/// `TextureAtlasSprite.getU(delta)` of a sprite whose coordinates are `u_min` / `u_max`: `uMin + (uMax - uMin) * (float) delta / 16`.
pub fn interpolated_u(u_min: f32, u_max: f32, delta: f64) -> f32 {
    let var3 = u_max - u_min;
    u_min + var3 * delta as f32 / 16.0
}

/// `TextureAtlasSprite.getV(delta)`: `vMin + (vMax - vMin) * ((float) delta / 16)`.
pub fn interpolated_v(v_min: f32, v_max: f32, delta: f64) -> f32 {
    let var3 = v_max - v_min;
    v_min + var3 * (delta as f32 / 16.0)
}

/// A stitched sprite: its place in the atlas, its texture coordinates and its frames (ARGB, `width * height`).
#[derive(Clone, Debug)]
pub struct Sprite {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    u_min: f32,
    u_max: f32,
    v_min: f32,
    v_max: f32,
    pub frames: Vec<Vec<u32>>,
    /// The `.mcmeta` animation's frame list (indices into `frames`), empty when it plays them in order.
    pub frame_order: Vec<usize>,
    /// The `.mcmeta` `animation` section (`AnimationMetadata`), as `TextureAtlasSprite.load` leaves it: `None` for a still sprite.
    pub anim: Option<SpriteAnim>,
    /// `FlippedSprite(delegate, true, false)`: `getUMin` / `getUMax` swapped, `getU` as `FlippedSprite.getU`.
    flip_h: bool,
}

impl Sprite {
    /// A square sprite without frames at `(x, y)`, for the tests of code that reads the layout.
    #[cfg(test)]
    pub fn test_sprite(name: &str, x: i32, y: i32, size: i32) -> Sprite {
        Sprite {
            name: name.into(), x, y, width: size, height: size, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0,
            frames: vec![vec![0; (size * size) as usize]], frame_order: Vec::new(), anim: None, flip_h: false,
        }
    }

    /// [`Sprite::test_sprite`] with the texture coordinates `TextureAtlasSprite.init` gives it in a `w` x `h` atlas.
    #[cfg(test)]
    pub fn test_sprite_uv(name: &str, x: i32, y: i32, size: i32, w: i32, h: i32) -> Sprite {
        let mut s = Sprite::test_sprite(name, x, y, size);
        s.init(w, h, x, y);
        s
    }

    /// `new FlippedSprite(this, true, false)` (doors): the coordinates only, no frames.
    pub fn flipped_h(&self) -> Sprite {
        Sprite {
            name: self.name.clone(), x: self.x, y: self.y, width: self.width, height: self.height,
            u_min: self.u_min, u_max: self.u_max, v_min: self.v_min, v_max: self.v_max,
            frames: Vec::new(), frame_order: Vec::new(), anim: None, flip_h: true,
        }
    }

    /// `TextureAtlasSprite.init(u, v, x, y, rotated)`.
    fn init(&mut self, atlas_w: i32, atlas_h: i32, x: i32, y: i32) {
        self.x = x;
        self.y = y;
        let var6 = 0.01f32 / atlas_w as f32;
        let var7 = 0.01f32 / atlas_h as f32;
        self.u_min = x as f32 / atlas_w as f32 + var6;
        self.u_max = (x + self.width) as f32 / atlas_w as f32 - var6;
        self.v_min = y as f32 / atlas_h as f32 + var7;
        self.v_max = (y + self.height) as f32 / atlas_h as f32 - var7;
    }

    pub fn u_min(&self) -> f32 {
        if self.flip_h { self.u_max } else { self.u_min }
    }

    pub fn u_max(&self) -> f32 {
        if self.flip_h { self.u_min } else { self.u_max }
    }

    pub fn v_min(&self) -> f32 {
        self.v_min
    }

    pub fn v_max(&self) -> f32 {
        self.v_max
    }

    /// `getU(delta)`: `uMin + (uMax - uMin) * (float) delta / 16`.
    pub fn get_u(&self, delta: f64) -> f32 {
        if self.flip_h {
            // FlippedSprite.getU: uMin' + (uMax' - uMin') * ((float) delta / 16)
            let var3 = self.u_max() - self.u_min();
            return self.u_min() + var3 * (delta as f32 / 16.0);
        }
        let var3 = self.u_max - self.u_min;
        self.u_min + var3 * delta as f32 / 16.0
    }

    /// `getV(delta)`.
    pub fn get_v(&self, delta: f64) -> f32 {
        let var3 = self.v_max - self.v_min;
        self.v_min + var3 * (delta as f32 / 16.0)
    }

    /// The frame the animation shows at tick `anim` (the scene oracle pins `activeFrame = anim % frames`).
    pub fn frame_at(&self, anim: i32) -> &[u32] {
        let count = if self.frame_order.is_empty() { self.frames.len() } else { self.frame_order.len() };
        let want = (anim.rem_euclid(count.max(1) as i32)) as usize;
        let idx = if self.frame_order.is_empty() { want } else { self.frame_order[want] };
        &self.frames[idx.min(self.frames.len() - 1)]
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }
}

/// `AnimationMetadata`: the frame list (`index`, `time`; -1 = the default) and the default frame time.
#[derive(Clone, Debug)]
pub struct SpriteAnim {
    pub index: Vec<usize>,
    pub time: Vec<i32>,
    pub default_time: i32,
    /// The `.mcmeta` named its frames (otherwise `TextureAtlasSprite.load` plays every frame of the strip in order).
    pub explicit: bool,
}

impl SpriteAnim {
    /// `AnimationMetadataSerializer.deserialize` (`frametime` default 1, a frame is an index or `{index, time}`), then
    /// the default list `TextureAtlasSprite.load` builds when there are no frames. `Ok(None)` when the file has no
    /// `animation` section; an error is an exception in vanilla (the sprite is not loaded).
    pub fn parse(mcmeta: &[u8], strip_frames: usize) -> Result<Option<SpriteAnim>, String> {
        use crate::pack_meta::{as_int, int_or_default, parse_object, section};
        let root = parse_object(mcmeta)?;
        let Some(a) = section(&root, "animation")? else { return Ok(None) };
        let default_time = int_or_default("animation", a.get("frametime"), "frametime", Some(1), 1, i32::MAX)?;
        let mut raw_index: Vec<i32> = Vec::new();
        let mut time = Vec::new();
        if let Some(f) = a.get("frames") {
            let arr = f.as_array().ok_or_else(|| format!("Invalid animation->frames: expected array, was {f}"))?;
            for (i, e) in arr.iter().enumerate() {
                match e {
                    serde_json::Value::Number(_) | serde_json::Value::String(_) | serde_json::Value::Bool(_) => {
                        raw_index.push(as_int(e).map_err(|_| format!("Invalid animation->frames->{i}: expected number, was {e}"))?);
                        time.push(-1);
                    }
                    serde_json::Value::Object(o) => {
                        let t = int_or_default("animation", o.get("time"), &format!("frames->{i}->time"), Some(-1), 1, i32::MAX)?;
                        let ix = int_or_default("animation", o.get("index"), &format!("frames->{i}->index"), None, 0, i32::MAX)?;
                        raw_index.push(ix);
                        time.push(t);
                    }
                    // (null and arrays: `deserializeFrame` gives null and the frame is left out)
                    _ => {}
                }
            }
        }
        int_or_default("animation", a.get("width"), "width", Some(-1), 1, i32::MAX)?;
        int_or_default("animation", a.get("height"), "height", Some(-1), 1, i32::MAX)?;
        let explicit = !raw_index.is_empty();
        let index: Vec<usize> = if explicit {
            let mut v = Vec::with_capacity(raw_index.len());
            for &i in &raw_index {
                // (`TextureAtlasSprite.load`: `frameindex >= frames` is refused; a negative index fails in `List.set`)
                if i < 0 || i as usize >= strip_frames {
                    return Err(if i < 0 { format!("Index {i} out of bounds") } else { format!("invalid frameindex {i}") });
                }
                v.push(i as usize);
            }
            v
        } else {
            time = vec![-1; strip_frames];
            (0..strip_frames).collect()
        };
        Ok(Some(SpriteAnim { index, time, default_time, explicit }))
    }

    /// `AnimationMetadata.getFrameTime(i)`.
    pub fn frame_time(&self, i: usize) -> i32 {
        if self.time[i] == -1 { self.default_time } else { self.time[i] }
    }
}

/// `TextureAtlasSprite.activeFrame` / `frameTicks` of the animated sprites of an atlas, and their `tick()`.
pub struct AtlasAnimator {
    /// (sprite index, activeFrame, frameTicks, the strip frame in the atlas: 0 until a tick uploads another)
    sprites: Vec<(usize, usize, i32, usize)>,
}

impl AtlasAnimator {
    pub fn new(atlas: &Atlas) -> Self {
        // `TextureAtlas.animatedSprites`: the stitched sprites with an animation, in the stitcher's order
        let sprites = atlas.sprites.iter().enumerate().filter(|(_, s)| s.anim.is_some()).map(|(i, _)| (i, 0, 0, 0)).collect();
        Self { sprites }
    }

    /// `TextureAtlas.bindAndTick`: binds the atlas texture and ticks every animated sprite; a sprite whose frame changed
    /// uploads it (`TextureUtil.upload`: `glTexSubImage2D` of the sprite's rectangle). Returns the (sprite index, frame) uploads made.
    ///
    /// `enabled` is the `animated_textures` graphics key (VK-D, not vanilla): off, no sprite ticks, so every one keeps the frame it was uploaded with.
    pub fn tick(&mut self, atlas: &Atlas, texture: Texture, enabled: bool) -> Vec<(usize, usize)> {
        texture.bind();
        let changed = self.advance_enabled(enabled, atlas);
        for &(i, frame) in &changed {
            let s = &atlas.sprites[i];
            upload_sub(&s.frames[frame], s.width, s.height, s.x, s.y);
        }
        changed
    }

    /// SOD-8: `(sprite index, strip frame the animation shows)` for every animated sprite, in slot order (the bit order of `anim_lazy`).
    pub fn strip_frames(&self) -> Vec<(usize, usize)> {
        self.sprites.iter().map(|st| (st.0, st.3)).collect()
    }

    /// [`advance`](Self::advance) when `enabled`, nothing otherwise (the animated sprites stand still, their counters too).
    pub fn advance_enabled(&mut self, enabled: bool, atlas: &Atlas) -> Vec<(usize, usize)> {
        if enabled {
            self.advance(atlas)
        } else {
            Vec::new()
        }
    }

    /// The animated sprites that show another frame than the first one now: the (sprite index, strip frame) pairs. A game that uploads the atlas
    /// again from its first frames (LIVE-GFX: the terrain's filter or sink changed) puts these back on top, and the animation goes on where it was.
    pub fn shown(&self) -> Vec<(usize, usize)> {
        self.sprites.iter().filter(|st| st.3 != 0).map(|st| (st.0, st.3)).collect()
    }

    /// `TextureAtlasSprite.tick()` of every animated sprite, without the upload: the (sprite index, strip frame) pairs it uploads.
    pub fn advance(&mut self, atlas: &Atlas) -> Vec<(usize, usize)> {
        let mut changed = Vec::new();
        for st in self.sprites.iter_mut() {
            let s = &atlas.sprites[st.0];
            let a = s.anim.as_ref().unwrap();
            st.2 += 1;
            if st.2 >= a.frame_time(st.1) {
                let var1 = a.index[st.1];
                st.1 = (st.1 + 1) % a.index.len();
                st.2 = 0;
                let var3 = a.index[st.1];
                if var1 != var3 && var3 < s.frames.len() {
                    st.3 = var3;
                    changed.push((st.0, var3));
                }
            }
        }
        changed
    }
}

/// `TextureUtil.upload(int[] argb, w, h, x, y, false, false)`: `glTexSubImage2D` on the bound texture.
pub fn upload_sub(argb: &[u32], w: i32, h: i32, x: i32, y: i32) {
    let mut rgba = Vec::with_capacity(argb.len() * 4);
    for &c in argb {
        rgba.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]);
    }
    unsafe {
        gl::TexSubImage2D(gl::TEXTURE_2D, 0, x, y, w, h, gl::RGBA, gl::UNSIGNED_BYTE, rgba.as_ptr() as *const _);
    }
}

/// `Stitcher.Holder`: a sprite waiting to be placed (all 1.6.4 block sprites are square, so never rotated).
struct Holder {
    index: usize,
    width: i32,
    height: i32,
    rotated: bool,
}

impl Holder {
    fn width(&self) -> i32 {
        if self.rotated { self.height } else { self.width }
    }

    fn height(&self) -> i32 {
        if self.rotated { self.width } else { self.height }
    }
}

/// `Stitcher.Region`.
struct Region {
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
    sub_slots: Option<Vec<Region>>,
    sprite: Option<usize>,
}

impl Region {
    fn new(origin_x: i32, origin_y: i32, width: i32, height: i32) -> Self {
        Self { origin_x, origin_y, width, height, sub_slots: None, sprite: None }
    }

    fn add(&mut self, h: &Holder) -> bool {
        if self.sprite.is_some() {
            return false;
        }
        let var2 = h.width();
        let var3 = h.height();
        if var2 <= self.width && var3 <= self.height {
            if var2 == self.width && var3 == self.height {
                self.sprite = Some(h.index);
                return true;
            }
            if self.sub_slots.is_none() {
                let mut subs = vec![Region::new(self.origin_x, self.origin_y, var2, var3)];
                let var4 = self.width - var2;
                let var5 = self.height - var3;
                if var5 > 0 && var4 > 0 {
                    let var6 = self.height.max(var4);
                    let var7 = self.width.max(var5);
                    if var6 >= var7 {
                        subs.push(Region::new(self.origin_x, self.origin_y + var3, var2, var5));
                        subs.push(Region::new(self.origin_x + var2, self.origin_y, var4, self.height));
                    } else {
                        subs.push(Region::new(self.origin_x + var2, self.origin_y, var4, var3));
                        subs.push(Region::new(self.origin_x, self.origin_y + var3, self.width, var5));
                    }
                } else if var4 == 0 {
                    subs.push(Region::new(self.origin_x, self.origin_y + var3, var2, var5));
                } else if var5 == 0 {
                    subs.push(Region::new(self.origin_x + var2, self.origin_y, var4, var3));
                }
                self.sub_slots = Some(subs);
            }
            for r in self.sub_slots.as_mut().unwrap() {
                if r.add(h) {
                    return true;
                }
            }
            false
        } else {
            false
        }
    }

    fn collect<'a>(&'a self, out: &mut Vec<&'a Region>) {
        if self.sprite.is_some() {
            out.push(self);
        } else if let Some(subs) = &self.sub_slots {
            for r in subs {
                r.collect(out);
            }
        }
    }
}

/// `Stitcher(maxWidth, maxHeight, updateSize = true)`.
struct Stitcher {
    regions: Vec<Region>,
    width: i32,
    height: i32,
    max_width: i32,
    max_height: i32,
}

fn smallest_encompassing_power_of_two(x: i32) -> i32 {
    let mut v = x - 1;
    v |= v >> 1;
    v |= v >> 2;
    v |= v >> 4;
    v |= v >> 8;
    v |= v >> 16;
    v + 1
}

impl Stitcher {
    fn add_sprite(&mut self, h: &mut Holder) -> bool {
        for i in 0..self.regions.len() {
            if self.regions[i].add(h) {
                return true;
            }
            h.rotated = !h.rotated;
            if self.regions[i].add(h) {
                return true;
            }
            h.rotated = !h.rotated;
        }
        self.expand(h)
    }

    fn expand(&mut self, h: &mut Holder) -> bool {
        let var2 = h.height().min(h.width());
        let var3 = self.width == 0 && self.height == 0;
        let var5 = smallest_encompassing_power_of_two(self.width);
        let var6 = smallest_encompassing_power_of_two(self.height);
        let var7 = smallest_encompassing_power_of_two(self.width + var2);
        let var8 = smallest_encompassing_power_of_two(self.height + var2);
        let var9 = var7 <= self.max_width;
        let var10 = var8 <= self.max_height;
        if !var9 && !var10 {
            return false;
        }
        let var11 = h.height().max(h.width());
        if var3 && !var9 && smallest_encompassing_power_of_two(self.height + var11) > self.max_height {
            return false;
        }
        let var12 = var5 != var7;
        let var13 = var6 != var8;
        let var4 = if var12 ^ var13 { var12 && var9 } else { var9 && var5 <= var6 };
        let mut region;
        if var4 {
            if h.width() > h.height() {
                h.rotated = !h.rotated;
            }
            if self.height == 0 {
                self.height = h.height();
            }
            region = Region::new(self.width, 0, h.width(), self.height);
            self.width += h.width();
        } else {
            region = Region::new(0, self.height, self.width, h.height());
            self.height += h.height();
        }
        region.add(h);
        self.regions.push(region);
        true
    }
}

/// The stitched block atlas.
pub struct Atlas {
    pub width: i32,
    pub height: i32,
    pub sprites: Vec<Sprite>,
    index: HashMap<String, usize, std::hash::BuildHasherDefault<NameHasher>>,
    missing: usize,
    /// SOD-8: where the animated sprites lie, for the mesher's per-section sprite sets (made on first use).
    grid: std::sync::OnceLock<crate::anim_lazy::AnimGrid>,
    /// SOD-23: the sprite of each entry of the block render table's name lists (`table_sprite`), 0 = not looked up yet, else the sprite index + 1.
    table_memo: std::sync::OnceLock<Box<[std::sync::atomic::AtomicU32]>>,
    /// EXT-CTM: the connected-texture variants this atlas was stitched with (`Off`: none, the original's atlas).
    pub ctm: crate::ctm::CtmLevel,
    /// EXT-CTM: the connected-texture rules of the resource packs (`ctm_pack.rs`), whose tiles the atlas holds; None for the original's atlas.
    pub pack_ctm: Option<std::sync::Arc<crate::ctm_pack::PackCtm>>,
}

/// `TextureUtil.MISSING_DATA`: the 16 x 16 magenta and black checkerboard.
fn missing_frame() -> Vec<u32> {
    let mut v = vec![0u32; 256];
    for (i, p) in v.iter_mut().enumerate() {
        let (x, y) = (i % 16, i / 16);
        *p = if (x < 8) == (y < 8) { 0xFFF800F8 } else { 0xFF000000 };
    }
    v
}

/// What `TextureAtlasSprite.load` makes of a sprite's file: its width (the frames are `width` x `width`), the frames (ARGB; the
/// whole strip) and the animation.
pub struct LoadedSprite {
    pub width: i32,
    pub frames: Vec<Vec<u32>>,
    pub anim: Option<SpriteAnim>,
}

/// `TextureAtlasSprite.load(resourceManager.getResource(textures/<dir>/<name>.png))`. None where vanilla logs and leaves the sprite
/// out (the atlas gives it `missingno`): the file is missing or not an image, its `.mcmeta` is invalid, a texture that is not an
/// animation is not square, a frame index is out of range.
pub fn load_sprite(res: &mut crate::resources::Resources, dir: &str, name: &str) -> Option<LoadedSprite> {
    let path = format!("textures/{dir}/{name}.png");
    let Ok((bytes, meta)) = res.get_with_meta(&path) else {
        // ("missingno" is the last name of the block table (vanilla's order) and has no file: the atlas makes it itself, so it is not worth a log line on every start)
        if name != "missingno" {
            eprintln!("Using missing texture, unable to load: minecraft:{path}");
        }
        return None;
    };
    let Ok(img) = Image::decode_png(&bytes) else {
        eprintln!("Using missing texture, unable to load: minecraft:{path}");
        return None;
    };
    let w = img.width as i32;
    let strip = (img.height as i32 / w.max(1)).max(0) as usize;
    let anim = match meta.as_deref().map(|m| SpriteAnim::parse(m, strip)) {
        None | Some(Ok(None)) => None,
        Some(Ok(Some(a))) => Some(a),
        Some(Err(e)) => {
            eprintln!("Unable to parse animation metadata from minecraft:{path}: {e}");
            return None;
        }
    };
    if anim.is_none() && img.height != img.width {
        eprintln!("Unable to parse animation metadata from minecraft:{path}: broken aspect ratio and not an animation");
        return None;
    }
    let frames_n = if anim.is_some() { strip } else { 1 };
    // (`getFrame(0)` of a sprite with no frame at all is the crash of `loadAndStitch`)
    assert!(frames_n > 0, "Stitching texture atlas: {path} has no frames");
    let mut frames = Vec::with_capacity(frames_n);
    for f in 0..frames_n as i32 {
        let mut px = Vec::with_capacity((w * w) as usize);
        for y in 0..w {
            for x in 0..w {
                px.push(img.argb(x as u32, (f * w + y) as u32));
            }
        }
        frames.push(px);
    }
    Some(LoadedSprite { width: w, frames, anim })
}

/// BP-6: a still, square sprite from a file of the backports' folder (`vendor-private/backports`); None when it is not there or not a square image.
pub fn load_sprite_file(path: &std::path::Path) -> Option<LoadedSprite> {
    let bytes = std::fs::read(path).ok()?;
    let img = Image::decode_png(&bytes).ok()?;
    if img.width == 0 || img.height != img.width {
        return None;
    }
    let w = img.width as i32;
    let mut px = Vec::with_capacity((w * w) as usize);
    for y in 0..w {
        for x in 0..w {
            px.push(img.argb(x as u32, y as u32));
        }
    }
    Some(LoadedSprite { width: w, frames: vec![px], anim: None })
}

/// EXT-CTM: the variant sprites (`ctm::variant_name`) of the bases `level` asks for, made of their first frames; a base the resources do not
/// have, or that animates, gets none (the mesher then draws the base sprite).
fn ctm_variants(sprites: &[Sprite], level: crate::ctm::CtmLevel) -> Vec<Sprite> {
    let mut out = Vec::new();
    for (base, need) in crate::ctm::bases() {
        if level < need {
            continue;
        }
        let Some(s) = sprites.iter().find(|s| s.name == base && s.anim.is_none() && s.frames.len() == 1 && s.width == s.height) else { continue };
        for k in crate::ctm::valid_keys() {
            out.push(Sprite {
                name: crate::ctm::variant_name(base, k),
                x: 0,
                y: 0,
                width: s.width,
                height: s.height,
                u_min: 0.0,
                u_max: 0.0,
                v_min: 0.0,
                v_max: 0.0,
                frames: vec![if crate::ctm::is_filled(base) {
                    crate::ctm::make_variant_filled(&s.frames[0], s.width, k)
                } else if crate::ctm::is_grille(base) {
                    crate::ctm::make_variant_grille(&s.frames[0], s.width, k)
                } else {
                    crate::ctm::make_variant(&s.frames[0], s.width, k)
                }],
                frame_order: Vec::new(),
                anim: None,
                flip_h: false,
            });
        }
    }
    out
}

/// The sprite lookup of an atlas.
type SpriteIndex = HashMap<String, usize, std::hash::BuildHasherDefault<NameHasher>>;

/// BP-10: each `(name, target)` whose name is not a sprite of the atlas becomes another name of the sprite `target` (when that is there). Only the lookup
/// changes: the image and the layout of the atlas are the same.
fn add_aliases(index: &mut SpriteIndex, aliases: &[(&str, String)]) {
    for (alias, target) in aliases {
        if !index.contains_key(*alias) {
            if let Some(&i) = index.get(target.as_str()) {
                index.insert(alias.to_string(), i);
            }
        }
    }
}

impl Atlas {
    /// An atlas of these sprites (the last one is `missingno`), for the tests.
    #[cfg(test)]
    pub fn test_atlas(width: i32, height: i32, sprites: Vec<Sprite>) -> Atlas {
        let index = sprites.iter().enumerate().map(|(i, s)| (s.name.clone(), i)).collect();
        let missing = sprites.len() - 1;
        Atlas { width, height, sprites, index, missing, grid: Default::default(), table_memo: Default::default(), ctm: crate::ctm::CtmLevel::Off, pack_ctm: None }
    }

    /// Loads and stitches the sprites of `ATLAS_SPRITES` from the resources (`TextureAtlas.loadAndStitch`); a
    /// sprite that cannot be read becomes `missingno`. With the option `connected_textures` on (EXT-CTM, not vanilla) the connected-texture
    /// variants of glass (and bars) are stitched too; off, the atlas is the original's.
    pub fn stitch(res: &mut crate::resources::Resources, max_size: i32) -> Atlas {
        Self::stitch_with(res, max_size, crate::gfx_options::connected_textures())
    }

    /// [`Atlas::stitch`] with the connected-texture level given.
    pub fn stitch_with(res: &mut crate::resources::Resources, max_size: i32, ctm: crate::ctm::CtmLevel) -> Atlas {
        Self::stitch_dir(res, "blocks", ATLAS_SPRITES, max_size, ctm, &[])
    }

    /// `TextureAtlas(1, "textures/items")`: the items atlas (the sprites of `item_atlas_table`).
    pub fn stitch_items(res: &mut crate::resources::Resources, max_size: i32) -> Atlas {
        Self::stitch_dir(res, "items", crate::item_atlas_table::ITEM_ATLAS_SPRITES, max_size, crate::ctm::CtmLevel::Off, &[])
    }

    /// [`Atlas::stitch_items`] for the game: with the generated layers of the Custom Disc's patterns (DISC-LOOK-VANILLA, `disc_texture`: the vanilla records
    /// with a recoloured label) stitched in too.
    pub fn stitch_items_game(res: &mut crate::resources::Resources, max_size: i32) -> Atlas {
        let generated = crate::disc_texture::sprites(res);
        Self::stitch_dir(res, "items", crate::item_atlas_table::ITEM_ATLAS_SPRITES, max_size, crate::ctm::CtmLevel::Off, &generated)
    }

    fn stitch_dir(res: &mut crate::resources::Resources, dir: &str, names: &[&str], max_size: i32, ctm: crate::ctm::CtmLevel, generated: &[crate::disc_texture::GeneratedSprite]) -> Atlas {
        let mut sprites: Vec<Sprite> = Vec::new();
        // FALLBACKS F4: the block atlas holds the unknown sprite, stitched with the generated ones (after every other, so no known sprite moves)
        let mut generated: Vec<crate::disc_texture::GeneratedSprite> = generated.to_vec();
        if dir == "blocks" {
            generated.push(crate::fallback_look::generated_sprite());
        }
        let generated = &generated[..];
        for name in names {
            let Some(l) = load_sprite(res, dir, name) else { continue };
            let frame_order = l.anim.as_ref().filter(|a| a.explicit).map(|a| a.index.clone()).unwrap_or_default();
            sprites.push(Sprite { name: name.to_string(), x: 0, y: 0, width: l.width, height: l.width, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0, frames: l.frames, frame_order, anim: l.anim, flip_h: false });
        }
        // (generated sprites: the Custom Disc's pattern layers, as large as the record textures)
        let generated_from = sprites.len();
        for (name, side, px) in generated {
            let side = *side as i32;
            sprites.push(Sprite { name: name.clone(), x: 0, y: 0, width: side, height: side, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0, frames: vec![px.clone()], frame_order: Vec::new(), anim: None, flip_h: false });
        }
        // BP-6: the backports' sprites whose setting is on and whose file is there (the vanilla atlas is untouched otherwise)
        if dir == "blocks" {
            for (name, l) in crate::backport::block_sprites() {
                sprites.push(Sprite { name, x: 0, y: 0, width: l.width, height: l.width, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0, frames: l.frames, frame_order: Vec::new(), anim: None, flip_h: false });
            }
        }
        let variants = ctm_variants(&sprites, ctm);
        sprites.extend(variants);
        // EXT-CTM: the rules of the resource packs and the images of their tiles
        let mut pack_ctm = None;
        if dir == "blocks" && ctm >= crate::ctm::CtmLevel::Pack {
            let (loaded, _) = crate::ctm_pack_load::load(res);
            let area = |v: &[Sprite]| v.iter().map(|s| (s.width as i64) * (s.height as i64)).sum::<i64>();
            let pack_area: i64 = loaded.sprites.iter().map(|(_, l)| (l.width as i64) * (l.width as i64)).sum();
            if !loaded.pack.is_empty() && area(&sprites) + pack_area > (max_size as i64) * (max_size as i64) / 2 {
                // (the stitcher would give up with a panic: the game keeps running without the pack's tiles)
                eprintln!("Connected textures: the tiles of the resource pack do not fit the texture atlas, they are left out");
            } else if !loaded.pack.is_empty() {
                for (name, l) in loaded.sprites {
                    sprites.push(Sprite { name, x: 0, y: 0, width: l.width, height: l.width, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0, frames: l.frames, frame_order: Vec::new(), anim: None, flip_h: false });
                }
                pack_ctm = Some(std::sync::Arc::new(loaded.pack));
            }
        }
        sprites.push(Sprite { name: "missingno".into(), x: 0, y: 0, width: 16, height: 16, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0, frames: vec![missing_frame()], frame_order: Vec::new(), anim: None, flip_h: false });
        let mut holders: Vec<Holder> = sprites
            .iter()
            .enumerate()
            .map(|(i, s)| Holder { index: i, width: s.width, height: s.height, rotated: s.height > s.width })
            .collect();
        // Stitcher.Holder.compareTo: taller first, then wider, then by name
        holders.sort_by(|a, b| {
            if a.height() == b.height() {
                if a.width() == b.width() {
                    sprites[a.index].name.cmp(&sprites[b.index].name)
                } else if a.width() < b.width() {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                }
            } else if a.height() < b.height() {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            }
        });
        // The generated sprites are stitched after every other one: the stitcher places the sprites one after the other, so the original's sprites keep the
        // places (and so the texture coordinates, down to their last float bit) they have in an atlas without them; sorted in among them the generated ones
        // moved the sword by a few texels and its texel edges by a pixel (the held-item screens).
        let generated_to = generated_from + generated.len();
        let (own, extra): (Vec<Holder>, Vec<Holder>) = holders.into_iter().partition(|h| !(generated_from..generated_to).contains(&h.index));
        let mut holders = own;
        holders.extend(extra);
        let mut st = Stitcher { regions: Vec::new(), width: 0, height: 0, max_width: max_size, max_height: max_size };
        for h in holders.iter_mut() {
            if !st.add_sprite(h) {
                panic!("Unable to fit: {} - size: {}x{}", sprites[h.index].name, sprites[h.index].width, sprites[h.index].height);
            }
        }
        let width = smallest_encompassing_power_of_two(st.width);
        let height = smallest_encompassing_power_of_two(st.height);
        let mut placed = Vec::new();
        for r in &st.regions {
            r.collect(&mut placed);
        }
        for r in placed {
            let i = r.sprite.unwrap();
            sprites[i].init(width, height, r.origin_x, r.origin_y);
        }
        let mut index: SpriteIndex = sprites.iter().enumerate().map(|(i, s)| (s.name.clone(), i)).collect();
        if dir == "blocks" {
            // BP-10: the sprite name of a backport block whose texture is not stitched (its switch is off) is the vanilla sprite of the manifest's fallback:
            // an alias in the lookup only, so the image and the layout stay the vanilla atlas's
            add_aliases(&mut index, &crate::backport_blocks::aliases());
        }
        let missing = sprites.len() - 1;
        Atlas { width, height, sprites, index, missing, grid: Default::default(), table_memo: Default::default(), ctm, pack_ctm }
    }

    /// The sprite `name`, if the atlas has it (`sprite` answers `missingno` for a name it does not know).
    pub fn try_sprite(&self, name: &str) -> Option<&Sprite> {
        self.index.get(name).map(|&i| &self.sprites[i])
    }

    /// `TextureAtlas.getSprite(name)`: the sprite, or `missingno`.
    pub fn sprite(&self, name: &str) -> &Sprite {
        &self.sprites[self.index.get(name).copied().unwrap_or(self.missing)]
    }

    /// SOD-23: the sprite `getSprite` finds for entry `i` of a block render row's sprite table (`BlockRender::sprite_index`): what `sprite(name)` gives for the
    /// entry's name (`missingno` for 0, the entry that names none), the answer of each entry kept after its first lookup (the name hash and string compare
    /// ran for every face of every block).
    pub fn table_sprite(&self, i: u16) -> &Sprite {
        use crate::backport_blocks::{sprite_name, SPRITES, SPRITE_BASE};
        use crate::block_render_table::SPRITE_NAMES;
        use std::sync::atomic::{AtomicU32, Ordering};
        if i == 0 {
            return self.missing();
        }
        let name = |i: u16| if i >= SPRITE_BASE { sprite_name(i) } else { Some(SPRITE_NAMES[i as usize]) };
        let slot = if i >= SPRITE_BASE { SPRITE_NAMES.len() + usize::from(i - SPRITE_BASE) } else { usize::from(i) };
        let memo = self.table_memo.get_or_init(|| (0..SPRITE_NAMES.len() + SPRITES.len()).map(|_| AtomicU32::new(0)).collect());
        let Some(m) = memo.get(slot) else {
            return name(i).map_or_else(|| self.missing(), |n| self.sprite(n));
        };
        let v = m.load(Ordering::Relaxed);
        if v != 0 {
            return &self.sprites[v as usize - 1];
        }
        let Some(n) = name(i) else { return self.missing() };
        let idx = self.index.get(n).copied().unwrap_or(self.missing);
        m.store(idx as u32 + 1, Ordering::Relaxed);
        &self.sprites[idx]
    }

    /// The index of the sprite called `name` in `sprites` (None: not in this atlas).
    pub fn sprite_index(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }

    /// SOD-8: the animated sprites on a grid (see `anim_lazy`).
    pub fn anim_grid(&self) -> &crate::anim_lazy::AnimGrid {
        self.grid.get_or_init(|| crate::anim_lazy::AnimGrid::build(self))
    }

    /// The `missingno` sprite.
    pub fn missing(&self) -> &Sprite {
        &self.sprites[self.missing]
    }

    /// The atlas image at animation tick `anim` (every animated sprite at its frame `anim % frames`).
    pub fn image(&self, anim: i32) -> Image {
        self.image_with(|s| s.frame_at(anim))
    }

    /// The atlas as `TextureAtlas.loadAndStitch` uploads it: every sprite's strip frame 0 (the animation moves on from there).
    pub fn upload_first_frames(&self) -> Texture {
        Texture::upload(&self.image_with(|s| &s.frames[0]))
    }

    fn image_with<'a>(&'a self, pick: impl Fn(&'a Sprite) -> &'a [u32]) -> Image {
        let (w, h) = (self.width as u32, self.height as u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for s in &self.sprites {
            let frame = pick(s);
            for py in 0..s.height {
                for px in 0..s.width {
                    let c = frame[(py * s.width + px) as usize];
                    let o = (((s.y + py) as u32 * w + (s.x + px) as u32) * 4) as usize;
                    rgba[o] = (c >> 16 & 255) as u8;
                    rgba[o + 1] = (c >> 8 & 255) as u8;
                    rgba[o + 2] = (c & 255) as u8;
                    rgba[o + 3] = (c >> 24 & 255) as u8;
                }
            }
        }
        Image { width: w, height: h, rgba }
    }

    /// The atlas image of the first frames (see `upload_first_frames`), for a caller that patches sprites before uploading it.
    pub fn first_frames_image(&self) -> Image {
        self.image_with(|s| &s.frames[0])
    }

    /// Uploads the atlas at animation tick `anim` (nearest filtering, no mipmaps, as `TextureUtil.upload`).
    pub fn upload(&self, anim: i32) -> Texture {
        Texture::upload(&self.image(anim))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stitched layout against the original client's `atlas.txt` of a scene capture (when the golden exists).
    #[test]
    fn layout_matches_captured_atlas() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let golden = root.join("oracle/golden/screens/plains/atlas.txt");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        let Ok(text) = std::fs::read_to_string(&golden) else {
            eprintln!("no atlas golden at {}: skipped", golden.display());
            return;
        };
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        // (the original's atlas: with connected textures off, which holds no tiles of its own)
        let atlas = Atlas::stitch_with(&mut res, 16384, crate::ctm::CtmLevel::Off);
        let mut lines = text.lines();
        let size = lines.next().unwrap();
        assert_eq!(size, format!("size {} {}", atlas.width, atlas.height));
        let mut n = 0;
        for l in lines {
            let f: Vec<&str> = l.split_whitespace().collect();
            let s = atlas.sprite(f[0]);
            assert_eq!(s.name, f[0], "{l}: not stitched");
            assert_eq!((s.x, s.y, s.width, s.height), (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap()), "{l}");
            n += 1;
        }
        // (and FALLBACKS F4's unknown sprite, stitched after all of them: no captured sprite moved)
        assert_eq!(n + 1, atlas.sprites.len(), "sprite count");
        assert!(atlas.try_sprite(mc_core::fallback::UNKNOWN_SPRITE).is_some());
    }

    /// EXT-CTM: the connected-texture tiles are in the atlas only at the level that asks for them; the original's sprites keep their pixels, and no two
    /// sprites overlap.
    #[test]
    fn a_name_without_a_sprite_becomes_an_alias_of_its_fallback_and_a_stitched_one_stays() {
        let mut index = SpriteIndex::default();
        index.insert("daylight_detector_top".into(), 3);
        index.insert("bp_here".into(), 7);
        add_aliases(
            &mut index,
            &[("bp_daylight_detector_inverted_top", "daylight_detector_top".to_string()), ("bp_here", "daylight_detector_top".to_string()), ("bp_orphan", "nope".to_string())],
        );
        assert_eq!(index.get("bp_daylight_detector_inverted_top"), Some(&3), "an alias of the vanilla sprite");
        assert_eq!(index.get("bp_here"), Some(&7), "a stitched sprite keeps its own place");
        assert_eq!(index.get("bp_orphan"), None, "the fallback is not in the atlas: no alias");
        assert_eq!(index.len(), 3);
    }

    #[test]
    fn connected_texture_tiles_are_stitched_only_when_asked_for() {
        use crate::ctm::CtmLevel;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let off = Atlas::stitch_with(&mut res, 16384, CtmLevel::Off);
        assert_eq!(off.ctm, CtmLevel::Off);
        let count = |a: &Atlas, base: &str| a.sprites.iter().filter(|s| s.name.starts_with(&format!("{base}_ctm_"))).count();
        assert_eq!((count(&off, "glass"), count(&off, "iron_bars")), (0, 0));
        let glass = Atlas::stitch_with(&mut res, 16384, CtmLevel::Glass);
        assert_eq!((count(&glass, "glass"), count(&glass, "iron_bars")), (47, 0));
        let both = Atlas::stitch_with(&mut res, 16384, CtmLevel::GlassPanes);
        assert_eq!((count(&both, "glass"), count(&both, "iron_bars")), (47, 47));
        assert_eq!(both.ctm, CtmLevel::GlassPanes);
        // every sprite of the original's atlas is there with the same pixels (only its place may differ)
        for s in &off.sprites {
            let t = both.sprite(&s.name);
            assert_eq!((&t.name, &t.frames), (&s.name, &s.frames), "{}", s.name);
        }
        // the tile without a connection is the glass sprite itself
        assert_eq!(both.sprite("glass_ctm_00").frames, both.sprite("glass").frames);
        // no overlap, and everything inside the atlas
        for (i, a) in both.sprites.iter().enumerate() {
            assert!(a.x >= 0 && a.y >= 0 && a.x + a.width <= both.width && a.y + a.height <= both.height, "{}", a.name);
            for b in &both.sprites[i + 1..] {
                assert!(a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y, "{} overlaps {}", a.name, b.name);
            }
        }
        eprintln!("atlas: {}x{} off, {}x{} with the tiles", off.width, off.height, both.width, both.height);
    }

    #[test]
    fn every_stained_glass_colour_gets_its_connected_tiles() {
        use crate::ctm::CtmLevel;
        let tile = |name: &str| Sprite {
            name: name.into(), x: 0, y: 0, width: 16, height: 16, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0,
            frames: vec![vec![0x80ff0000u32; 256]], frame_order: Vec::new(), anim: None, flip_h: false,
        };
        let mut sprites: Vec<Sprite> = crate::backport_blocks::stained_glass_sprites().iter().map(|n| tile(n)).collect();
        sprites.push(tile("glass"));
        assert_eq!(sprites.len(), 17);
        // (off: none; glass and glass+panes: 47 tiles for the clear glass and for each colour - the pane takes the tiles of its glass)
        assert!(ctm_variants(&sprites, CtmLevel::Off).is_empty());
        for level in [CtmLevel::Glass, CtmLevel::GlassPanes] {
            let v = ctm_variants(&sprites, level);
            assert_eq!(v.len(), 17 * 47, "{level:?}");
            for n in crate::backport_blocks::stained_glass_sprites() {
                assert_eq!(v.iter().filter(|s| s.name.starts_with(&format!("{n}_ctm_"))).count(), 47, "{n}");
            }
        }
    }

    #[test]
    fn the_connected_tiles_of_every_stained_colour_keep_the_tinted_fill() {
        use crate::ctm::CtmLevel;
        let colours: Vec<u32> = (0..16u32).map(|i| 0x0010_1010 * (i + 1) | (i * 7 + 20)).collect();
        let tint = |name: &str, rgb: u32| {
            let mut px = vec![0x8000_0000 | rgb; 256];
            for i in 0..16usize {
                for e in [(i, 0), (i, 15), (0, i), (15, i)] {
                    px[e.1 * 16 + e.0] = 0xc000_0000 | rgb;
                }
            }
            Sprite {
                name: name.into(), x: 0, y: 0, width: 16, height: 16, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0,
                frames: vec![px], frame_order: Vec::new(), anim: None, flip_h: false,
            }
        };
        let sprites: Vec<Sprite> = crate::backport_blocks::stained_glass_sprites().iter().zip(&colours).map(|(n, &c)| tint(n, c)).collect();
        let v = ctm_variants(&sprites, CtmLevel::GlassPanes);
        assert_eq!(v.len(), 16 * 47);
        for (n, &c) in crate::backport_blocks::stained_glass_sprites().iter().zip(&colours) {
            let base = &sprites.iter().find(|s| s.name == *n).unwrap().frames[0];
            for k in crate::ctm::valid_keys() {
                let t = &v.iter().find(|s| s.name == crate::ctm::variant_name(n, k)).unwrap().frames[0];
                for y in 0..16usize {
                    for x in 0..16usize {
                        let p = t[y * 16 + x];
                        if (1..15).contains(&x) && (1..15).contains(&y) {
                            assert_eq!(p, base[y * 16 + x], "{n} {k:02x} interior ({x}, {y})");
                        }
                        // the colour is the sprite's everywhere, and never clear
                        assert_eq!(p & 0x00ff_ffff, c & 0x00ff_ffff, "{n} {k:02x} ({x}, {y})");
                        assert!(p >> 24 >= 0x80, "{n} {k:02x} ({x}, {y}) is clear");
                    }
                }
                // a fully joined tile is the tint all over, with no border line at all
                if k == 15 {
                    assert!(t.iter().all(|&p| p == 0x8000_0000 | c), "{n}: joined on all sides");
                }
            }
        }
    }

    /// The items atlas's layout against the original client's `atlas_items.txt` of a scene capture (when the golden exists).
    #[test]
    fn items_layout_matches_captured_atlas() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let golden = root.join("oracle/golden/screens/hand_pickaxe/atlas_items.txt");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        let Ok(text) = std::fs::read_to_string(&golden) else {
            eprintln!("no items atlas golden at {}: skipped", golden.display());
            return;
        };
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let atlas = Atlas::stitch_items(&mut res, 16384);
        let mut lines = text.lines();
        let size = lines.next().unwrap();
        assert_eq!(size, format!("size {} {}", atlas.width, atlas.height));
        let mut n = 0;
        for l in lines {
            let f: Vec<&str> = l.split_whitespace().collect();
            let s = atlas.sprite(f[0]);
            assert_eq!(s.name, f[0], "{l}: not stitched");
            assert_eq!((s.x, s.y, s.width, s.height), (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap()), "{l}");
            // (the dump lists 0 frames for a still sprite)
            let want: usize = f[5].parse().unwrap();
            assert_eq!(if s.frames.len() > 1 { s.frames.len() } else { 0 }, want, "{l}: frames");
            n += 1;
        }
        assert_eq!(n, atlas.sprites.len(), "sprite count");
    }

    /// The game's items atlas (with the Custom Disc's generated sprites) puts every original sprite at the place of the original's atlas: the generated ones are
    /// stitched after them, so the held-item pictures keep the original's texture coordinates bit for bit.
    #[test]
    fn game_items_atlas_keeps_the_places_of_the_original_sprites() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let plain = Atlas::stitch_items(&mut res, 16384);
        let game = Atlas::stitch_items_game(&mut res, 16384);
        assert!(game.sprites.len() > plain.sprites.len(), "the generated sprites are in the game's atlas");
        for s in &plain.sprites {
            let g = game.sprite(&s.name);
            assert_eq!((g.x, g.y, g.width, g.height), (s.x, s.y, s.width, s.height), "{}", s.name);
        }
    }

    /// `TextureAtlasSprite.tick`: the frame list and times of the jar's `.mcmeta` files, tick by tick.
    #[test]
    fn animation_ticks_follow_the_mcmeta() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let atlas = Atlas::stitch(&mut res, 16384);
        let id = |n: &str| atlas.sprites.iter().position(|s| s.name == n).unwrap();
        let (water, lava, fire0, fire1, portal) = (id("water_still"), id("lava_still"), id("fire_layer_0"), id("fire_layer_1"), id("portal"));
        let mut an = AtlasAnimator::new(&atlas);
        let mut seen: std::collections::HashMap<usize, Vec<(usize, usize)>> = std::collections::HashMap::new();
        for t in 1..=140 {
            for (sprite, frame) in an.advance(&atlas) {
                seen.entry(sprite).or_default().push((t, frame));
            }
        }
        // water_still: frametime 2, 32 frames in order: frame 1 at tick 2, frame 2 at tick 4, ..., back to 0 at tick 64
        assert_eq!(&seen[&water][..3], &[(2, 1), (4, 2), (6, 3)]);
        assert!(seen[&water].contains(&(64, 0)) && seen[&water].contains(&(128, 0)));
        // lava_still: frametime 2, the ping-pong list 0..19, 18..1 (38 entries)
        assert_eq!(&seen[&lava][..3], &[(2, 1), (4, 2), (6, 3)]);
        assert!(seen[&lava].contains(&(2 * 19, 19)) && seen[&lava].contains(&(2 * 20, 18)) && seen[&lava].contains(&(2 * 38, 0)));
        // fire_layer_0: frametime 1, the list starts at frame 16: the first change is at tick 1, to frame 17; fire_layer_1 / portal: 1 tick each
        assert_eq!(&seen[&fire0][..2], &[(1, 17), (2, 18)]);
        assert_eq!(&seen[&fire1][..2], &[(1, 1), (2, 2)]);
        assert_eq!(&seen[&portal][..2], &[(1, 1), (2, 2)]);
    }

    /// A hand-made atlas: `water` (3 frames, 2 ticks each, in order), `still` (no animation), `fire` (2 frames, 1 tick each, the list starts at 1).
    fn synthetic_atlas() -> Atlas {
        let sprite = |name: &str, frames: usize, anim: Option<SpriteAnim>| Sprite {
            name: name.into(), x: 0, y: 0, width: 1, height: 1, u_min: 0.0, u_max: 0.0, v_min: 0.0, v_max: 0.0,
            frames: (0..frames).map(|f| vec![f as u32]).collect(), frame_order: Vec::new(), anim, flip_h: false,
        };
        let water = SpriteAnim { index: vec![0, 1, 2], time: vec![-1, -1, -1], default_time: 2, explicit: false };
        let fire = SpriteAnim { index: vec![1, 0], time: vec![-1, -1], default_time: 1, explicit: true };
        let sprites = vec![sprite("water", 3, Some(water)), sprite("still", 1, None), sprite("fire", 2, Some(fire)), sprite("missingno", 1, None)];
        let index = sprites.iter().enumerate().map(|(i, s)| (s.name.clone(), i)).collect();
        Atlas { width: 4, height: 4, sprites, index, missing: 3, grid: Default::default(), table_memo: Default::default(), ctm: crate::ctm::CtmLevel::Off, pack_ctm: None }
    }

    /// LIVE-GFX: the frames the animation shows now (what an atlas uploaded again from its first frames gets back on top): the sprites that left frame 0.
    #[test]
    fn shown_lists_the_sprites_that_left_their_first_frame() {
        let atlas = synthetic_atlas();
        let mut an = AtlasAnimator::new(&atlas);
        assert!(an.shown().is_empty());
        // tick 1: fire flips to strip frame 0, which the first upload already had
        an.advance(&atlas);
        assert!(an.shown().is_empty());
        // tick 2: water to frame 1, fire back to 1
        an.advance(&atlas);
        assert_eq!(an.shown(), vec![(0, 1), (2, 1)]);
        // tick 3: fire to 0 again (the first frame), water stays
        an.advance(&atlas);
        assert_eq!(an.shown(), vec![(0, 1)]);
        // tick 4: water to frame 2, fire to 1
        an.advance(&atlas);
        assert_eq!(an.shown(), vec![(0, 2), (2, 1)]);
    }

    /// `animated_textures=off` (VK-D): no sprite ticks, so no frame is ever uploaded and every sprite keeps the frame 0 the atlas started with
    /// (and the counters stand still); switched on again, the animation starts from there, as a fresh one does.
    #[test]
    fn animated_textures_off_keeps_frame_zero() {
        let atlas = synthetic_atlas();
        let mut an = AtlasAnimator::new(&atlas);
        assert_eq!(an.sprites.len(), 2, "only the animated sprites tick");
        for _ in 0..300 {
            assert!(an.advance_enabled(false, &atlas).is_empty());
        }
        assert!(an.sprites.iter().all(|&(_, active, ticks, _)| active == 0 && ticks == 0), "the counters did not move");
        // on: the same changes as a fresh animator, tick by tick (fire: frame 0 of its list is strip frame 1, so it flips to 0 at once)
        let mut fresh = AtlasAnimator::new(&atlas);
        let mut seen = Vec::new();
        for t in 1..=8 {
            let got = an.advance_enabled(true, &atlas);
            assert_eq!(got, fresh.advance(&atlas), "tick {t}");
            seen.extend(got.into_iter().map(|c| (t, c)));
        }
        assert_eq!(seen[0], (1, (2, 0)), "fire changes first: {seen:?}");
        assert!(seen.contains(&(2, (0, 1))) && seen.contains(&(4, (0, 2))), "water at ticks 2 and 4: {seen:?}");
        // ... and off again, in the middle, stops it where it is
        let frozen = an.sprites.clone();
        assert!(an.advance_enabled(false, &atlas).is_empty());
        assert_eq!(an.sprites, frozen);
    }

    /// SOD-23: the memoised sprite of a render table entry is the one `sprite(name)` finds, for every entry of both name lists, asked twice (cold, then kept).
    #[test]
    fn table_sprite_is_the_lookup_by_name() {
        use crate::backport_blocks::{sprite_name, SPRITES, SPRITE_BASE};
        use crate::block_render_table::SPRITE_NAMES;
        // an atlas holding about every third name of the lists, missingno last
        let mut sprites: Vec<Sprite> = SPRITE_NAMES.iter().skip(1).step_by(3).chain(SPRITES.iter().step_by(3)).map(|n| Sprite::test_sprite(n, 0, 0, 4)).collect();
        sprites.push(Sprite::test_sprite("missingno", 0, 0, 4));
        let atlas = Atlas::test_atlas(8, 8, sprites);
        for pass in 0..2 {
            for i in 0..SPRITE_NAMES.len() as u16 {
                let want = if i == 0 { atlas.missing() } else { atlas.sprite(SPRITE_NAMES[i as usize]) };
                assert!(std::ptr::eq(atlas.table_sprite(i), want), "entry {i} pass {pass}");
            }
            for n in 0..SPRITES.len() as u16 + 3 {
                let i = SPRITE_BASE + n;
                let want = sprite_name(i).map_or(atlas.missing(), |name| atlas.sprite(name));
                assert!(std::ptr::eq(atlas.table_sprite(i), want), "backport entry {n} pass {pass}");
            }
        }
    }
}
