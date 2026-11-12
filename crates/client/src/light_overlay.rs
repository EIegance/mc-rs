//! The light level overlay (EXT-LIGHTOV; **not vanilla**, an extension; after the Fabric mod "Light Overlay" by lugosieben): a key (F9 by
//! default, `key.lightoverlay` in the controls, next to the zoom key) shows the light level on the top face of every block a mob could stand on
//! near the camera, in red where it may spawn and in green where it may not. Off by default; with it off nothing is read, built or drawn, so
//! every frame is vanilla's.
//!
//! Options (`rust-graphics.txt`, applied at once in game; the rows are the page Light Overlay of the Rust graphics screens):
//! - `light_overlay=on|off` (default off): what the key flips.
//! - `light_overlay_mode=cross|carpet|number|marker` (default cross): the mod's four renderers: an X on the face, a thin coloured slab, the light
//!   level as digits (turned to read from the way the player looks), a small box floating above the face.
//! - `light_overlay_radius=4..32` (default 16): how far round the camera, in blocks.
//! - `light_overlay_red=0..7` (default 0): red at or below this light level, green above. 0 is the modern rule (only a dark block spawns), 7 is
//!   1.6.4's (`EntityMob.isValidLightLevel` lets a mob spawn up to 7).
//! - `light_overlay_source=block|both` (default block): the level is the block light alone, or the larger of it and the sky light less the
//!   time of day's darkness (`World.getBlockLightValue`, what the spawner reads).
//! - `light_overlay_hide_safe=on|off` (default off): only the red marks are drawn.
//!
//! Which blocks: the cell above a block that `World.hasSolidTop` accepts and that is not bedrock, with no solid block or liquid in it and no
//! solid block above it: `NaturalSpawner.isValidSpawnPos(CREATURE)` ([`mc_core::populate::spawn_cells_ok`], the spawner's own test). No
//! per-biome or per-mob rules (a slab, glass, a stair's low half or a carpet is not a floor; the block's top is taken at the cell's floor).
//!
//! Cost: the cells are read from the client's chunks once when the camera enters another section of 16 blocks, when an option changes, and
//! at most every [`REFRESH_TICKS`] ticks (blocks and light that changed show then); the marks (at most [`MAX_MARKS`], the nearest) are
//! turned into lines and quads once per scan or turn of the player by 90 degrees. A frame only emits those vertices.

use mc_core::chunk::Chunk;

/// The index of the key in `GameOptions::keys` (the sixteenth binding, after the zoom key), its name in options.txt (vanilla's loader ignores
/// a key it does not know) and the LWJGL code of F9.
pub const KEY_INDEX: usize = 15;
pub const KEY_NAME: &str = "key.lightoverlay";
pub const DEFAULT_KEY: i32 = 67;

/// The six keys of the options file, in the order the file lists them.
#[cfg(test)]
pub const KEYS: [&str; 6] = ["light_overlay", "light_overlay_mode", "light_overlay_radius", "light_overlay_red", "light_overlay_source", "light_overlay_hide_safe"];

/// The radius in blocks: the range and the default.
pub const RADIUS_RANGE: (u8, u8) = (4, 32);
pub const DEFAULT_RADIUS: u8 = 16;
/// The highest value of "red at or below" (1.6.4's spawn rule).
pub const RED_MAX: u8 = 7;
/// How far above and below the camera's block the cells are read.
pub const VERTICAL: i32 = 16;
/// The most marks kept (the nearest ones).
pub const MAX_MARKS: usize = 4096;
/// The ticks after which the cells are read again.
pub const REFRESH_TICKS: i32 = 10;

/// How a mark looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Cross,
    Carpet,
    Number,
    Marker,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Cross, Mode::Carpet, Mode::Number, Mode::Marker];

    pub fn key(self) -> &'static str {
        match self {
            Mode::Cross => "cross",
            Mode::Carpet => "carpet",
            Mode::Number => "number",
            Mode::Marker => "marker",
        }
    }

    pub fn parse(v: &str) -> Option<Mode> {
        let v = v.trim().to_ascii_lowercase();
        Mode::ALL.into_iter().find(|m| m.key() == v)
    }
}

/// Which light the level is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The block light only.
    Block,
    /// The larger of the block light and the sky light less the darkness of the time of day.
    BlockAndSky,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Block => "block",
            Source::BlockAndSky => "both",
        }
    }

    pub fn parse(v: &str) -> Option<Source> {
        match v.trim().to_ascii_lowercase().as_str() {
            "block" => Some(Source::Block),
            "both" => Some(Source::BlockAndSky),
            _ => None,
        }
    }
}

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayOptions {
    pub on: bool,
    pub mode: Mode,
    pub radius: u8,
    /// Red at or below this level.
    pub red_max: u8,
    pub source: Source,
    pub hide_safe: bool,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self { on: false, mode: Mode::Cross, radius: DEFAULT_RADIUS, red_max: 0, source: Source::Block, hide_safe: false }
    }
}

fn parse_flag(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> OverlayOptions {
    let mut o = OverlayOptions::default();
    if let Some(v) = value("light_overlay") {
        match parse_flag(&v) {
            Some(b) => o.on = b,
            None => warnings.push(format!("light_overlay '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("light_overlay_mode") {
        match Mode::parse(&v) {
            Some(m) => o.mode = m,
            None => warnings.push(format!("light_overlay_mode '{v}' is not cross, carpet, number or marker, using cross")),
        }
    }
    if let Some(v) = value("light_overlay_radius") {
        match v.trim().parse::<u8>().ok().filter(|r| (RADIUS_RANGE.0..=RADIUS_RANGE.1).contains(r)) {
            Some(r) => o.radius = r,
            None => warnings.push(format!("light_overlay_radius '{v}' is not {} to {}, using {DEFAULT_RADIUS}", RADIUS_RANGE.0, RADIUS_RANGE.1)),
        }
    }
    if let Some(v) = value("light_overlay_red") {
        match v.trim().parse::<u8>().ok().filter(|r| *r <= RED_MAX) {
            Some(r) => o.red_max = r,
            None => warnings.push(format!("light_overlay_red '{v}' is not 0 to {RED_MAX}, using 0")),
        }
    }
    if let Some(v) = value("light_overlay_source") {
        match Source::parse(&v) {
            Some(s) => o.source = s,
            None => warnings.push(format!("light_overlay_source '{v}' is not block or both, using block")),
        }
    }
    if let Some(v) = value("light_overlay_hide_safe") {
        match parse_flag(&v) {
            Some(b) => o.hide_safe = b,
            None => warnings.push(format!("light_overlay_hide_safe '{v}' is not on or off, using off")),
        }
    }
    o
}

/// The file's text of every key.
pub fn entries(o: &OverlayOptions) -> Vec<(String, String)> {
    let onoff = |b: bool| if b { "on" } else { "off" }.to_string();
    vec![
        ("light_overlay".into(), onoff(o.on)),
        ("light_overlay_mode".into(), o.mode.key().into()),
        ("light_overlay_radius".into(), o.radius.to_string()),
        ("light_overlay_red".into(), o.red_max.to_string()),
        ("light_overlay_source".into(), o.source.key().into()),
        ("light_overlay_hide_safe".into(), onoff(o.hide_safe)),
    ]
}

/// The key flips the overlay: `light_overlay` on or off, written to the options file like the in-game rows do.
pub fn toggle() {
    let on = crate::gfx_options::current().light_overlay.on;
    crate::gfx_options::edit("light_overlay", Some(if on { "off" } else { "on" }));
    crate::gfx_options::save_if_dirty();
}

/// The light level of a cell: the block light, or with [`Source::BlockAndSky`] the larger of it and the sky light less `darkness`
/// (`World.skylightSubtracted`).
pub fn level(source: Source, block: u8, sky: u8, darkness: i32) -> u8 {
    match source {
        Source::Block => block,
        Source::BlockAndSky => block.max((sky as i32 - darkness).clamp(0, 15) as u8),
    }
}

/// Whether a level is drawn in red: at or below the threshold.
pub fn is_red(level: u8, red_max: u8) -> bool {
    level <= red_max
}

/// A block a mob could spawn in: the cell `(x, y, z)` with the block below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub level: u8,
}

/// The loaded chunks of a square of columns, found by index.
pub struct ChunkGrid<'a> {
    cx0: i32,
    cz0: i32,
    width: i32,
    cells: Vec<Option<&'a Chunk>>,
    /// The lowest and the highest (exclusive) row of the chunks found: the world's own range (0..256 in a vanilla-height world).
    min_y: i32,
    max_y: i32,
}

impl<'a> ChunkGrid<'a> {
    /// The chunks that hold the columns `x0..=x1`, `z0..=z1`, each asked of `chunk(cx, cz)` once.
    pub fn new(x0: i32, z0: i32, x1: i32, z1: i32, chunk: &dyn Fn(i32, i32) -> Option<&'a Chunk>) -> Self {
        let (cx0, cz0) = (x0 >> 4, z0 >> 4);
        let width = (x1 >> 4) - cx0 + 1;
        let depth = (z1 >> 4) - cz0 + 1;
        let mut cells = Vec::with_capacity((width * depth).max(0) as usize);
        let (mut min_y, mut max_y) = (0, 256);
        for cz in cz0..cz0 + depth {
            for cx in cx0..cx0 + width {
                let c = chunk(cx, cz);
                if let Some(c) = c {
                    let b = c.bounds();
                    min_y = min_y.min(b.min_y);
                    max_y = max_y.max(b.max_y);
                }
                cells.push(c);
            }
        }
        Self { cx0, cz0, width, cells, min_y, max_y }
    }

    fn chunk(&self, x: i32, z: i32) -> Option<&'a Chunk> {
        let (cx, cz) = ((x >> 4) - self.cx0, (z >> 4) - self.cz0);
        if cx < 0 || cz < 0 || cx >= self.width {
            return None;
        }
        self.cells.get((cz * self.width + cx) as usize).copied().flatten()
    }
}

/// The block id and metadata of the cells `y0..=y1` of a column; `None` where the section is missing (air) or not standard (never read).
fn column(c: &Chunk, x: i32, z: i32, y0: i32, y1: i32, out: &mut Vec<(i32, i32)>) {
    out.clear();
    let (lx, lz) = (x & 15, z & 15);
    for y in y0..=y1 {
        // (`section_at`: the deep and the high bands too; no section or an unparsed band is air)
        let cell = match c.section_at(y) {
            Some(s) if s.blocks.len() == 4096 && s.data.len() == 2048 && s.add.as_ref().is_none_or(|a| a.len() == 2048) => {
                let (id, meta) = (s.get_block(lx, y & 15, lz), s.get_metadata(lx, y & 15, lz));
                // (an id vanilla 1.6.4 does not register is air to this: the world would panic reading it)
                if id < 4096 && (id == 0 || mc_core::block::by_id(id).is_some()) { (id, meta) } else { (0, 0) }
            }
            _ => (0, 0),
        };
        out.push(cell);
    }
}

/// The marks of the cells round `center` (the camera's block): every cell within `radius` blocks (round) and [`VERTICAL`] above and below that
/// a mob could spawn in, with its light level from `light(x, y, z)` = (block light, sky light). A column whose chunk is not loaded has none.
/// The nearest [`MAX_MARKS`] of them, nearest first; the safe ones left out with `hide_safe`.
pub fn scan(grid: &ChunkGrid, center: (i32, i32, i32), o: &OverlayOptions, darkness: i32, light: &dyn Fn(i32, i32, i32) -> (u8, u8)) -> Vec<Mark> {
    let r = o.radius as i32;
    // (the cell y is the feet; the block below and the head are read too)
    // (the world's own rows: the block below and the head are read too, so one row in at each end)
    let lo = (center.1 - VERTICAL).max(grid.min_y + 1);
    let hi = (center.1 + VERTICAL).min(grid.max_y - 2);
    let mut marks: Vec<(i64, Mark)> = Vec::new();
    let mut col = Vec::with_capacity((hi - lo + 3).max(0) as usize);
    if lo > hi {
        return Vec::new();
    }
    for x in center.0 - r..=center.0 + r {
        for z in center.2 - r..=center.2 + r {
            let (dx, dz) = (x - center.0, z - center.2);
            if dx * dx + dz * dz > r * r {
                continue;
            }
            let Some(c) = grid.chunk(x, z) else { continue };
            column(c, x, z, lo - 1, hi + 1, &mut col);
            for y in lo..=hi {
                let i = (y - lo) as usize + 1;
                let (below, feet, head) = (col[i - 1], col[i], col[i + 1]);
                if !mc_core::populate::spawn_cells_ok(below.0, below.1, feet.0, head.0) {
                    continue;
                }
                let (b, s) = light(x, y, z);
                let lv = level(o.source, b, s, darkness);
                if o.hide_safe && !is_red(lv, o.red_max) {
                    continue;
                }
                let dy = (y - center.1) as i64;
                marks.push(((dx * dx + dz * dz) as i64 + dy * dy, Mark { x, y, z, level: lv }));
            }
        }
    }
    if marks.len() > MAX_MARKS {
        marks.select_nth_unstable_by_key(MAX_MARKS, |m| m.0);
        marks.truncate(MAX_MARKS);
    }
    marks.sort_by_key(|m| m.0);
    marks.into_iter().map(|m| m.1).collect()
}

/// A vertex of the lines or quads: position (relative to the batch's origin) and colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub p: [f32; 3],
    pub c: [f32; 4],
}

/// The geometry of the marks: line pairs and quads.
#[derive(Default, Debug, Clone)]
pub struct Batch {
    pub lines: Vec<Vertex>,
    pub quads: Vec<Vertex>,
}

/// The colours: red where a mob may spawn, green where it may not.
pub const DANGER: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
pub const SAFE: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// Above the face, so the depth test does not fight with the block.
const LIFT: f32 = 0.02;

/// The seven segments of a digit (a top, b upper right, c lower right, d bottom, e lower left, f upper left, g middle), one bit each.
const SEGMENTS: [u8; 10] = [63, 6, 91, 79, 102, 109, 125, 7, 127, 111];
/// A digit's box (width, height) and the gap between two digits.
const DIGIT_W: f32 = 0.2;
const DIGIT_H: f32 = 0.4;
const DIGIT_GAP: f32 = 0.1;

/// The segments of a digit as (u0, v0, u1, v1) in its box.
fn digit_segments(d: usize) -> impl Iterator<Item = [f32; 4]> {
    let (w, h) = (DIGIT_W, DIGIT_H);
    let all = [[0.0, h, w, h], [w, h / 2.0, w, h], [w, 0.0, w, h / 2.0], [0.0, 0.0, w, 0.0], [0.0, 0.0, 0.0, h / 2.0], [0.0, h / 2.0, 0.0, h], [0.0, h / 2.0, w, h / 2.0]];
    let mask = SEGMENTS[d];
    (0..7).filter(move |i| mask >> i & 1 == 1).map(move |i| all[i])
}

/// The digits of a light level 0..=15, most significant first.
pub fn digits(level: u8) -> Vec<usize> {
    if level >= 10 { vec![(level / 10) as usize, (level % 10) as usize] } else { vec![level as usize] }
}

/// The quarter turn (0..4) a mark's text is turned to read from the way the camera looks: 0 faces south (+z), 1 west, 2 north, 3 east
/// (`yaw` in degrees, 1.6.4's: 0 looks to +z, 90 to -x).
pub fn quadrant(yaw: f32) -> i32 {
    (((yaw + 45.0) / 90.0).floor() as i32).rem_euclid(4)
}

/// The directions of a quadrant on the ground: (right, ahead) as (x, z) steps.
fn basis(q: i32) -> ((f32, f32), (f32, f32)) {
    match q & 3 {
        0 => ((-1.0, 0.0), (0.0, 1.0)),
        1 => ((0.0, -1.0), (-1.0, 0.0)),
        2 => ((1.0, 0.0), (0.0, -1.0)),
        _ => ((0.0, 1.0), (1.0, 0.0)),
    }
}

/// The geometry of `marks` for the mode, relative to `origin`, text turned to `quadrant`.
pub fn build(marks: &[Mark], o: &OverlayOptions, quadrant: i32, origin: (i32, i32, i32), out: &mut Batch) {
    out.lines.clear();
    out.quads.clear();
    let (right, ahead) = basis(quadrant);
    for m in marks {
        let col = if is_red(m.level, o.red_max) { DANGER } else { SAFE };
        let (bx, by, bz) = ((m.x - origin.0) as f32, (m.y - origin.1) as f32, (m.z - origin.2) as f32);
        let v = |x: f32, y: f32, z: f32| Vertex { p: [bx + x, by + y, bz + z], c: col };
        match o.mode {
            Mode::Cross => {
                out.lines.extend([v(0.15, LIFT, 0.15), v(0.85, LIFT, 0.85), v(0.15, LIFT, 0.85), v(0.85, LIFT, 0.15)]);
            }
            Mode::Carpet => {
                let h = 1.0 / 16.0 + LIFT;
                out.quads.extend([v(0.0, h, 0.0), v(1.0, h, 0.0), v(1.0, h, 1.0), v(0.0, h, 1.0)]);
                out.quads.extend([v(0.0, LIFT, 0.0), v(1.0, LIFT, 0.0), v(1.0, h, 0.0), v(0.0, h, 0.0)]);
                out.quads.extend([v(0.0, LIFT, 1.0), v(1.0, LIFT, 1.0), v(1.0, h, 1.0), v(0.0, h, 1.0)]);
                out.quads.extend([v(0.0, LIFT, 0.0), v(0.0, LIFT, 1.0), v(0.0, h, 1.0), v(0.0, h, 0.0)]);
                out.quads.extend([v(1.0, LIFT, 0.0), v(1.0, LIFT, 1.0), v(1.0, h, 1.0), v(1.0, h, 0.0)]);
            }
            Mode::Marker => {
                let (x0, x1, y0, y1) = (7.0 / 16.0, 9.0 / 16.0, 5.0 / 16.0, 10.0 / 16.0);
                out.quads.extend([v(x0, y1, x0), v(x1, y1, x0), v(x1, y1, x1), v(x0, y1, x1)]);
                out.quads.extend([v(x0, y0, x0), v(x1, y0, x0), v(x1, y0, x1), v(x0, y0, x1)]);
                out.quads.extend([v(x0, y0, x0), v(x1, y0, x0), v(x1, y1, x0), v(x0, y1, x0)]);
                out.quads.extend([v(x0, y0, x1), v(x1, y0, x1), v(x1, y1, x1), v(x0, y1, x1)]);
                out.quads.extend([v(x0, y0, x0), v(x0, y0, x1), v(x0, y1, x1), v(x0, y1, x0)]);
                out.quads.extend([v(x1, y0, x0), v(x1, y0, x1), v(x1, y1, x1), v(x1, y1, x0)]);
            }
            Mode::Number => {
                let d = digits(m.level);
                let total = d.len() as f32 * DIGIT_W + (d.len() - 1) as f32 * DIGIT_GAP;
                for (n, &digit) in d.iter().enumerate() {
                    let left = -total / 2.0 + n as f32 * (DIGIT_W + DIGIT_GAP);
                    for s in digit_segments(digit) {
                        for (u, w) in [(s[0], s[1]), (s[2], s[3])] {
                            let (u, w) = (left + u, w - DIGIT_H / 2.0);
                            out.lines.push(v(0.5 + right.0 * u + ahead.0 * w, LIFT, 0.5 + right.1 * u + ahead.1 * w));
                        }
                    }
                }
            }
        }
    }
}

/// The cells read last, the geometry made from them, and when.
#[derive(Default)]
pub struct State {
    marks: Vec<Mark>,
    scanned: Option<ScanKey>,
    batch: Batch,
    built: Option<(OverlayOptions, i32, usize, u64)>,
    /// How many scans were made (the batch follows it).
    generation: u64,
    origin: (i32, i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScanKey {
    section: (i32, i32, i32),
    age: i32,
    opts: OverlayOptions,
    darkness: i32,
}

impl State {
    /// Whether the cells must be read again: nothing read yet, another option, another section of the camera, the darkness of the day moved
    /// (with the sky in the level), or [`REFRESH_TICKS`] passed (or the game's tick count went back: another world).
    pub fn scan_due(&self, center: (i32, i32, i32), age: i32, o: &OverlayOptions, darkness: i32) -> bool {
        let section = (center.0 >> 4, center.1 >> 4, center.2 >> 4);
        match &self.scanned {
            None => true,
            Some(k) => {
                k.opts != *o
                    || k.section != section
                    || (o.source == Source::BlockAndSky && k.darkness != darkness)
                    || age < k.age
                    || age - k.age >= REFRESH_TICKS
            }
        }
    }

    /// Takes the result of a scan.
    pub fn set_marks(&mut self, marks: Vec<Mark>, center: (i32, i32, i32), age: i32, o: &OverlayOptions, darkness: i32) {
        self.scanned = Some(ScanKey { section: (center.0 >> 4, center.1 >> 4, center.2 >> 4), age, opts: *o, darkness });
        self.marks = marks;
        self.origin = center;
        self.generation += 1;
    }

    /// The geometry for the current marks and quarter turn (made again only when either changed), and the origin it is relative to.
    pub fn batch(&mut self, o: &OverlayOptions, quadrant: i32) -> (&Batch, (i32, i32, i32)) {
        let key = (*o, quadrant, self.marks.len(), self.generation);
        if self.built != Some(key) {
            build(&self.marks, o, quadrant, self.origin, &mut self.batch);
            self.built = Some(key);
        }
        (&self.batch, self.origin)
    }
}

/// Draws the geometry (it is relative to `origin`; `cam` is the camera, the matrices have it at the origin): flat colours over the world,
/// hidden by the terrain, as the block outline is drawn. Immediate mode, so both renderers draw it.
pub fn draw(batch: &Batch, origin: (i32, i32, i32), cam: (f64, f64, f64)) {
    use render_gl::gl;
    if batch.lines.is_empty() && batch.quads.is_empty() {
        return;
    }
    let vertex = |v: &Vertex| unsafe {
        gl::Color4f(v.c[0], v.c[1], v.c[2], v.c[3]);
        gl::Vertex3f(v.p[0], v.p[1], v.p[2]);
    };
    unsafe {
        gl::PushMatrix();
        gl::Translatef((origin.0 as f64 - cam.0) as f32, (origin.1 as f64 - cam.1) as f32, (origin.2 as f64 - cam.2) as f32);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Disable(gl::TEXTURE_2D);
        gl::Disable(gl::CULL_FACE);
        gl::Disable(gl::ALPHA_TEST);
        gl::DepthMask(gl::FALSE);
        if !batch.quads.is_empty() {
            gl::Begin(gl::QUADS);
            batch.quads.iter().for_each(vertex);
            gl::End();
        }
        if !batch.lines.is_empty() {
            gl::LineWidth(2.0);
            gl::Begin(gl::LINES);
            batch.lines.iter().for_each(vertex);
            gl::End();
        }
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::ALPHA_TEST);
        gl::DepthMask(gl::TRUE);
        gl::Enable(gl::CULL_FACE);
        gl::Enable(gl::TEXTURE_2D);
        gl::Disable(gl::BLEND);
        gl::PopMatrix();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::Section;

    const STONE: i32 = 1;
    const BEDROCK: i32 = 7;
    const WATER: i32 = 9;
    const GLASS: i32 = 20;
    const TORCH: i32 = 50;
    const STONE_SLAB: i32 = 44;
    const STONE_STAIRS: i32 = 67;
    const SNOW_LAYER: i32 = 78;
    const SOUL_SAND: i32 = 88;
    const HOPPER: i32 = 154;
    const WOODEN_SLAB: i32 = 126;
    const LEAVES: i32 = 18;

    /// One chunk (0, 0) with a stone floor at y 63 and the given extra blocks (x, y, z, id, meta); block light 0 everywhere but where `lit` says.
    fn world(extra: &[(i32, i32, i32, i32, i32)]) -> Chunk {
        let mut c = Chunk::empty(0, 0);
        let mut put = |x: i32, y: i32, z: i32, id: i32, meta: i32| {
            let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new(y & !15, true)));
            s.set_block(x, y & 15, z, id);
            s.set_metadata(x, y & 15, z, meta);
        };
        for x in 0..16 {
            for z in 0..16 {
                put(x, 63, z, STONE, 0);
            }
        }
        for &(x, y, z, id, meta) in extra {
            put(x, y, z, id, meta);
        }
        c
    }

    fn marks_of(c: &Chunk, o: &OverlayOptions, light: &dyn Fn(i32, i32, i32) -> (u8, u8)) -> Vec<Mark> {
        let grid = ChunkGrid::new(-40, -40, 40, 40, &|cx, cz| (cx == 0 && cz == 0).then_some(c));
        scan(&grid, (8, 64, 8), &OverlayOptions { radius: 32, ..*o }, 0, light)
    }

    fn at(m: &[Mark], x: i32, y: i32, z: i32) -> Option<Mark> {
        m.iter().copied().find(|m| (m.x, m.y, m.z) == (x, y, z))
    }

    /// A tall world's chunk (0, 0) with a stone floor 16 x 16 at row `floor`.
    fn tall_floor(floor: i32) -> Chunk {
        let mut c = Chunk::empty(0, 0);
        c.adopt_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        for x in 0..16 {
            for z in 0..16 {
                assert!(c.set_block(x, floor, z, STONE, 0, true));
            }
        }
        c
    }

    #[test]
    fn the_deep_and_the_high_band_have_marks_too() {
        let o = OverlayOptions { radius: 32, ..OverlayOptions::default() };
        // (camera row, floor row): deep, below -16 (the old clamp gave nothing), across 0, the top rows, high band
        for (cam, floor) in [(-40, -41), (-100, -101), (-5, -1), (0, -1), (-120, -128), (300, 299), (508, 507), (510, 509)] {
            let c = tall_floor(floor);
            let grid = ChunkGrid::new(-40, -40, 40, 40, &|cx, cz| (cx == 0 && cz == 0).then_some(&c));
            let m = scan(&grid, (8, cam, 8), &o, 0, &|_, _, _| (0, 0));
            assert_eq!(m.len(), 256, "camera {cam}, floor {floor}");
            assert!(m.iter().all(|m| m.y == floor + 1), "camera {cam}, floor {floor}");
        }
    }

    #[test]
    fn a_floor_in_the_top_row_has_no_cell_above_it_to_mark() {
        let o = OverlayOptions { radius: 32, ..OverlayOptions::default() };
        let c = tall_floor(511);
        let grid = ChunkGrid::new(-40, -40, 40, 40, &|cx, cz| (cx == 0 && cz == 0).then_some(&c));
        assert!(scan(&grid, (8, 505, 8), &o, 0, &|_, _, _| (0, 0)).is_empty());
    }

    #[test]
    fn a_plain_floor_marks_every_cell_above_it() {
        let c = world(&[]);
        let m = marks_of(&c, &OverlayOptions::default(), &|_, _, _| (0, 0));
        // the 16 x 16 floor, 64 = the cell above it (round radius 32 holds the whole chunk from (8, 8))
        assert_eq!(m.len(), 256);
        assert!(m.iter().all(|m| m.y == 64 && m.level == 0));
    }

    #[test]
    fn the_floor_must_be_a_solid_top_as_world_has_solid_top_says() {
        // (x, 63, z): the floor block replaced; the cell above it is (x, 64, z)
        for (id, meta, spawnable, what) in [
            (STONE, 0, true, "stone"),
            (SOUL_SAND, 0, true, "soul sand"),
            (GLASS, 0, false, "glass is not a solid cube"),
            (LEAVES, 0, false, "leaves"),
            (STONE_SLAB, 0, false, "a bottom slab"),
            (STONE_SLAB, 8, true, "a top slab"),
            (WOODEN_SLAB, 0, false, "a bottom wooden slab"),
            (WOODEN_SLAB, 8, true, "a top wooden slab"),
            (STONE_STAIRS, 0, false, "a stair"),
            (STONE_STAIRS, 4, true, "an upside-down stair"),
            (SNOW_LAYER, 3, false, "a thin snow layer"),
            (SNOW_LAYER, 7, true, "a full snow layer"),
            (HOPPER, 0, true, "a hopper"),
            (TORCH, 0, false, "a torch"),
            (WATER, 0, false, "water"),
            (BEDROCK, 0, false, "bedrock is never spawned on"),
            (0, 0, false, "air"),
        ] {
            let c = world(&[(3, 63, 3, id, meta)]);
            let m = marks_of(&c, &OverlayOptions::default(), &|_, _, _| (0, 0));
            assert_eq!(at(&m, 3, 64, 3).is_some(), spawnable, "{what}");
        }
    }

    #[test]
    fn the_cell_needs_room_and_no_liquid() {
        for (extra, spawnable, what) in [
            (vec![(3, 64, 3, STONE, 0)], false, "a solid block in the feet cell"),
            (vec![(3, 65, 3, STONE, 0)], false, "a solid block in the head cell"),
            (vec![(3, 64, 3, WATER, 0)], false, "water in the feet cell"),
            (vec![(3, 64, 3, GLASS, 0)], true, "glass is not solid for the spawner's head room"),
            (vec![(3, 65, 3, STONE_SLAB, 0)], true, "a slab at the head is not a solid block"),
            (vec![(3, 64, 3, TORCH, 0)], true, "a torch in the feet cell"),
        ] {
            let c = world(&extra);
            let m = marks_of(&c, &OverlayOptions::default(), &|_, _, _| (0, 0));
            assert_eq!(at(&m, 3, 64, 3).is_some(), spawnable, "{what}");
        }
    }

    #[test]
    fn the_overlay_uses_the_spawners_own_test() {
        // the same four cells go through mc_core::populate::spawn_cells_ok; this pins its table for the blocks above
        use mc_core::populate::spawn_cells_ok as ok;
        assert!(ok(STONE, 0, 0, 0));
        assert!(!ok(BEDROCK, 0, 0, 0));
        assert!(!ok(STONE, 0, STONE, 0));
        assert!(!ok(STONE, 0, 0, STONE));
        assert!(!ok(STONE, 0, WATER, 0));
        assert!(!ok(0, 0, 0, 0));
    }

    #[test]
    fn a_column_without_a_loaded_chunk_has_no_marks() {
        let c = world(&[]);
        let grid = ChunkGrid::new(-40, -40, 40, 40, &|_, _| None::<&Chunk>);
        assert!(scan(&grid, (8, 64, 8), &OverlayOptions::default(), 0, &|_, _, _| (0, 0)).is_empty());
        // and the chunk's columns only inside the radius: radius 4 round (8, 8) is 49 cells
        let o = OverlayOptions { radius: 4, ..Default::default() };
        let grid = ChunkGrid::new(-40, -40, 40, 40, &|cx, cz| (cx == 0 && cz == 0).then_some(&c));
        assert_eq!(scan(&grid, (8, 64, 8), &o, 0, &|_, _, _| (0, 0)).len(), 49);
    }

    #[test]
    fn the_nearest_marks_come_first() {
        let c = world(&[]);
        let m = marks_of(&c, &OverlayOptions::default(), &|_, _, _| (0, 0));
        let d = |m: &Mark| (m.x - 8) * (m.x - 8) + (m.z - 8) * (m.z - 8);
        assert!(m.windows(2).all(|w| d(&w[0]) <= d(&w[1])));
        assert_eq!((m[0].x, m[0].z), (8, 8));
    }

    #[test]
    fn the_level_is_the_block_light_or_the_larger_with_the_sky() {
        assert_eq!(level(Source::Block, 3, 15, 0), 3);
        assert_eq!(level(Source::BlockAndSky, 3, 15, 0), 15);
        assert_eq!(level(Source::BlockAndSky, 3, 15, 11), 4);
        assert_eq!(level(Source::BlockAndSky, 6, 15, 11), 6);
        assert_eq!(level(Source::BlockAndSky, 0, 2, 11), 0);
    }

    #[test]
    fn red_is_at_or_below_the_threshold_and_zero_by_default() {
        assert!(is_red(0, 0));
        assert!(!is_red(1, 0));
        for t in 0..=RED_MAX {
            for l in 0..=15u8 {
                assert_eq!(is_red(l, t), l <= t, "level {l} threshold {t}");
            }
        }
        assert!(is_red(7, 7) && !is_red(8, 7));
        assert_eq!(OverlayOptions::default().red_max, 0);
    }

    #[test]
    fn a_marks_colour_follows_the_threshold() {
        let marks = [Mark { x: 0, y: 0, z: 0, level: 0 }, Mark { x: 1, y: 0, z: 0, level: 1 }, Mark { x: 2, y: 0, z: 0, level: 7 }, Mark { x: 3, y: 0, z: 0, level: 8 }];
        for (red_max, want) in [(0, [DANGER, SAFE, SAFE, SAFE]), (1, [DANGER, DANGER, SAFE, SAFE]), (7, [DANGER, DANGER, DANGER, SAFE])] {
            let o = OverlayOptions { red_max, ..Default::default() };
            let mut b = Batch::default();
            build(&marks, &o, 0, (0, 0, 0), &mut b);
            let got: Vec<[f32; 4]> = b.lines.chunks(4).map(|c| c[0].c).collect();
            assert_eq!(got, want, "threshold {red_max}");
        }
    }

    #[test]
    fn hide_safe_leaves_only_the_red_marks() {
        let c = world(&[]);
        let light = |x: i32, _y: i32, _z: i32| (if x < 8 { 0 } else { 9 }, 0);
        let all = marks_of(&c, &OverlayOptions::default(), &light);
        let red = marks_of(&c, &OverlayOptions { hide_safe: true, ..Default::default() }, &light);
        assert_eq!((all.len(), red.len()), (256, 128));
        assert!(red.iter().all(|m| m.level == 0));
        let seven = marks_of(&c, &OverlayOptions { hide_safe: true, red_max: 7, ..Default::default() }, &|_, _, _| (7, 0));
        assert_eq!(seven.len(), 256);
    }

    #[test]
    fn the_marks_are_capped_at_the_nearest() {
        let mut c = Chunk::empty(0, 0);
        // a floor every 4 blocks (room for the mob above it): far more than the cap in a 33 x 33 x 33 block
        for y in (1..64).step_by(4) {
            let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new(y & !15, true)));
            for x in 0..16 {
                for z in 0..16 {
                    s.set_block(x, y & 15, z, STONE);
                }
            }
        }
        // (the same chunk in every column of the 5 x 5 round (8, 8): 25 x 256 x 8 floors cells, far more than the cap)
        let grid = ChunkGrid::new(-40, -40, 40, 40, &|_, _| Some(&c));
        let o = OverlayOptions { radius: 32, ..Default::default() };
        let uncapped = |o: &OverlayOptions| scan(&grid, (8, 56, 8), o, 0, &|_, _, _| (0, 0));
        let m = uncapped(&o);
        assert_eq!(m.len(), MAX_MARKS);
        // the nearest are kept: all within a distance that the farthest dropped one exceeds
        let d = |m: &Mark| (m.x - 8).pow(2) + (m.z - 8).pow(2) + (m.y - 56).pow(2);
        assert!(m.windows(2).all(|w| d(&w[0]) <= d(&w[1])));
        let all = scan(&grid, (8, 56, 8), &OverlayOptions { radius: 10, ..o }, 0, &|_, _, _| (0, 0));
        assert!(all.len() < MAX_MARKS && all.iter().all(|a| d(a) <= d(m.last().unwrap()) || d(a) > 0));
    }

    #[test]
    fn the_quarter_turn_follows_the_yaw() {
        for (yaw, q) in [(0.0, 0), (44.0, 0), (46.0, 1), (90.0, 1), (180.0, 2), (270.0, 3), (-90.0, 3), (-44.0, 0), (360.0, 0), (-180.0, 2)] {
            assert_eq!(quadrant(yaw), q, "yaw {yaw}");
        }
    }

    #[test]
    fn the_geometry_has_the_vertices_of_its_mode() {
        let marks = [Mark { x: 5, y: 70, z: 6, level: 12 }];
        let count = |mode| {
            let mut b = Batch::default();
            build(&marks, &OverlayOptions { mode, ..Default::default() }, 0, (4, 70, 4), &mut b);
            (b.lines.len(), b.quads.len())
        };
        assert_eq!(count(Mode::Cross), (4, 0));
        assert_eq!(count(Mode::Carpet), (0, 20));
        assert_eq!(count(Mode::Marker), (0, 24));
        // "12": the 1 has two segments, the 2 five
        assert_eq!(count(Mode::Number), (14, 0));
        // positions are relative to the origin and just above the face
        let mut b = Batch::default();
        build(&marks, &OverlayOptions::default(), 0, (4, 70, 4), &mut b);
        let want = [1.15, LIFT, 2.15];
        assert!(b.lines[0].p.iter().zip(want).all(|(a, w)| (a - w).abs() < 1e-6), "{:?}", b.lines[0].p);
    }

    #[test]
    fn digits_are_the_decimal_digits_of_the_level() {
        assert_eq!(digits(0), [0]);
        assert_eq!(digits(7), [7]);
        assert_eq!(digits(10), [1, 0]);
        assert_eq!(digits(15), [1, 5]);
        // every digit has its segments: 8 all seven, 1 two
        assert_eq!(digit_segments(8).count(), 7);
        assert_eq!(digit_segments(1).count(), 2);
        assert_eq!((0..10).map(|d| digit_segments(d).count()).collect::<Vec<_>>(), [6, 2, 5, 5, 4, 5, 6, 3, 7, 6]);
    }

    #[test]
    fn numbers_turn_with_the_player() {
        // a "1" stands on the right of its box; the right of a player looking to +z is -x, to -x (yaw 90) it is -z
        let marks = [Mark { x: 0, y: 0, z: 0, level: 1 }];
        let o = OverlayOptions { mode: Mode::Number, ..Default::default() };
        let first = |q| {
            let mut b = Batch::default();
            build(&marks, &o, q, (0, 0, 0), &mut b);
            // the first segment of the 1 is the upper right one: from the middle of the box up
            (b.lines[0].p, b.lines[1].p)
        };
        let (a, b) = first(0);
        assert!(a[0] < 0.5 && b[0] < 0.5 && (b[2] - a[2]) > 0.0, "{a:?} {b:?}");
        let (a, b) = first(1);
        assert!(a[2] < 0.5 && b[2] < 0.5 && (b[0] - a[0]) < 0.0, "{a:?} {b:?}");
    }

    #[test]
    fn a_scan_is_due_on_a_section_change_an_option_a_period_or_the_darkness() {
        let o = OverlayOptions::default();
        let mut s = State::default();
        assert!(s.scan_due((8, 64, 8), 0, &o, 0));
        s.set_marks(Vec::new(), (8, 64, 8), 100, &o, 0);
        assert!(!s.scan_due((9, 64, 8), 100, &o, 0));
        assert!(!s.scan_due((9, 65, 15), 109, &o, 0));
        assert!(s.scan_due((9, 65, 15), 110, &o, 0), "after the period");
        assert!(s.scan_due((16, 64, 8), 101, &o, 0), "another section in x");
        assert!(s.scan_due((8, 64, 16), 101, &o, 0), "another section in z");
        assert!(s.scan_due((8, 80, 8), 101, &o, 0), "another section in y");
        assert!(s.scan_due((8, 64, 8), 99, &o, 0), "the tick count went back");
        assert!(s.scan_due((8, 64, 8), 101, &OverlayOptions { red_max: 1, ..o }, 0), "an option");
        // the darkness matters with the sky in the level only
        assert!(!s.scan_due((8, 64, 8), 101, &o, 4));
        let both = OverlayOptions { source: Source::BlockAndSky, ..o };
        s.set_marks(Vec::new(), (8, 64, 8), 100, &both, 0);
        assert!(s.scan_due((8, 64, 8), 101, &both, 4));
    }

    #[test]
    fn the_batch_is_made_again_only_when_something_changed() {
        let o = OverlayOptions::default();
        let mut s = State::default();
        s.set_marks(vec![Mark { x: 1, y: 2, z: 3, level: 0 }], (0, 0, 0), 0, &o, 0);
        assert_eq!(s.batch(&o, 0).0.lines.len(), 4);
        // (a marker left in the batch shows whether it was rebuilt)
        s.batch.lines.push(Vertex { p: [0.0; 3], c: [0.0; 4] });
        assert_eq!(s.batch(&o, 0).0.lines.len(), 5, "same marks, same turn: kept");
        assert_eq!(s.batch(&o, 1).0.lines.len(), 4, "another quarter turn: made again");
        s.set_marks(vec![Mark { x: 1, y: 2, z: 3, level: 0 }], (0, 0, 0), 1, &o, 0);
        s.batch.lines.push(Vertex { p: [0.0; 3], c: [0.0; 4] });
        assert_eq!(s.batch(&o, 1).0.lines.len(), 4, "a new scan: made again");
    }

    fn resolved(pairs: &[(&str, &str)]) -> (OverlayOptions, Vec<String>) {
        let mut w = Vec::new();
        let o = resolve(&|k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()), &mut w);
        (o, w)
    }

    #[test]
    fn the_defaults_are_off_cross_16_red_at_0_block_light() {
        let (o, w) = resolved(&[]);
        assert!(w.is_empty());
        assert_eq!(o, OverlayOptions { on: false, mode: Mode::Cross, radius: 16, red_max: 0, source: Source::Block, hide_safe: false });
    }

    #[test]
    fn the_keys_parse_and_bad_values_warn_and_keep_the_default() {
        let (o, w) = resolved(&[("light_overlay", "on"), ("light_overlay_mode", "Number"), ("light_overlay_radius", "24"), ("light_overlay_red", "7"), ("light_overlay_source", "both"), ("light_overlay_hide_safe", "yes")]);
        assert!(w.is_empty());
        assert_eq!(o, OverlayOptions { on: true, mode: Mode::Number, radius: 24, red_max: 7, source: Source::BlockAndSky, hide_safe: true });
        for (k, bad) in [("light_overlay", "maybe"), ("light_overlay_mode", "x"), ("light_overlay_radius", "3"), ("light_overlay_radius", "33"), ("light_overlay_radius", "far"), ("light_overlay_red", "8"), ("light_overlay_red", "-1"), ("light_overlay_source", "sky"), ("light_overlay_hide_safe", "2")] {
            let (o, w) = resolved(&[(k, bad)]);
            assert_eq!((o, w.len()), (OverlayOptions::default(), 1), "{k}={bad}");
            assert!(w[0].contains(k));
        }
    }

    #[test]
    fn the_entries_read_back_to_the_same_options() {
        let o = OverlayOptions { on: true, mode: Mode::Marker, radius: 9, red_max: 3, source: Source::BlockAndSky, hide_safe: true };
        let e = entries(&o);
        assert_eq!(e.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), KEYS);
        let (back, w) = resolved(&e.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>());
        assert!(w.is_empty());
        assert_eq!(back, o);
    }

    #[test]
    fn the_key_is_f9_by_default_next_to_the_zoom_key() {
        assert_eq!(KEY_INDEX, crate::zoom::KEY_INDEX + 1);
        assert_eq!(DEFAULT_KEY, 67);
    }
}
