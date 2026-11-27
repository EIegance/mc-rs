//! Sculpting stamps (WG-T3): the pure parts. Brushes that edit a height stamp (raise, lower, smooth, flatten, pinch) or a cave volume (carve, fill,
//! smooth), the starting shapes, the import of a 16-bit greyscale PNG, thumbnails, and the small orbit camera with picking that the sculpt window
//! draws with. Everything here works on [`mc_worldgen_config::stamps::Shape`] and is tested without a window.

use mc_worldgen_config::stamps::{PathPoint, Shape, Stamp, HEIGHT_SIDE, VOLUME_SIDE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightBrush {
    Raise,
    Lower,
    Smooth,
    Flatten,
    Pinch,
}

impl HeightBrush {
    pub const ALL: [HeightBrush; 5] = [HeightBrush::Raise, HeightBrush::Lower, HeightBrush::Smooth, HeightBrush::Flatten, HeightBrush::Pinch];
    pub fn title(self) -> &'static str {
        match self {
            HeightBrush::Raise => "Raise",
            HeightBrush::Lower => "Lower",
            HeightBrush::Smooth => "Smooth",
            HeightBrush::Flatten => "Flatten",
            HeightBrush::Pinch => "Pinch",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            HeightBrush::Raise => "Pushes the ground up under the brush.",
            HeightBrush::Lower => "Pushes the ground down under the brush.",
            HeightBrush::Smooth => "Evens out bumps.",
            HeightBrush::Flatten => "Levels the ground to the height under the first click of the stroke.",
            HeightBrush::Pinch => "Sharpens crests and creases (the opposite of smooth).",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeBrush {
    Carve,
    Fill,
    Smooth,
}

impl VolumeBrush {
    pub const ALL: [VolumeBrush; 3] = [VolumeBrush::Carve, VolumeBrush::Fill, VolumeBrush::Smooth];
    pub fn title(self) -> &'static str {
        match self {
            VolumeBrush::Carve => "Carve",
            VolumeBrush::Fill => "Fill",
            VolumeBrush::Smooth => "Smooth",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            VolumeBrush::Carve => "Hollows out a ball of air (the room grows).",
            VolumeBrush::Fill => "Fills a ball with rock again.",
            VolumeBrush::Smooth => "Rounds off the walls.",
        }
    }
}

/// Brush settings. `radius` in blocks, `strength` 0..1, `falloff` 0 (hard edge) .. 1 (soft all the way).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub radius: f64,
    pub strength: f64,
    pub falloff: f64,
    pub mirror_x: bool,
    pub mirror_z: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self { radius: 24.0, strength: 0.5, falloff: 0.6, mirror_x: false, mirror_z: false }
    }
}

fn weight(d: f64, r: f64, falloff: f64) -> f64 {
    if d >= r {
        return 0.0;
    }
    let inner = 1.0 - falloff.clamp(0.0, 1.0);
    let t = d / r;
    if t <= inner {
        1.0
    } else {
        let u = ((t - inner) / (1.0 - inner).max(1e-6)).clamp(0.0, 1.0);
        1.0 - u * u * (3.0 - 2.0 * u)
    }
}

fn mirrored(b: &Brush, x: f64, z: f64) -> Vec<(f64, f64)> {
    let mut out = vec![(x, z)];
    if b.mirror_x {
        out.push((-x, z));
    }
    if b.mirror_z {
        out.push((x, -z));
    }
    if b.mirror_x && b.mirror_z {
        out.push((-x, -z));
    }
    out
}

/// One dab of a height brush at the stamp-local position `(x, z)` (blocks from the centre). `flat_to` (blocks) is the level of Flatten.
pub fn height_dab(shape: &mut Shape, kind: HeightBrush, b: &Brush, x: f64, z: f64, flat_to: f64) {
    let Shape::Height { w, h, cell, unit, samples } = shape else { return };
    let (w, h, c, u) = (*w, *h, *cell as f64, *unit as f64);
    let before = samples.clone();
    let at = |sx: i64, sz: i64| -> f64 { before[(sz.clamp(0, h as i64 - 1) as usize) * w + sx.clamp(0, w as i64 - 1) as usize] as f64 };
    for (px, pz) in mirrored(b, x, z) {
        let (gx, gz) = (px / c + (w as f64 - 1.0) * 0.5, pz / c + (h as f64 - 1.0) * 0.5);
        let rs = b.radius / c;
        for sz in ((gz - rs).floor().max(0.0) as usize)..=((gz + rs).ceil().min(h as f64 - 1.0) as usize) {
            for sx in ((gx - rs).floor().max(0.0) as usize)..=((gx + rs).ceil().min(w as f64 - 1.0) as usize) {
                let d = (((sx as f64 - gx).powi(2) + (sz as f64 - gz).powi(2)).sqrt()) * c;
                let k = weight(d, b.radius, b.falloff) * b.strength;
                if k <= 0.0 {
                    continue;
                }
                let cur = samples[sz * w + sx] as f64;
                let avg = (at(sx as i64 - 1, sz as i64) + at(sx as i64 + 1, sz as i64) + at(sx as i64, sz as i64 - 1) + at(sx as i64, sz as i64 + 1)) * 0.25;
                let next = match kind {
                    HeightBrush::Raise => cur + k * 1.5 * u,
                    HeightBrush::Lower => cur - k * 1.5 * u,
                    HeightBrush::Smooth => cur + (avg - cur) * k.min(1.0),
                    HeightBrush::Flatten => cur + (flat_to * u - cur) * k.min(1.0),
                    HeightBrush::Pinch => cur + (cur - avg) * k.min(1.0),
                };
                samples[sz * w + sx] = next.round().clamp(-30000.0, 30000.0) as i16;
            }
        }
    }
}

/// The height (blocks) under a local position, for Flatten's first click and the picking.
pub fn height_at(shape: &Shape, x: f64, z: f64) -> Option<f64> {
    let Shape::Height { w, h, cell, unit, samples } = shape else { return None };
    let (gx, gz) = (x / *cell as f64 + (*w as f64 - 1.0) * 0.5, z / *cell as f64 + (*h as f64 - 1.0) * 0.5);
    if gx < 0.0 || gz < 0.0 || gx > (*w - 1) as f64 || gz > (*h - 1) as f64 {
        return None;
    }
    let (x0, z0) = ((gx.floor() as usize).min(*w - 2), (gz.floor() as usize).min(*h - 2));
    let (fx, fz) = (gx - x0 as f64, gz - z0 as f64);
    let s = |a: usize, b: usize| samples[b * *w + a] as f64;
    let top = s(x0, z0) + (s(x0 + 1, z0) - s(x0, z0)) * fx;
    let bot = s(x0, z0 + 1) + (s(x0 + 1, z0 + 1) - s(x0, z0 + 1)) * fx;
    Some((top + (bot - top) * fz) / *unit as f64)
}

/// Eases the samples to 0 over `margin` samples at the border, so a stamp always ends flat (the format's rule).
pub fn feather(shape: &mut Shape, margin: usize) {
    let Shape::Height { w, h, samples, .. } = shape else { return };
    let m = margin.max(1) as f64;
    for z in 0..*h {
        for x in 0..*w {
            let edge = x.min(*w - 1 - x).min(z).min(*h - 1 - z) as f64;
            if edge < m {
                let t = edge / m;
                let f = t * t * (3.0 - 2.0 * t);
                samples[z * *w + x] = (samples[z * *w + x] as f64 * f).round() as i16;
            }
        }
    }
}

/// One dab of a volume brush at the stamp-local position (blocks from the centre).
pub fn volume_dab(shape: &mut Shape, kind: VolumeBrush, b: &Brush, p: [f64; 3]) {
    let Shape::Volume { n, cell, unit, sd } = shape else { return };
    let (n, c, u) = (*n, *cell as f64, *unit as f64);
    let m = (n - 1) as f64 * 0.5;
    let before = sd.clone();
    let get = |x: i64, y: i64, z: i64| -> f64 { before[((y.clamp(0, n as i64 - 1) as usize) * n + z.clamp(0, n as i64 - 1) as usize) * n + x.clamp(0, n as i64 - 1) as usize] as f64 };
    for (px, pz) in mirrored(b, p[0], p[2]) {
        let (gx, gy, gz) = (px / c + m, p[1] / c + m, pz / c + m);
        let rs = (b.radius + c) / c;
        let range = |g: f64| ((g - rs).floor().max(0.0) as usize)..=((g + rs).ceil().min(n as f64 - 1.0) as usize);
        for y in range(gy) {
            for z in range(gz) {
                for x in range(gx) {
                    let d = ((x as f64 - gx).powi(2) + (y as f64 - gy).powi(2) + (z as f64 - gz).powi(2)).sqrt() * c;
                    let i = (y * n + z) * n + x;
                    let cur = sd[i] as f64 / u;
                    let ball = d - b.radius;
                    let next = match kind {
                        VolumeBrush::Carve => cur.min(ball),
                        VolumeBrush::Fill => cur.max(-ball),
                        VolumeBrush::Smooth => {
                            let k = weight(d, b.radius + c, b.falloff) * b.strength;
                            let avg = (get(x as i64 - 1, y as i64, z as i64) + get(x as i64 + 1, y as i64, z as i64) + get(x as i64, y as i64 - 1, z as i64) + get(x as i64, y as i64 + 1, z as i64) + get(x as i64, y as i64, z as i64 - 1) + get(x as i64, y as i64, z as i64 + 1)) / 6.0 / u;
                            cur + (avg - cur) * k.min(1.0)
                        }
                    };
                    sd[i] = (next * u).round().clamp(-127.0, 127.0) as i8;
                }
            }
        }
    }
}

/// Keeps the outer layer of a volume solid, so a room never opens onto the border of its grid (a stamp must not leak).
pub fn seal(shape: &mut Shape) {
    let Shape::Volume { n, cell, unit, sd } = shape else { return };
    let floor = (*cell as f64 * *unit as f64).round().clamp(1.0, 127.0) as i8;
    let n = *n;
    for y in 0..n {
        for z in 0..n {
            for x in 0..n {
                if x == 0 || y == 0 || z == 0 || x == n - 1 || y == n - 1 || z == n - 1 {
                    let i = (y * n + z) * n + x;
                    sd[i] = sd[i].max(floor);
                }
            }
        }
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------
// starting shapes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightPreset {
    Flat,
    Cone,
    Dome,
    Ridge,
    Crater,
    Mesa,
}

impl HeightPreset {
    pub const ALL: [HeightPreset; 6] = [HeightPreset::Flat, HeightPreset::Cone, HeightPreset::Dome, HeightPreset::Ridge, HeightPreset::Crater, HeightPreset::Mesa];
    pub fn title(self) -> &'static str {
        match self {
            HeightPreset::Flat => "Flat",
            HeightPreset::Cone => "Cone (volcano)",
            HeightPreset::Dome => "Dome (hill)",
            HeightPreset::Ridge => "Ridge",
            HeightPreset::Crater => "Crater",
            HeightPreset::Mesa => "Mesa",
        }
    }
}

/// A height stamp of `side` x `side` samples, `cell` blocks apart, peaking at `height` blocks.
pub fn new_height(preset: HeightPreset, side: usize, cell: u8, height: f64) -> Stamp {
    let side = side.clamp(*HEIGHT_SIDE.start(), *HEIGHT_SIDE.end());
    let m = (side - 1) as f64 / 2.0;
    let mut samples = vec![0i16; side * side];
    for z in 0..side {
        for x in 0..side {
            let (dx, dz) = ((x as f64 - m) / m, (z as f64 - m) / m);
            let d = (dx * dx + dz * dz).sqrt().min(1.0);
            let v = match preset {
                HeightPreset::Flat => 0.0,
                HeightPreset::Cone => 1.0 - d,
                HeightPreset::Dome => (1.0 - d * d).max(0.0).sqrt(),
                HeightPreset::Ridge => (1.0 - dz.abs()).max(0.0).powf(1.5) * (1.0 - dx.abs()).max(0.0).powf(0.6),
                HeightPreset::Crater => {
                    // a raised rim with a bowl inside
                    let rim = (-((d - 0.72) / 0.14).powi(2)).exp();
                    let bowl = if d < 0.72 { -(1.0 - (d / 0.72).powi(2)) * 0.8 } else { 0.0 };
                    rim + bowl
                }
                HeightPreset::Mesa => ((0.8 - d) / 0.1).clamp(0.0, 1.0),
            };
            samples[z * side + x] = (v * height * 8.0).round() as i16;
        }
    }
    let mut shape = Shape::Height { w: side, h: side, cell, unit: 8, samples };
    feather(&mut shape, 3);
    Stamp::new(shape)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumePreset {
    Sphere,
    Capsule,
    Box,
}

impl VolumePreset {
    pub const ALL: [VolumePreset; 3] = [VolumePreset::Sphere, VolumePreset::Capsule, VolumePreset::Box];
    pub fn title(self) -> &'static str {
        match self {
            VolumePreset::Sphere => "Sphere",
            VolumePreset::Capsule => "Capsule",
            VolumePreset::Box => "Box",
        }
    }
}

/// A cave room of `n`^3 cells (`cell` blocks), `radius` blocks wide.
pub fn new_volume(preset: VolumePreset, n: usize, cell: u8, radius: f64) -> Stamp {
    let n = n.clamp(*VOLUME_SIDE.start(), *VOLUME_SIDE.end());
    let c = cell as f64;
    let m = (n - 1) as f64 / 2.0;
    let mut sd = vec![0i8; n * n * n];
    for y in 0..n {
        for z in 0..n {
            for x in 0..n {
                let p = [(x as f64 - m) * c, (y as f64 - m) * c, (z as f64 - m) * c];
                let d = match preset {
                    VolumePreset::Sphere => (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() - radius,
                    VolumePreset::Capsule => {
                        let half = radius * 0.8;
                        let t = p[0].clamp(-half, half);
                        ((p[0] - t).powi(2) + p[1] * p[1] + p[2] * p[2]).sqrt() - radius * 0.55
                    }
                    VolumePreset::Box => {
                        let q = [p[0].abs() - radius * 0.8, p[1].abs() - radius * 0.5, p[2].abs() - radius * 0.8];
                        let out = (q[0].max(0.0).powi(2) + q[1].max(0.0).powi(2) + q[2].max(0.0).powi(2)).sqrt();
                        out + q[0].max(q[1]).max(q[2]).min(0.0)
                    }
                };
                sd[(y * n + z) * n + x] = (d * 4.0).round().clamp(-127.0, 127.0) as i8;
            }
        }
    }
    let mut shape = Shape::Volume { n, cell, unit: 4, sd };
    seal(&mut shape);
    Stamp::new(shape)
}

/// A tunnel path: a gentle S through the middle.
pub fn new_path() -> Stamp {
    Stamp::new(Shape::Path {
        points: vec![
            PathPoint { x: -32.0, y: 0.0, z: 0.0, radius: 3.0 },
            PathPoint { x: -10.0, y: 2.0, z: 8.0, radius: 3.0 },
            PathPoint { x: 10.0, y: -2.0, z: -8.0, radius: 3.0 },
            PathPoint { x: 32.0, y: 0.0, z: 0.0, radius: 3.0 },
        ],
    })
}

// ----------------------------------------------------------------------------------------------------------------------------------
// PNG import

/// The largest height map file read (it is read whole, on the UI thread).
pub const MAX_PNG_FILE: u64 = 256 << 20;
/// The most pixels a height map decodes (checked from the header, before anything is allocated).
pub const MAX_PNG_PIXELS: u64 = 64 << 20;

/// Reads a height map file, refusing one over [`MAX_PNG_FILE`] before it is read.
pub fn read_png_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_PNG_FILE {
        return Err(format!("the file is {} MiB; at most 256 MiB", len >> 20));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

/// A greyscale PNG (16-bit from Gaea / World Machine, or 8-bit) as a height stamp: the darkest pixel is 0, the brightest `height` blocks. It is
/// resampled to at most 128 x 128 samples of `cell` blocks (the Studio picks the cell so the whole picture keeps its shape) and feathered at the
/// border.
pub fn import_png(bytes: &[u8], height: f64, cell: u8) -> Result<Stamp, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    // the header's size is checked before the pixel buffer is allocated (a 65535 x 65535 header would ask for gigabytes)
    let (iw, ih) = (reader.info().width, reader.info().height);
    if u64::from(iw) * u64::from(ih) > MAX_PNG_PIXELS {
        return Err(format!("the picture is {iw} x {ih}; at most 64 megapixels"));
    }
    let mut buf = vec![0; reader.output_buffer_size().ok_or("the picture is too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("not a PNG: {e}"))?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w < 16 || h < 16 {
        return Err(format!("the picture is {w} x {h}; at least 16 x 16"));
    }
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("an indexed PNG was not expanded".into()),
    };
    let bytes_per = if info.bit_depth == png::BitDepth::Sixteen { 2 } else { 1 };
    let max = if bytes_per == 2 { 65535.0 } else { 255.0 };
    let px = |x: usize, y: usize| -> f64 {
        let i = (y * w + x) * channels * bytes_per;
        if bytes_per == 2 {
            u16::from_be_bytes([buf[i], buf[i + 1]]) as f64 / max
        } else {
            buf[i] as f64 / max
        }
    };
    let (ow, oh) = (w.min(*HEIGHT_SIDE.end()), h.min(*HEIGHT_SIDE.end()));
    let mut vals = vec![0f64; ow * oh];
    for oy in 0..oh {
        for ox in 0..ow {
            // (a box average of the source pixels this sample covers)
            let (x0, x1) = (ox * w / ow, ((ox + 1) * w / ow).max(ox * w / ow + 1).min(w));
            let (y0, y1) = (oy * h / oh, ((oy + 1) * h / oh).max(oy * h / oh + 1).min(h));
            let mut s = 0.0;
            let mut n = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    s += px(x, y);
                    n += 1.0;
                }
            }
            vals[oy * ow + ox] = s / n;
        }
    }
    let (lo, hi) = vals.iter().fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let span = (hi - lo).max(1e-9);
    let samples: Vec<i16> = vals.iter().map(|v| ((v - lo) / span * height * 8.0).round().clamp(0.0, 30000.0) as i16).collect();
    let mut shape = Shape::Height { w: ow, h: oh, cell, unit: 8, samples };
    feather(&mut shape, 3);
    Ok(Stamp::new(shape))
}

// ----------------------------------------------------------------------------------------------------------------------------------
// thumbnails

/// A square greyscale thumbnail (`px` x `px`, 0..255): heights as shading, volumes as the middle slice, paths seen from above.
pub fn thumbnail(stamp: &Stamp, px: usize) -> Vec<u8> {
    let mut out = vec![24u8; px * px];
    match &stamp.shape {
        Shape::Height { w, h, cell, .. } => {
            let (lo, hi) = mc_worldgen_config::stamps::height_range(stamp);
            let span = (hi - lo).max(1.0);
            let (ex, ez) = (*w as f64 * *cell as f64 * 0.5, *h as f64 * *cell as f64 * 0.5);
            for j in 0..px {
                for i in 0..px {
                    let (x, z) = ((i as f64 / px as f64 * 2.0 - 1.0) * ex, (j as f64 / px as f64 * 2.0 - 1.0) * ez);
                    if let Some((v, _)) = stamp.height_sample(x, z) {
                        out[j * px + i] = (40.0 + (v - lo) / span * 200.0).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        Shape::Volume { n, cell, .. } => {
            let e = *n as f64 * *cell as f64 * 0.5;
            for j in 0..px {
                for i in 0..px {
                    let (x, z) = ((i as f64 / px as f64 * 2.0 - 1.0) * e, (j as f64 / px as f64 * 2.0 - 1.0) * e);
                    let d = stamp.sdf(x, 0.0, z);
                    out[j * px + i] = if d < 0.0 { (200.0 + d.max(-8.0) * 4.0) as u8 } else { 24 };
                }
            }
        }
        Shape::Path { .. } => {
            let e = stamp.half_extent().max(8.0);
            for j in 0..px {
                for i in 0..px {
                    let (x, z) = ((i as f64 / px as f64 * 2.0 - 1.0) * e, (j as f64 / px as f64 * 2.0 - 1.0) * e);
                    // the closest the tube comes over this spot, over the stamp's heights
                    let d = (-12..=12).map(|k| stamp.sdf(x, k as f64 * 2.0, z)).fold(f64::MAX, f64::min);
                    out[j * px + i] = if d < 0.0 { 210 } else { 24 };
                }
            }
        }
    }
    out
}

// ----------------------------------------------------------------------------------------------------------------------------------
// orbit camera

/// A camera that orbits a point; world units are blocks, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: f64,
    pub pitch: f64,
    pub dist: f64,
    pub target: [f64; 3],
}

impl Default for Orbit {
    fn default() -> Self {
        Self { yaw: 0.6, pitch: 0.55, dist: 260.0, target: [0.0, 8.0, 0.0] }
    }
}

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

impl Orbit {
    pub fn eye(&self) -> V3 {
        let (cy, sy, cp, sp) = (self.yaw.cos(), self.yaw.sin(), self.pitch.cos(), self.pitch.sin());
        [self.target[0] + self.dist * cp * sy, self.target[1] + self.dist * sp, self.target[2] + self.dist * cp * cy]
    }

    /// (right, up, forward) unit vectors.
    fn basis(&self) -> (V3, V3, V3) {
        let f = norm(sub(self.target, self.eye()));
        let r = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(r, f);
        (r, u, f)
    }

    /// The screen position of a world point in a viewport of `size` px (vertical field of view 50 degrees); `None` behind the camera. The third
    /// value is the depth.
    pub fn project(&self, p: V3, size: (f32, f32)) -> Option<(f32, f32, f64)> {
        let (r, u, f) = self.basis();
        let d = sub(p, self.eye());
        let z = dot(d, f);
        if z < 1.0 {
            return None;
        }
        let k = (size.1 as f64 * 0.5) / (25f64.to_radians().tan());
        Some(((size.0 as f64 * 0.5 + dot(d, r) / z * k) as f32, (size.1 as f64 * 0.5 - dot(d, u) / z * k) as f32, z))
    }

    /// The ray through a viewport position: (origin, unit direction).
    pub fn ray(&self, sx: f32, sy: f32, size: (f32, f32)) -> (V3, V3) {
        let (r, u, f) = self.basis();
        let k = (size.1 as f64 * 0.5) / (25f64.to_radians().tan());
        let (dx, dy) = (sx as f64 - size.0 as f64 * 0.5, size.1 as f64 * 0.5 - sy as f64);
        let d = norm([f[0] * k + r[0] * dx + u[0] * dy, f[1] * k + r[1] * dx + u[1] * dy, f[2] * k + r[2] * dx + u[2] * dy]);
        (self.eye(), d)
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx as f64 * 0.01;
        self.pitch = (self.pitch + dy as f64 * 0.01).clamp(0.05, 1.5);
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.dist = (self.dist * (-scroll as f64 * 0.002).exp()).clamp(30.0, 1200.0);
    }
}

/// Where a ray first meets the surface of a height stamp (local blocks): marches in steps of 2 blocks, then refines.
pub fn pick_height(shape: &Shape, origin: V3, dir: V3) -> Option<V3> {
    let Shape::Height { w, h, cell, .. } = shape else { return None };
    let (ex, ez) = (*w as f64 * *cell as f64 * 0.5, *h as f64 * *cell as f64 * 0.5);
    let far = 4000.0;
    let mut t = 0.0;
    let mut last: Option<(f64, f64)> = None;
    while t < far {
        let p = [origin[0] + dir[0] * t, origin[1] + dir[1] * t, origin[2] + dir[2] * t];
        if p[0].abs() <= ex && p[2].abs() <= ez {
            let g = height_at(shape, p[0], p[2]).unwrap_or(0.0);
            let above = p[1] - g;
            if above <= 0.0 {
                // refine between the previous step and this one
                let (mut a, mut b) = (last.map_or(t - 2.0, |l| l.0), t);
                for _ in 0..12 {
                    let m = (a + b) * 0.5;
                    let q = [origin[0] + dir[0] * m, origin[1] + dir[1] * m, origin[2] + dir[2] * m];
                    if q[1] - height_at(shape, q[0], q[2]).unwrap_or(0.0) <= 0.0 {
                        b = m;
                    } else {
                        a = m;
                    }
                }
                let q = [origin[0] + dir[0] * b, origin[1] + dir[1] * b, origin[2] + dir[2] * b];
                return Some([q[0], height_at(shape, q[0], q[2]).unwrap_or(q[1]), q[2]]);
            }
            last = Some((t, above));
        } else {
            last = None;
        }
        t += 2.0;
    }
    None
}

/// Where a ray first meets the inside of a room (volume) or tube (path): the first point with a negative signed distance; failing that, the
/// point of the ray closest to the centre. Always a point near the stamp.
pub fn pick_volume(stamp: &Stamp, origin: V3, dir: V3) -> V3 {
    let half = stamp.half_height();
    let mut t = 0.0;
    let mut best = (f64::MAX, origin);
    while t < 3000.0 {
        let p = [origin[0] + dir[0] * t, origin[1] + dir[1] * t, origin[2] + dir[2] * t];
        let d = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        if d < best.0 {
            best = (d, p);
        }
        if d <= half * 1.8 && stamp.sdf(p[0], p[1], p[2]) < 0.0 {
            return p;
        }
        t += 1.0;
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raise_and_lower_move_the_ground_by_the_strength_and_mirror_works() {
        let mut s = new_height(HeightPreset::Flat, 32, 4, 10.0);
        let b = Brush { radius: 20.0, strength: 1.0, falloff: 0.5, mirror_x: true, mirror_z: false };
        height_dab(&mut s.shape, HeightBrush::Raise, &b, 24.0, 0.0, 0.0);
        let up = height_at(&s.shape, 24.0, 0.0).unwrap();
        assert!((up - 1.5).abs() < 0.3, "{up}");
        assert!((height_at(&s.shape, -24.0, 0.0).unwrap() - up).abs() < 1e-9, "the mirror dab");
        assert_eq!(height_at(&s.shape, 0.0, 40.0).unwrap(), 0.0, "far from the brush");
        height_dab(&mut s.shape, HeightBrush::Lower, &b, 24.0, 0.0, 0.0);
        assert!(height_at(&s.shape, 24.0, 0.0).unwrap().abs() < 0.2);
        // flatten pulls toward the level
        height_dab(&mut s.shape, HeightBrush::Flatten, &Brush { mirror_x: false, ..b }, 0.0, 0.0, 5.0);
        assert!(height_at(&s.shape, 0.0, 0.0).unwrap() > 3.0);
    }

    #[test]
    fn presets_feather_to_zero_at_the_border_and_round_trip() {
        for p in HeightPreset::ALL {
            let s = new_height(p, 48, 4, 40.0);
            let Shape::Height { w, h, samples, .. } = &s.shape else { panic!() };
            for i in 0..*w {
                assert_eq!(samples[i], 0, "{p:?} top edge");
                assert_eq!(samples[(h - 1) * w + i], 0, "{p:?} bottom edge");
            }
            assert_eq!(Stamp::decode(&s.encode()).unwrap(), s);
        }
        let cone = new_height(HeightPreset::Cone, 48, 4, 40.0);
        assert!(height_at(&cone.shape, 0.0, 0.0).unwrap() > 36.0);
    }

    #[test]
    fn volume_brushes_carve_fill_and_never_open_the_border() {
        let mut v = new_volume(VolumePreset::Sphere, 32, 1, 6.0);
        assert!(v.sdf(0.0, 0.0, 0.0) < -5.0 && v.sdf(10.0, 0.0, 0.0) > 3.0);
        let b = Brush { radius: 5.0, ..Brush::default() };
        volume_dab(&mut v.shape, VolumeBrush::Carve, &b, [10.0, 0.0, 0.0]);
        assert!(v.sdf(10.0, 0.0, 0.0) < -3.0, "carved: {}", v.sdf(10.0, 0.0, 0.0));
        volume_dab(&mut v.shape, VolumeBrush::Fill, &b, [10.0, 0.0, 0.0]);
        assert!(v.sdf(10.0, 0.0, 0.0) > 3.0, "filled: {}", v.sdf(10.0, 0.0, 0.0));
        // a carve reaching the border is sealed again
        volume_dab(&mut v.shape, VolumeBrush::Carve, &Brush { radius: 12.0, ..b }, [14.0, 0.0, 0.0]);
        seal(&mut v.shape);
        let Shape::Volume { n, sd, .. } = &v.shape else { panic!() };
        assert!(sd.iter().enumerate().all(|(i, &s)| {
            let (x, z, y) = (i % n, (i / n) % n, i / (n * n));
            !(x == 0 || y == 0 || z == 0 || x == n - 1 || y == n - 1 || z == n - 1) || s > 0
        }));
        assert_eq!(Stamp::decode(&v.encode()).unwrap(), v);
    }

    #[test]
    fn a_png_with_16_bit_samples_becomes_a_height_stamp() {
        // a 64 x 64 16-bit greyscale ramp left to right
        let (w, h) = (64u32, 64u32);
        let mut raw = Vec::new();
        for _y in 0..h {
            for x in 0..w {
                raw.extend_from_slice(&((x * 1024) as u16).to_be_bytes());
            }
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Sixteen);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(&raw).unwrap();
        }
        let s = import_png(&out, 60.0, 4).unwrap();
        let Shape::Height { w, h, .. } = &s.shape else { panic!() };
        assert_eq!((*w, *h), (64, 64));
        // the right side of the middle row is the highest, the left the lowest; the border row is feathered to 0
        let hi = height_at(&s.shape, 100.0, 0.0).unwrap();
        let lo = height_at(&s.shape, -100.0, 0.0).unwrap();
        assert!(hi > lo + 10.0, "{hi} vs {lo}");
        assert!(import_png(b"nope", 60.0, 4).is_err());
    }

    #[test]
    fn a_png_header_of_60000_squared_is_refused_before_any_allocation() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 16, 16);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(&[0u8; 256]).unwrap();
        }
        // the IHDR chunk: length at 8, type at 12, data 16..29, CRC 29..33 (patched, then its CRC redone)
        out[16..20].copy_from_slice(&60_000u32.to_be_bytes());
        out[20..24].copy_from_slice(&60_000u32.to_be_bytes());
        let crc = crc32(&out[12..29]);
        out[29..33].copy_from_slice(&crc.to_be_bytes());
        let err = import_png(&out, 60.0, 4).unwrap_err();
        assert!(err.contains("megapixels"), "{err}");
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }

    #[test]
    fn the_camera_projects_and_picks_back_the_same_point() {
        let cam = Orbit::default();
        let size = (800.0, 600.0);
        let p = [20.0, 5.0, -10.0];
        let (sx, sy, _) = cam.project(p, size).unwrap();
        let (o, d) = cam.ray(sx, sy, size);
        // the ray passes within a block of the point
        let t = dot(sub(p, o), d);
        let q = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
        let miss = sub(q, p);
        assert!(dot(miss, miss).sqrt() < 0.5, "{miss:?}");
        // picking the cone hits the ground near the point under the ray
        let cone = new_height(HeightPreset::Cone, 48, 4, 40.0);
        let hit = pick_height(&cone.shape, o, d).unwrap();
        assert!((height_at(&cone.shape, hit[0], hit[2]).unwrap() - hit[1]).abs() < 0.2);
    }

    #[test]
    fn thumbnails_have_the_requested_size() {
        for s in [new_height(HeightPreset::Dome, 32, 4, 20.0), new_volume(VolumePreset::Capsule, 24, 1, 8.0), new_path()] {
            let t = thumbnail(&s, 48);
            assert_eq!(t.len(), 48 * 48);
            assert!(t.iter().any(|&v| v > 100), "something is drawn");
        }
    }
}
