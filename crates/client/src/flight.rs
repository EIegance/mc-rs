//! The client flight recorder (not vanilla): an always-on, fixed-size, in-memory record of the last seconds of the client's life, saved
//! on a key (F3 + R, see [`key`]) or when the program panics, for the bugs nobody can reproduce on demand.
//!
//! What it keeps (each in a ring buffer of fixed-width text lines, filled without any allocation; the rings are allocated once at start):
//! - one line per client tick: the body's feet, motion, flags, angles, held item, input keys, the prediction / dig state, health;
//! - every packet in and out: id, size, and a short decoded summary (not for the big ones, e.g. chunk data);
//! - events: health changes with their source, hurt-shake triggers, the client's own block placements and digs, sounds, input events,
//!   port diagnostics and panics;
//! - the frame times (microseconds per frame) and where each frame's time went (PERF-FLIGHT-1104: the main thread's stages, the render
//!   thread's, the GPU, and the limiter's deliberate sleep, which is not work);
//! - for the last ~2 seconds, every entity draw: id, type, position, yaw, the lightmap coordinates it was drawn with, the draw order in
//!   the frame; the GL state (lighting, normal rescale, texture, colour) of each draw only for the capture frame (F3 + R makes the frame it
//!   is pressed in read it back; the always-on record copies a compact tuple and never queries GL, which cost 1.7 ms CPU per frame).
//!
//! A capture writes `<game dir>/flight-recorder/flight-<date>.txt` and, from the key, a screenshot of the frame beside it
//! (`flight-<date>.png`). `MC_FLIGHT_RECORDER=0` turns it off (the hooks then cost one relaxed atomic load), `MC_FLIGHT_SECONDS` sets the
//! length (default 30, 5 to 120) and `MC_FLIGHT_KEY` the letter of the key combination (default `R`). The launcher's Extensions page sets them.

use std::fmt::{Arguments, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// LWJGL key code of the letter R (the default second key; F3 is the first).
pub const DEFAULT_KEY: i32 = 19;
/// The seconds of history the entity draws keep.
const ENTITY_SECONDS: u32 = 2;
/// Entity draws recorded per frame (the first ones in draw order), so a crowded scene cannot flood the ring.
const ENTITIES_PER_FRAME: u32 = 64;
/// Packets bigger than this get no decoded summary (chunk data, big inventories).
const SUMMARY_MAX_SIZE: usize = 400;

static ENABLED: AtomicBool = AtomicBool::new(false);
static KEY: AtomicI32 = AtomicI32::new(DEFAULT_KEY);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static SECONDS: AtomicU32 = AtomicU32::new(30);
/// The health the last tick line saw (f32 bits), to name a change that no event explained.
static LAST_HEALTH: AtomicU32 = AtomicU32::new(0);
/// Draw order in the current frame (reset by [`frame_begin`]); read without the lock so a skipped entity costs nothing.
static ENTITY_ORDER: AtomicU32 = AtomicU32::new(0);
/// This frame also keeps the GL state of each entity draw (set by [`frame_begin`] when a capture is waiting: the state is read back from GL
/// only then, never in the always-on path).
static DETAIL_FRAME: AtomicBool = AtomicBool::new(false);
/// The current frame number (also in `Flight::frame`, which a thread that holds no lock cannot read).
static FRAME_NO: AtomicU32 = AtomicU32::new(0);

/// One recorded line: a time, the tick, a global sequence number (the merge order) and up to `W` bytes of text.
#[derive(Clone, Copy)]
struct Line<const W: usize> {
    seq: u64,
    ms: u32,
    tick: i32,
    len: u16,
    bytes: [u8; W],
}

impl<const W: usize> Line<W> {
    const EMPTY: Self = Self { seq: 0, ms: 0, tick: 0, len: 0, bytes: [0; W] };
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes[..self.len as usize]).into_owned()
    }
}

/// A `fmt::Write` into a fixed byte array: what does not fit is cut (at a byte; the reader repairs a cut character).
struct Fixed<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl std::fmt::Write for Fixed<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let room = self.bytes.len() - self.len;
        let n = s.len().min(room);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

#[derive(Clone)]
struct Ring<const W: usize> {
    lines: Vec<Line<W>>,
    head: usize,
    count: usize,
}

impl<const W: usize> Ring<W> {
    fn new(capacity: usize) -> Self {
        Self { lines: vec![Line::EMPTY; capacity.max(1)], head: 0, count: 0 }
    }

    fn push(&mut self, seq: u64, ms: u32, tick: i32, args: Arguments) {
        let cap = self.lines.len();
        let slot = &mut self.lines[self.head];
        slot.seq = seq;
        slot.ms = ms;
        slot.tick = tick;
        let mut w = Fixed { bytes: &mut slot.bytes, len: 0 };
        let _ = w.write_fmt(args);
        slot.len = w.len as u16;
        self.head = (self.head + 1) % cap;
        self.count = (self.count + 1).min(cap);
    }

    /// The kept lines, oldest first.
    fn iter(&self) -> impl Iterator<Item = &Line<W>> {
        let cap = self.lines.len();
        let start = (self.head + cap - self.count) % cap;
        (0..self.count).map(move |i| &self.lines[(start + i) % cap])
    }
}

/// What an entity draw is called: no allocation (a mob's kind, a player's name in a fixed array, or a fixed word).
#[derive(Clone, Copy)]
pub enum Label {
    Mob(mc_core::entity::MobKind),
    Player { name: [u8; 24], len: u8 },
    Kind(&'static str),
}

impl Label {
    /// A player's label; a long name is cut at a character boundary.
    pub fn player(name: &str) -> Self {
        let mut n = name.len().min(24);
        while !name.is_char_boundary(n) {
            n -= 1;
        }
        let mut bytes = [0u8; 24];
        bytes[..n].copy_from_slice(&name.as_bytes()[..n]);
        Label::Player { name: bytes, len: n as u8 }
    }
}

impl std::fmt::Display for Label {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Label::Mob(k) => write!(f, "{k:?}"),
            Label::Player { name, len } => write!(f, "Player({})", String::from_utf8_lossy(&name[..*len as usize])),
            Label::Kind(s) => f.write_str(s),
        }
    }
}

/// The values the renderer already knows about an entity draw (a compact copy: no text is made, no GL state read, while recording).
#[derive(Clone, Copy)]
pub struct EntityDraw {
    pub id: u64,
    pub net: i32,
    pub label: Label,
    pub pos: (f64, f64, f64),
    /// The position relative to the camera.
    pub rel: (f64, f64, f64),
    pub yaw: f32,
    pub body_yaw: f32,
    /// The packed light level the lightmap coordinates were set from.
    pub level: i32,
    /// Drawn dry: its model parts were proven hidden behind terrain (the occlusion culling), so only the rest of its renderer ran.
    pub dry: bool,
}

impl EntityDraw {
    /// The recorder's line (`f<frame> #<order> ...`), as it was before the GL state was left out of the always-on record.
    fn text(&self, out: &mut String, frame: u32, order: u32) {
        let (sky, block) = (self.level >> 20 & 0xF, self.level >> 4 & 0xF);
        let (u, v) = (self.level % 65536, self.level / 65536);
        let _ = write!(
            out,
            "f{frame} #{order} id={} net={} {} at {:.3},{:.3},{:.3} rel {:.2},{:.2},{:.2} yaw {:.1} bodyyaw {:.1} light {} (sky {sky} block {block}) lightmap ({u},{v}){}",
            self.id,
            self.net,
            self.label,
            self.pos.0,
            self.pos.1,
            self.pos.2,
            self.rel.0,
            self.rel.1,
            self.rel.2,
            self.yaw,
            self.body_yaw,
            self.level,
            if self.dry { " dry" } else { "" }
        );
    }
}

#[derive(Clone, Copy)]
struct EntityRec {
    frame: u32,
    order: u32,
    ms: u32,
    tick: i32,
    draw: EntityDraw,
}

/// Fixed-size ring of entity draws (allocated once).
#[derive(Clone)]
struct EntityRing {
    recs: Vec<Option<EntityRec>>,
    head: usize,
    count: usize,
}

impl EntityRing {
    fn new(capacity: usize) -> Self {
        Self { recs: vec![None; capacity.max(1)], head: 0, count: 0 }
    }
    fn push(&mut self, r: EntityRec) {
        let cap = self.recs.len();
        self.recs[self.head] = Some(r);
        self.head = (self.head + 1) % cap;
        self.count = (self.count + 1).min(cap);
    }
    fn iter(&self) -> impl Iterator<Item = &EntityRec> {
        let cap = self.recs.len();
        let start = (self.head + cap - self.count) % cap;
        (0..self.count).filter_map(move |i| self.recs[(start + i) % cap].as_ref())
    }
}

/// The parts of a frame the recorder keeps the time of (microseconds, except the counts). The main thread's stages are wall-clock times of the
/// code, waits inside it included (the stage that waits says so: `EmuWait` is the part of the main thread's time spent waiting for the
/// emulator's worker, inside whichever of `World` / `Gui` / `Swap` it happened). `World` holds `Cull`, `Terrain`, `Entities` and `Particles`;
/// `Ticks` holds `NetTick`. The render thread's figures (`Rt*`) and `Gpu` are those that were taken in this frame, not of its own picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Stage {
    /// All the client ticks of the frame (the network's packets are applied in them).
    Ticks,
    NetTick,
    /// C5: inside `NetTick`, the time the apply loop spent applying packets (not chunks); and, on the reader thread (not main-thread time), the time
    /// it spent decoding the packets this frame's ticks took.
    NetApply,
    NetDecode,
    ChunkPump,
    /// C7: inside `ChunkPump`, the time the chunk packets took to go into the world (`net_apply_chunk`); inside `World`, the window's re-target for the
    /// camera's new position (`sort_chunks`, `toroidal_window`).
    ChunkApply,
    Sort,
    World,
    Cull,
    Terrain,
    Entities,
    Particles,
    /// PERF-ENT-FARM: the rest of `World`, from the frame log's laps (`frame_log::lap`; together with the four above they are the whole world):
    /// the set-up (camera, lightmap, fog colour), the sky, the chunk update (and the pick), the clouds, the terrain's preparation (fog, section
    /// graph camera, dynamic lights), the block entities, the translucent terrain, the outline and cracks, the weather, the hand.
    WSetup,
    WSky,
    WUpdate,
    WClouds,
    WPrep,
    WBlockEnt,
    WWater,
    WOutline,
    WWeather,
    WHand,
    /// Entities (counts): drawn whole, drawn dry (their model parts proven hidden), skipped before any work (every section they touch hidden).
    EntWet,
    EntDry,
    EntSkip,
    /// C4: item frames and paintings, drawn and skipped (counts; the entity counts above hold them too).
    HangDrawn,
    HangSkipped,
    /// CULL-FARM (counts): the block entities with a renderer in range, the line-of-sight proofs made for them (a kept verdict is no proof), the proofs made
    /// for mobs, and the drawn entities no culling can judge (items, orbs, vehicles, players, ...).
    BeCand,
    BeProofs,
    EntProofs,
    EntOther,
    Gui,
    /// HUD-GUI-REST: the parts of `Gui` (from `frame_log` laps `h_*`, wall-clock since the lap before): the HUD's inputs gathered, the vignette and overlays, the
    /// cache keys, the hotbar / crosshair / bars segment, the hotbar items, the experience bar segment (and the sleep fade), the held item's name, the overlay
    /// message, the sidebar, the chat, the player list, F3 / fps / F6 text, and the open screen.
    GuiPrep,
    GuiVig,
    GuiKeys,
    GuiSeg,
    GuiItems,
    GuiXp,
    GuiTip,
    GuiMsg,
    GuiSide,
    GuiChat,
    GuiList,
    GuiF3,
    GuiScreen,
    /// The buffer swap: with the render thread, queueing the frame's end and waiting until the frame before it is on the screen.
    Swap,
    /// The frame limiter's sleeps (deliberate; taken out of the frame's work).
    Limiter,
    /// The main thread's waits for the emulator's worker at sync points, and how many sync points there were.
    EmuWait,
    EmuSyncs,
    /// The emulator worker's busy time (the render thread), and in it the renderer's waits: for the frame slot's fence (the GPU is behind),
    /// for a swapchain image, the submit and the present.
    RtBusy,
    RtFence,
    RtAcquire,
    RtSubmit,
    RtPresent,
    /// CLIENT-PLAN-2 P-0: the render thread's busy time split by what the game thread was drawing (`render_vk::emu::rt_stats`; they add up to `rt_busy`
    /// less the waits for the emulator's lock): entities (with shadows and name tags), block entities, terrain, particles, GUI (with text and the HUD), sky,
    /// the renderer's frame begin / end commands (`rt_fence` ... `rt_present` are inside it), everything else; `rt_idle` is the time it was not running a
    /// block (waiting for the game thread, spinning, parked). Counts: queue entries run, rendering-scope breaks, uploads staged (KiB), draw commands recorded
    /// (immediate draws, entity batches, terrain). All are of the frames taken in this frame, like the other `rt_*`.
    RtEnt,
    RtBe,
    RtTerrain,
    RtPart,
    RtGui,
    RtSky,
    RtFrame,
    RtOther,
    RtIdle,
    RtCalls,
    RtBreaks,
    RtUploadsKb,
    RtVkCmds,
    /// The GPU time of the frames that finished (timestamp queries).
    Gpu,
    /// GP-0: the GPU time of those frames by pass (`render_vk::emu::gpass`; a pair of timestamps round each native pass, no extra flush): the real
    /// terrain (opaque and cut-out), the distant terrain, the translucent terrain (water), the entity batches and the particles. They are read back
    /// when their frame's query slot is reused (8 frames later), so a column's figure belongs to an older frame than `gpu`'s: compare averages, not
    /// frames. `Gpu` minus their sum is the rest (sky, clouds, the GUI, the post effects, the present).
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    GTerrain,
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    GLod,
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    GWater,
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    GEnt,
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    GPart,
    /// E2: the pose pass (compute, part matrices of the entity records), at the start of the frame.
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    GPose,
    /// CLIENT-PLAN-3 P-1: the gate's per-frame scans of the held and settling sections (`release_held` span), the integrate step's two scans of
    /// every section (`integ_scan`), and the render thread's time writing section uploads into the staging buffer (`rt_stage_us`).
    ReleaseHeld,
    IntegScan,
    RtStaging,
    /// FLIGHT-GPU-COLUMNS: the dynamic lights the frame handed to the terrain (0: the plain, unlit pipeline variants; any number: the lit ones, which
    /// run the per-pixel light loop), to read the terrain's GPU time against.
    DynLights,
    /// The frame up to the limiter and the swap (what the recorder called a frame's time before PERF-FLIGHT-1104).
    Body,
    /// The number of client ticks run in the frame.
    TickCount,
}

/// The number of [`Stage`]s.
pub const STAGES: usize = Stage::TickCount as usize + 1;
/// The columns of the report, in [`Stage`] order.
pub const STAGE_NAMES: [&str; STAGES] =
    ["ticks", "net", "net_app", "net_dec", "pump", "chunk_ap", "sort", "world", "cull", "terrain", "entities", "particles", "w_setup", "w_sky", "w_update", "w_clouds", "w_prep", "w_blockent",
     "w_water", "w_outline", "w_weather", "w_hand", "ent_wet", "ent_dry", "ent_skip", "hang_drawn", "hang_skipped", "be_cand", "be_proofs", "ent_proofs", "ent_other", "gui", "gui_prep", "gui_vig", "gui_keys", "gui_seg", "gui_items", "gui_xp", "gui_tip", "gui_msg", "gui_side", "gui_chat", "gui_list", "gui_f3", "gui_screen", "swap", "limiter", "emu_wait", "emu_syncs", "rt_busy", "rt_fence", "rt_acquire", "rt_submit", "rt_present", "rt_ent", "rt_be", "rt_terrain", "rt_part", "rt_gui", "rt_sky", "rt_frame", "rt_other", "rt_idle", "rt_calls", "rt_breaks", "rt_uploads_kb", "rt_vkcmds", "gpu", "g_terrain", "g_lod", "g_water", "g_ent", "g_part", "g_pose", "release_held", "integ_scan", "rt_stage_us", "dyn_lights", "body", "n_ticks"];

static STAGE_US: [AtomicU32; STAGES] = [const { AtomicU32::new(0) }; STAGES];

/// Adds `us` to `stage` of the current frame (the counts add one at a time). One relaxed load when the recorder is off.
#[inline]
pub fn stage_add(stage: Stage, us: u64) {
    if enabled() {
        STAGE_US[stage as usize].fetch_add(us.min(u32::MAX as u64) as u32, Ordering::Relaxed);
    }
}

/// The stage a `frame_log` span of this name belongs to, if the recorder keeps it.
#[inline]
pub fn stage_of(name: &str) -> Option<Stage> {
    Some(match name {
        "ticks" => Stage::Ticks,
        "net_tick" => Stage::NetTick,
        "net_apply" => Stage::NetApply,
        "chunk_pump" => Stage::ChunkPump,
        "net_apply_chunk" => Stage::ChunkApply,
        "sort_chunks" => Stage::Sort,
        "world" => Stage::World,
        "cull" => Stage::Cull,
        "terrain" => Stage::Terrain,
        "entities" => Stage::Entities,
        "particles" => Stage::Particles,
        "gui" => Stage::Gui,
        "swap" => Stage::Swap,
        "release_held" => Stage::ReleaseHeld,
        "integ_scan" => Stage::IntegScan,
        _ => return None,
    })
}

/// The world sub-stage the time up to a `frame_log` lap of this name belongs to (the time since the lap before it).
#[inline]
pub fn lap_stage(name: &str) -> Option<Stage> {
    Some(match name {
        "l_pre" | "l_pre2" | "l_env" | "l_lmcalc" | "l_lightmap" | "l_clear" | "l_camera" => Stage::WSetup,
        "l_sky" | "l_sky_late" => Stage::WSky,
        // (the cull and terrain spans are their own stages; the laps that close them add only what is around them)
        "l_cull" | "l_terrain0" | "l_terrain" | "l_entities" | "l_particles" => return None,
        "l_update" | "l_count" => Stage::WUpdate,
        "l_clouds" | "l_clouds2" => Stage::WClouds,
        "l_prep" => Stage::WPrep,
        "l_blockent" => Stage::WBlockEnt,
        "l_water" => Stage::WWater,
        "l_outline" => Stage::WOutline,
        "l_weather" => Stage::WWeather,
        "l_hand" => Stage::WHand,
        "h_prep" => Stage::GuiPrep,
        "h_vig" => Stage::GuiVig,
        "h_keys" => Stage::GuiKeys,
        "h_seg0" => Stage::GuiSeg,
        "h_items" => Stage::GuiItems,
        "h_seg2" => Stage::GuiXp,
        "h_tip" => Stage::GuiTip,
        "h_msg" => Stage::GuiMsg,
        "h_side" => Stage::GuiSide,
        "h_chat" => Stage::GuiChat,
        "h_list" => Stage::GuiList,
        "h_f3" => Stage::GuiF3,
        "h_screen" => Stage::GuiScreen,
        _ => return None,
    })
}

/// One frame of the record: when it ended, its work (start to end with the limiter's sleep taken out), the whole time, the time since the
/// previous frame's start, and the stages.
#[derive(Clone, Copy)]
struct FrameRec {
    ms: u32,
    work: u32,
    total: u32,
    period: u32,
    st: [u32; STAGES],
}

// (by hand: an array of more than 32 has no derived `Default`)
impl Default for FrameRec {
    fn default() -> Self {
        Self { ms: 0, work: 0, total: 0, period: 0, st: [0; STAGES] }
    }
}

struct Flight {
    start: Instant,
    tick: i32,
    frame: u32,
    seq: u64,
    ticks: Ring<320>,
    packets: Ring<192>,
    events: Ring<200>,
    entities: EntityRing,
    /// The time of the frame's start (milliseconds), so that an entity draw needs no clock read.
    frame_ms: u32,
    /// (ms since start, frame time in microseconds)
    frames: Vec<FrameRec>,
    /// When the frame before began (for the time between two frames).
    last_begin: Option<Instant>,
    /// The time from the previous frame's start to this one's.
    pending_period: u32,
    frame_head: usize,
    frame_count: usize,
    /// When the last automatic dump (a panic) was written, and how many were.
    last_auto: Option<Instant>,
    autos: u32,
    game_dir: PathBuf,
}

static FLIGHT: Mutex<Option<Box<Flight>>> = Mutex::new(None);

/// The GL state text of the entity draws of the capture frame: (frame, draw order, text). Only filled in a [`detail_frame`]. Its own lock, held
/// for a push or a copy only, so that the emulator's worker never waits for the recorder's (a save formats a snapshot, not the live rings).
static DETAILS: Mutex<Vec<(u32, u32, String)>> = Mutex::new(Vec::new());
/// GL state texts posted to the emulator's worker and not run yet (the save waits for them, with a limit).
static DETAIL_PENDING: AtomicI32 = AtomicI32::new(0);
/// Finished background saves: the line for the chat (the save thread cannot touch the chat).
static DONE: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DONE_ANY: AtomicBool = AtomicBool::new(false);

/// Where `flight-recorder/` goes, and when the program started (the times of a recording are milliseconds since then, also for a recording
/// the Extensions screen switched on later).
static HOME: std::sync::OnceLock<(PathBuf, Instant)> = std::sync::OnceLock::new();

/// The settings from the environment: (on, seconds kept, key letter). `MC_FLIGHT_RECORDER` (0 / off / false: off), `MC_FLIGHT_SECONDS` (5 to
/// 120, 30), `MC_FLIGHT_KEY` (a letter; R). (The game's start resolves them in `ext_options`; this is the tests'.)
#[cfg(test)]
pub fn env_settings() -> (bool, u32, char) {
    let enabled = !matches!(std::env::var("MC_FLIGHT_RECORDER").ok().as_deref(), Some("0") | Some("off") | Some("false"));
    let seconds = std::env::var("MC_FLIGHT_SECONDS").ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(30).clamp(5, 120);
    let key = std::env::var("MC_FLIGHT_KEY").ok().and_then(|s| s.trim().chars().next()).filter(|c| letter_code(*c).is_some()).map_or('R', |c| c.to_ascii_uppercase());
    (enabled, seconds, key)
}

/// Starts the recorder with the settings of the environment (the tests'). `game_dir` is where `flight-recorder/` goes.
#[cfg(test)]
pub fn init(game_dir: &Path) {
    let (enabled, seconds, key) = env_settings();
    init_with(game_dir, enabled, seconds, key);
}

/// Starts the recorder (once, at program start) with these settings (`ext_options`: the environment, the extensions file, the defaults).
pub fn init_with(game_dir: &Path, enabled: bool, seconds: u32, key: char) {
    let _ = HOME.set((game_dir.to_path_buf(), Instant::now()));
    let _ = MAIN_THREAD.set(std::thread::current().id());
    configure(enabled, seconds, key);
}

/// Sets the recorder: on or off, the seconds kept (5 to 120) and the letter of the capture key. Turning it on, or changing the length of a
/// recording that runs, starts a new recording (what was kept is dropped); turning it off drops the recording. Before [`init_with`] this does
/// nothing but remember the key and the length.
pub fn configure(enabled: bool, seconds: u32, key: char) {
    if let Some(code) = letter_code(key) {
        KEY.store(code, Ordering::Relaxed);
    }
    let seconds = seconds.clamp(5, 120);
    let running = ENABLED.load(Ordering::Relaxed);
    if !enabled {
        ENABLED.store(false, Ordering::Relaxed);
        *FLIGHT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        SECONDS.store(seconds, Ordering::Relaxed);
        return;
    }
    if running && SECONDS.load(Ordering::Relaxed) == seconds {
        return;
    }
    SECONDS.store(seconds, Ordering::Relaxed);
    let Some((game_dir, start)) = HOME.get() else { return };
    let s = seconds as usize;
    let f = Flight {
        start: *start,
        tick: 0,
        frame: 0,
        seq: 0,
        ticks: Ring::new(s * 20 + 40),
        packets: Ring::new(s * 300),
        events: Ring::new(s * 200),
        entities: EntityRing::new(ENTITY_SECONDS as usize * 60 * ENTITIES_PER_FRAME as usize / 2),
        frame_ms: 0,
        frames: vec![FrameRec::default(); s * 240],
        last_begin: None,
        pending_period: 0,
        frame_head: 0,
        frame_count: 0,
        last_auto: None,
        autos: 0,
        game_dir: game_dir.clone(),
    };
    *FLIGHT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    ENABLED.store(true, Ordering::Relaxed);
}

/// The LWJGL key code of a letter (`Keyboard.KEY_A` ...), for the letters of the main block of the keyboard.
pub fn letter_code(c: char) -> Option<i32> {
    // (QWERTY rows: q=16 .. p=25, a=30 .. l=38, z=44 .. m=50)
    let c = c.to_ascii_lowercase();
    let row = |s: &str, first: i32| s.find(c).map(|i| first + i as i32);
    row("qwertyuiop", 16).or_else(|| row("asdfghjkl", 30)).or_else(|| row("zxcvbnm", 44))
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The second key of the capture combination (F3 + this).
pub fn key() -> i32 {
    KEY.load(Ordering::Relaxed)
}

/// Asks for a capture at the end of this frame (the screenshot needs the frame).
pub fn request_capture() {
    if enabled() {
        CAPTURE.store(true, Ordering::Relaxed);
    }
}

/// `MC_FLIGHT_SAVE_AT=<frame>` (a measuring aid, like F3 + R without the keyboard): asks for a capture when the program's frame counter reaches that number.
pub fn capture_at_env() {
    static AT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let at = AT.get_or_init(|| std::env::var("MC_FLIGHT_SAVE_AT").ok().and_then(|v| v.trim().parse().ok()));
    if *at == Some(frame_number()) {
        request_capture();
    }
}

/// True once after [`request_capture`], at the end of a frame that was a [`detail_frame`] (one that started with the request pending; a
/// request that comes in during a frame waits for the next one).
pub fn take_capture_request() -> bool {
    DETAIL_FRAME.load(Ordering::Relaxed) && CAPTURE.swap(false, Ordering::Relaxed)
}

/// The number of the current frame (for a GL state text that arrives later, from the emulator's worker).
pub fn frame_number() -> u32 {
    FRAME_NO.load(Ordering::Relaxed)
}

/// The GL state text of entity draw `order` of `frame`, from another thread (the emulator's worker, which reads the state in the stream's
/// order). The capture must wait until the worker has run what was posted.
#[cfg(feature = "vulkan")]
pub fn entity_detail(frame: u32, order: u32, text: String) {
    DETAIL_PENDING.fetch_sub(1, Ordering::AcqRel);
    if enabled() {
        DETAILS.lock().unwrap_or_else(|e| e.into_inner()).push((frame, order, text));
    }
}

/// One GL state text was posted to the emulator's worker ([`entity_detail`] runs there).
#[cfg(feature = "vulkan")]
pub fn detail_posted() {
    DETAIL_PENDING.fetch_add(1, Ordering::AcqRel);
}

/// Whether this frame keeps the GL state of its entity draws (the frame a capture will be written at the end of). Only then does the
/// caller read GL state back; the always-on recording never does.
#[inline]
pub fn detail_frame() -> bool {
    DETAIL_FRAME.load(Ordering::Relaxed)
}

fn with<R>(f: impl FnOnce(&mut Flight) -> R) -> Option<R> {
    if !enabled() {
        return None;
    }
    // (never blocks; a lock a panic poisoned is taken over, the rings are plain data)
    let mut g = match FLIGHT.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    g.as_mut().map(|fl| f(fl))
}

impl Flight {
    fn ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    fn next(&mut self) -> (u64, u32, i32) {
        self.seq += 1;
        (self.seq, self.ms(), self.tick)
    }
}

/// The game's tick counter (so every line says which tick it belongs to).
pub fn set_tick(tick: i32) {
    with(|f| f.tick = tick);
}

/// One line per client tick.
pub fn tick_line(args: Arguments) {
    with(|f| {
        let (s, ms, t) = f.next();
        f.ticks.push(s, ms, t, args);
    });
}

/// A packet: `dir` is `>` (sent) or `<` (received); `summary` is only called for packets of at most [`SUMMARY_MAX_SIZE`] bytes.
pub fn packet(dir: char, id: u8, size: usize, summary: impl FnOnce() -> String) {
    if !enabled() {
        return;
    }
    let text = if wants_summary(id, size) { humanize(&summary()) } else { String::from("(not decoded)") };
    packet_text(dir, id, size, text);
}

/// Whether a received packet of this id and size gets its field dump listed (the reader thread asks before it makes the dump).
pub fn wants_summary(id: u8, size: usize) -> bool {
    enabled() && size <= SUMMARY_MAX_SIZE && !matches!(id, 51 | 56)
}

/// [`packet`] for a packet the reader thread decoded: `dump` is its field dump (made there when [`wants_summary`] said so).
pub fn packet_dumped(dir: char, id: u8, size: usize, dump: Option<String>) {
    if !enabled() {
        return;
    }
    packet_text(dir, id, size, dump.map_or_else(|| String::from("(not decoded)"), |d| humanize(&d)));
}

/// What a packet's line may say: the `MCRS|Voice` messages (id 250) carry group passwords and the session key of the voice link, so only their size is
/// kept (a flight recorder file is what players attach to a bug report). Chat is left out where it is sent.
pub(crate) fn redact_packet(id: u8, text: String) -> String {
    if id == 250 && text.contains(mc_voice::control::CHANNEL) {
        return String::from("(MCRS|Voice payload left out)");
    }
    // 248: a frame of the voice fallback (the audio and the speaker's session): size only
    if id == 248 {
        return String::from("(voice frame left out)");
    }
    text
}

/// The recorder's line of a key press: the keys typed into the Voice screen (a group's name and password) are not kept, only that a key was pressed.
pub(crate) fn key_line(code: i32, screen: &str) -> String {
    if screen == "VoiceScreen" {
        return String::from("key (left out) screen=VoiceScreen");
    }
    format!("key {code} screen={screen}")
}

fn packet_text(dir: char, id: u8, size: usize, text: String) {
    if !enabled() {
        return;
    }
    let text = redact_packet(id, text);
    with(|f| {
        let (s, ms, t) = f.next();
        f.packets.push(s, ms, t, format_args!("{dir} id={id} size={size} {text}"));
    });
}

/// An event with a tag (`health`, `place`, `dig`, `sound`, `input`, `warn`, `panic`, `hurt` ...).
pub fn event(tag: &str, args: Arguments) {
    with(|f| {
        let (s, ms, t) = f.next();
        f.events.push(s, ms, t, format_args!("{tag}: {args}"));
    });
}

/// Records the health of this tick or a packet; returns the previous value when it differs.
pub fn health_seen(now: f32) -> Option<f32> {
    if !enabled() {
        return None;
    }
    let old = f32::from_bits(LAST_HEALTH.swap(now.to_bits(), Ordering::Relaxed));
    (old != now).then_some(old)
}

/// A new frame starts: the entity draw order restarts.
pub fn frame_begin() {
    if !enabled() {
        return;
    }
    ENTITY_ORDER.store(0, Ordering::Relaxed);
    for s in &STAGE_US {
        s.store(0, Ordering::Relaxed);
    }
    let detail = CAPTURE.load(Ordering::Relaxed);
    DETAIL_FRAME.store(detail, Ordering::Relaxed);
    with(|f| {
        f.frame = f.frame.wrapping_add(1);
        FRAME_NO.store(f.frame, Ordering::Relaxed);
        f.frame_ms = f.ms();
        let now = Instant::now();
        f.pending_period = f.last_begin.replace(now).map_or(0, |t| now.duration_since(t).as_micros().min(u32::MAX as u128) as u32);
    });
    if detail {
        DETAILS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// A frame ended `micros` microseconds after it began (the swap done, the limiter's sleeps included): its work is that without the sleeps.
pub fn frame_end(micros: u64) {
    if !enabled() {
        return;
    }
    let mut st = [0u32; STAGES];
    for (o, s) in st.iter_mut().zip(&STAGE_US) {
        *o = s.swap(0, Ordering::Relaxed);
    }
    let total = micros.min(u32::MAX as u64) as u32;
    let work = total.saturating_sub(st[Stage::Limiter as usize]);
    with(|f| {
        let ms = f.ms();
        let cap = f.frames.len();
        f.frames[f.frame_head] = FrameRec { ms, work, total, period: f.pending_period, st };
        f.frame_head = (f.frame_head + 1) % cap;
        f.frame_count = (f.frame_count + 1).min(cap);
    });
}

/// Whether the next entity draw is still within the frame's budget; the order number it gets (call [`entity_draw`] with it).
pub fn entity_slot() -> Option<u32> {
    if !enabled() {
        return None;
    }
    let n = ENTITY_ORDER.fetch_add(1, Ordering::Relaxed);
    (n < ENTITIES_PER_FRAME).then_some(n)
}

/// One entity draw: the compact tuple of what the renderer knows (copied into a ring, nothing formatted). `gl` is the GL state text and is
/// only given in a [`detail_frame`].
pub fn entity_draw(order: u32, draw: EntityDraw, gl: Option<String>) {
    with(|f| {
        let (frame, ms, tick) = (f.frame, f.frame_ms, f.tick);
        f.entities.push(EntityRec { frame, order, ms, tick, draw });
    });
    if let Some(text) = gl {
        DETAILS.lock().unwrap_or_else(|e| e.into_inner()).push((FRAME_NO.load(Ordering::Relaxed), order, text));
    }
}

/// A packet's field dump (`name=value;`, the oracle's reflection format) with the typed values read back: `s<hex>` is a string in
/// UTF-16 code units, `d<hex>` a double's and `f<hex>` a float's bits, `z0` / `z1` a boolean.
pub fn humanize(dump: &str) -> String {
    let b = dump.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(dump.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        out.push(c);
        i += 1;
        // (a value follows `=`, `[` or `,`)
        if matches!(c, b'=' | b'[' | b',') && i < b.len() && matches!(b[i], b's' | b'd' | b'f' | b'z') {
            let kind = b[i];
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_hexdigit() && !b[j].is_ascii_uppercase() {
                j += 1;
            }
            let ends = j >= b.len() || matches!(b[j], b';' | b',' | b']' | b'}');
            let hex = &dump[i + 1..j];
            let decoded = match kind {
                b'z' if ends && (hex == "0" || hex == "1") => Some((hex == "1").to_string()),
                b'd' if ends && !hex.is_empty() && hex.len() <= 16 => u64::from_str_radix(hex, 16).ok().map(|v| format!("{}", f64::from_bits(v))),
                b'f' if ends && !hex.is_empty() && hex.len() <= 8 => u32::from_str_radix(hex, 16).ok().map(|v| format!("{}", f32::from_bits(v))),
                b's' if ends && hex.len().is_multiple_of(4) => {
                    let units: Vec<u16> = (0..hex.len() / 4).filter_map(|k| u16::from_str_radix(&hex[k * 4..k * 4 + 4], 16).ok()).collect();
                    (units.len() == hex.len() / 4).then(|| format!("{:?}", String::from_utf16_lossy(&units)))
                }
                _ => None,
            };
            if let Some(d) = decoded {
                out.extend_from_slice(d.as_bytes());
                i = j;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn stamp() -> String {
    let now = crate::time::now_ms();
    let local = now + crate::time::local_offset_minutes() * 60_000;
    let (y, m, d, h, min) = crate::time::civil(local);
    let s = local.div_euclid(1000).rem_euclid(60);
    format!("{y:04}-{m:02}-{d:02}_{h:02}.{min:02}.{s:02}")
}

/// The folder the captures go to.
pub fn folder(game_dir: &Path) -> PathBuf {
    game_dir.join("flight-recorder")
}

/// `stem` with `.ext` appended. (Not `Path::with_extension`: a stem like `flight-2026-11-08_12.30.05` already "has an extension" (`05`), which
/// that would replace: every save within the same minute got the same file name and `next_stem` looked for a free one for ever, which froze the game.)
pub fn with_ext(stem: &Path, ext: &str) -> PathBuf {
    let mut s = stem.as_os_str().to_os_string();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

/// A free `flight-<date>[_N]` path stem (no extension) in the folder, created, with its `.txt` reserved (an empty file the capture fills in, so
/// that two saves a moment apart, one of them still being written by its thread, get two names). Never loops for ever.
pub fn next_stem(game_dir: &Path, suffix: &str) -> PathBuf {
    let dir = folder(game_dir);
    let _ = std::fs::create_dir_all(&dir);
    let base = format!("flight-{}{suffix}", stamp());
    for n in 1..=2000u32 {
        let name = if n == 1 { base.clone() } else { format!("{base}_{n}") };
        let stem = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(with_ext(&stem, "txt")) {
            Ok(_) => return stem,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            // (a folder that cannot be written: the caller's write reports it)
            Err(_) => return stem,
        }
    }
    dir.join(format!("{base}_{}", crate::time::now_ms()))
}

/// Writes the capture to `<stem>.txt`. `context` is what the caller knows (renderer, options, screens ...); `reason` says why.
pub fn write(stem: &Path, reason: &str, context: &str) -> std::io::Result<PathBuf> {
    let path = with_ext(stem, "txt");
    let text = render(reason, context).unwrap_or_else(|| "the flight recorder is off\n".to_string());
    std::fs::write(&path, text)?;
    Ok(path)
}

/// A copy of the rings, taken on the thread that saves (a few MB of plain memory, no formatting, no lock kept): everything after it works on
/// the copy, on another thread.
struct Snapshot {
    now: u32,
    seconds: u32,
    ticks: Ring<320>,
    packets: Ring<192>,
    events: Ring<200>,
    entities: EntityRing,
    frames: Vec<FrameRec>,
}

/// The snapshot, or none when the recorder is off or another thread is writing a line at this very moment (a try-lock: a save never waits).
fn take_snapshot() -> Option<Snapshot> {
    if !enabled() {
        return None;
    }
    let g = match FLIGHT.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    let f = g.as_ref()?;
    let cap = f.frames.len();
    let start = (f.frame_head + cap - f.frame_count) % cap;
    let frames = (0..f.frame_count).map(|i| f.frames[(start + i) % cap]).collect();
    Some(Snapshot { now: f.ms(), seconds: SECONDS.load(Ordering::Relaxed), ticks: f.ticks.clone(), packets: f.packets.clone(), events: f.events.clone(), entities: f.entities.clone(), frames })
}

/// A save from the key: the snapshot is taken here (the calling thread), the text is made and written by a thread of its own, and the line for
/// the chat comes back through [`take_done`]. `frame` is the capture frame (its GL state texts are waited for, for two seconds at most).
/// Nothing in it waits for another thread's lock, the render thread or the GPU, and a panic in it is caught and reported.
pub fn save_async(stem: PathBuf, reason: String, context: String, frame: u32) {
    // (none when a line was being written at this very moment: the thread tries again, it may wait)
    spawn_save(take_snapshot(), stem, reason, context, frame);
}

fn spawn_save(snap: Option<Snapshot>, stem: PathBuf, reason: String, context: String, frame: u32) {
    let started = std::thread::Builder::new().name("flight-save".into()).spawn(move || {
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> std::io::Result<PathBuf> {
            let t0 = Instant::now();
            while DETAIL_PENDING.load(Ordering::Acquire) > 0 && t0.elapsed() < DETAIL_WAIT {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let snap = snap.or_else(take_snapshot_retry);
            let details: Vec<(u32, u32, String)> = DETAILS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|d| d.0 == frame).cloned().collect();
            let text = snap.map_or_else(|| "the flight recorder is off\n".to_string(), |s| render_snapshot(&s, &details, &reason, &context));
            let path = with_ext(&stem, "txt");
            std::fs::write(&path, text)?;
            Ok(path)
        }));
        let line = match run {
            Ok(Ok(p)) => format!("Saved flight recorder: {}", p.file_name().unwrap_or_default().to_string_lossy()),
            Ok(Err(e)) => format!("Failed to save the flight recorder: {e}"),
            Err(p) => format!("Failed to save the flight recorder: it panicked ({})", payload_text(&*p)),
        };
        push_done(line);
    });
    if started.is_err() {
        push_done("Failed to save the flight recorder: no thread".to_string());
    }
}

/// How long a save waits for the emulator worker's GL state texts.
const DETAIL_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// A snapshot from a thread that may wait a little: a few tries while a line is being written (the main thread holds the lock for microseconds).
fn take_snapshot_retry() -> Option<Snapshot> {
    for _ in 0..50 {
        if let Some(s) = take_snapshot() {
            return Some(s);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    None
}

fn payload_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "no message".to_string())
}

fn push_done(line: String) {
    eprintln!("[flight] {line}");
    DONE.lock().unwrap_or_else(|e| e.into_inner()).push(line);
    DONE_ANY.store(true, Ordering::Release);
}

/// The lines of the saves that finished since the last call (for the chat). One atomic load when there are none.
pub fn take_done() -> Vec<String> {
    if !DONE_ANY.load(Ordering::Acquire) {
        return Vec::new();
    }
    match DONE.try_lock() {
        Ok(mut d) => {
            DONE_ANY.store(false, Ordering::Release);
            std::mem::take(&mut *d)
        }
        Err(_) => Vec::new(),
    }
}

/// The value at fraction `q` of the sorted values.
fn quantile(sorted: &[u32], q: f64) -> u32 {
    if sorted.is_empty() {
        0
    } else {
        sorted[((sorted.len() - 1) as f64 * q) as usize]
    }
}

/// The "frame stages" section: per column the average, median, p99 and max over the kept frames, the frames with client ticks against
/// those without, where the waits are, and the last frames in full.
fn write_stages(out: &mut String, recs: &[FrameRec]) {
    let _ = writeln!(out, "\n== frame stages (PERF-FLIGHT-1104; microseconds, wall-clock; emu_syncs, rt_calls, rt_breaks, rt_uploads_kb (KiB), rt_vkcmds and n_ticks are counts) ==");
    let _ = writeln!(out, "render thread by subsystem (P-0): rt_ent rt_be rt_terrain rt_part rt_gui rt_sky rt_frame (fence / acquire / submit / present inside) rt_other = rt_busy; rt_idle = not running a block; rt_breaks = rendering-scope breaks");
    if recs.is_empty() {
        let _ = writeln!(out, "(no frames)");
        return;
    }
    let _ = writeln!(out, "work = start of the frame to after the swap minus the limiter's sleeps; total = with them; gap = from the previous frame's start to this one's");
    let _ = writeln!(out, "main thread: ticks (net inside), pump, world (cull, terrain, entities, particles, w_* inside), gui, swap; emu_wait = the part of those spent");
    let _ = writeln!(out, "waiting for the render thread at sync points; rt_* = the render thread / renderer in the frames taken (busy, fence wait = the GPU is behind,");
    let _ = writeln!(out, "acquire, submit, present); gpu = GPU time of the frames that finished (0: no timestamps), g_* = its split by pass (terrain, lod, water, ent, part; read back 8 frames late, compare averages; gpu minus them = sky, clouds, GUI, post, present); body = the frame up to the swap");
    // FLIGHT-GPU-COLUMNS: the `gpu` and `g_*` columns of a frame in which no GPU readback arrived are 0 (the passes come back 8 frames late, and an integrated
    // GPU samples one frame in 16): those frames do not count in the figures, or the averages come out low by their share
    let timed: Vec<&FrameRec> = recs.iter().filter(|r| r.st[Stage::Gpu as usize] > 0).collect();
    let _ = writeln!(out, "gpu and g_* figures: {} of {} frames had a GPU readback (the others are left out of those columns)", timed.len(), recs.len());
    let col = |name: &str, get: &dyn Fn(&FrameRec) -> u32| {
        let from_gpu = name == "gpu" || name.starts_with("g_");
        let mut v: Vec<u32> = if from_gpu && !timed.is_empty() { timed.iter().map(|r| get(r)).collect() } else { recs.iter().map(get).collect() };
        v.sort_unstable();
        let avg = v.iter().map(|&x| x as u64).sum::<u64>() / v.len() as u64;
        format!("  {name:<10} avg {avg:>7} median {:>7} p99 {:>7} max {:>7}", quantile(&v, 0.5), quantile(&v, 0.99), v[v.len() - 1])
    };
    let _ = writeln!(out, "{}", col("work", &|r| r.work));
    let _ = writeln!(out, "{}", col("total", &|r| r.total));
    let _ = writeln!(out, "{}", col("gap", &|r| r.period));
    for (i, name) in STAGE_NAMES.iter().enumerate() {
        let _ = writeln!(out, "{}", col(name, &|r| r.st[i]));
    }
    let ticking: Vec<&FrameRec> = recs.iter().filter(|r| r.st[Stage::TickCount as usize] > 0).collect();
    let quiet: Vec<&FrameRec> = recs.iter().filter(|r| r.st[Stage::TickCount as usize] == 0).collect();
    let avg = |v: &[&FrameRec], get: &dyn Fn(&FrameRec) -> u32| if v.is_empty() { 0 } else { v.iter().map(|r| get(r) as u64).sum::<u64>() / v.len() as u64 };
    let _ = writeln!(
        out,
        "frames with client ticks: {} (avg work {}, ticks {}, net {}); without: {} (avg work {})",
        ticking.len(),
        avg(&ticking, &|r| r.work),
        avg(&ticking, &|r| r.st[Stage::Ticks as usize]),
        avg(&ticking, &|r| r.st[Stage::NetTick as usize]),
        quiet.len(),
        avg(&quiet, &|r| r.work)
    );
    let n = recs.len() as u64;
    let sum = |i: Stage| recs.iter().map(|r| r.st[i as usize] as u64).sum::<u64>();
    let work: u64 = recs.iter().map(|r| r.work as u64).sum::<u64>().max(1);
    let pct = |v: u64| v * 100 / work;
    let _ = writeln!(
        out,
        "waits inside the work (average per frame): emu_wait {} us ({} %), swap {} us ({} %; the render thread's present and the wait for the frame before), render thread: fence {} us, present {} us; limiter sleep (not work) {} us",
        sum(Stage::EmuWait) / n,
        pct(sum(Stage::EmuWait)),
        sum(Stage::Swap) / n,
        pct(sum(Stage::Swap)),
        sum(Stage::RtFence) / n,
        sum(Stage::RtPresent) / n,
        sum(Stage::Limiter) / n
    );
    let _ = writeln!(out, "the last 120 frames (end ms, work, gap, then the columns {}):", STAGE_NAMES.join(" "));
    for r in &recs[recs.len().saturating_sub(120)..] {
        let cols: Vec<String> = r.st.iter().map(|v| v.to_string()).collect();
        let _ = writeln!(out, "  {} {} {} {}", r.ms, r.work, r.period, cols.join(" "));
    }
}

/// The whole text of a capture from the live rings (the panic hook's and the tests' path: one thread, a try-lock).
fn render(reason: &str, context: &str) -> Option<String> {
    let snap = take_snapshot()?;
    let details = DETAILS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Some(render_snapshot(&snap, &details, reason, context))
}

fn render_snapshot(f: &Snapshot, details: &[(u32, u32, String)], reason: &str, context: &str) -> String {
    let now = f.now;
    let keep_ms = f.seconds * 1000;
    let from = now.saturating_sub(keep_ms);
    let mut out = String::with_capacity(256 * 1024);
    let _ = writeln!(out, "mc164 Rust client flight recorder v{}", env!("MC_VERSION"));
    let _ = writeln!(out, "saved: {} ({reason})", stamp());
    let _ = writeln!(out, "kept: the last {} s; times are milliseconds since the program started (now = {now}), t = client tick", f.seconds);
    let _ = writeln!(out, "\n== context ==\n{}", context.trim_end());

    // frame times
    let recs: Vec<FrameRec> = f.frames.iter().copied().filter(|r| r.ms >= from).collect();
    let mut times: Vec<(u32, u32)> = recs.iter().map(|r| (r.ms, r.work)).collect();
    let _ = writeln!(out, "\n== frame times (microseconds of work per frame: from the start of the frame to after the swap, the limiter's sleeps taken out) ==");
    if times.is_empty() {
        let _ = writeln!(out, "(no frames)");
    } else {
        let mut sorted: Vec<u32> = times.iter().map(|t| t.1).collect();
        sorted.sort_unstable();
        let avg = sorted.iter().map(|&v| v as u64).sum::<u64>() / sorted.len() as u64;
        let _ = writeln!(
            out,
            "{} frames: avg {avg} us, median {}, p99 {}, max {}; frames over 50 ms: {}",
            sorted.len(),
            sorted[sorted.len() / 2],
            sorted[(sorted.len() * 99 / 100).min(sorted.len() - 1)],
            sorted[sorted.len() - 1],
            sorted.iter().filter(|&&v| v > 50_000).count()
        );
        let _ = writeln!(out, "the last 200 frames (ms at the end of the frame: microseconds):");
        let skip = times.len().saturating_sub(200);
        times.drain(..skip);
        for chunk in times.chunks(10) {
            let row: Vec<String> = chunk.iter().map(|(ms, us)| format!("{ms}:{us}")).collect();
            let _ = writeln!(out, "  {}", row.join(" "));
        }
    }

    write_stages(&mut out, &recs);

    // the timeline: ticks, packets and events merged by sequence number
    let mut lines: Vec<(u64, String)> = Vec::new();
    let mut add = |kind: &str, seq: u64, ms: u32, tick: i32, text: String| {
        if ms >= from {
            lines.push((seq, format!("[{ms:>8} t={tick:<6} {kind}] {text}")));
        }
    };
    for l in f.ticks.iter() {
        add("TICK", l.seq, l.ms, l.tick, l.text());
    }
    for l in f.packets.iter() {
        add("PKT ", l.seq, l.ms, l.tick, l.text());
    }
    for l in f.events.iter() {
        add("EVT ", l.seq, l.ms, l.tick, l.text());
    }
    lines.sort_by_key(|(s, _)| *s);
    let _ = writeln!(out, "\n== timeline: ticks, packets (> sent, < received) and events ({} lines) ==", lines.len());
    for (_, l) in &lines {
        let _ = writeln!(out, "{l}");
    }

    // entity draws of the last ~2 s
    let ent_from = now.saturating_sub(ENTITY_SECONDS * 1000);
    let ents: Vec<&EntityRec> = f.entities.iter().filter(|l| l.ms >= ent_from).collect();
    let _ = writeln!(out, "\n== entity draws of the last {ENTITY_SECONDS} s ({} lines; f = frame, # = draw order in the frame, at most {ENTITIES_PER_FRAME} per frame; the GL state ('| gl ...') is read back only for the capture frame) ==", ents.len());
    for l in ents {
        let mut text = String::with_capacity(256);
        l.draw.text(&mut text, l.frame, l.order);
        if let Some((_, _, gl)) = details.iter().find(|(fr, o, _)| *fr == l.frame && *o == l.order) {
            text.push_str(" | ");
            text.push_str(gl);
        }
        let _ = writeln!(out, "[{:>8} t={:<6}] {}", l.ms, l.tick, text);
    }
    out
}

/// [`with`] that tries again for a few milliseconds (the panic hook and the watchdog, which must not lose their record to a line being written).
fn with_retry<R>(mut f: impl FnMut(&mut Flight) -> R) -> Option<R> {
    for _ in 0..20 {
        if !enabled() {
            return None;
        }
        if let Some(r) = with(&mut f) {
            return Some(r);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    None
}

/// The last panic of a thread that is not the main one: (thread name, message, location, when).
type OtherPanic = (String, String, String, Instant);
static OTHER_PANIC: Mutex<Option<OtherPanic>> = Mutex::new(None);
/// The main thread (the one that called [`init_with`]).
static MAIN_THREAD: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();

/// A panic happened (the hook calls this on any thread): the message is kept as an event, and the recorder is written to
/// `flight-<date>-panic.txt` - at most five times a session and not twice within five seconds (a panic caught on a path that
/// keeps going can repeat every tick). Nothing in it may panic again (in a hook that aborts the program).
pub fn on_panic(message: &str, location: &str) {
    let me = std::thread::current();
    if MAIN_THREAD.get().is_some_and(|m| *m != me.id()) {
        if let Ok(mut o) = OTHER_PANIC.try_lock() {
            *o = Some((me.name().unwrap_or("unnamed").to_string(), message.to_string(), location.to_string(), Instant::now()));
        }
    }
    if !enabled() {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        event("panic", format_args!("{message} at {location}"));
        let Some(dir) = with_retry(|f| {
            let due = f.last_auto.is_none_or(|t| t.elapsed().as_secs() >= 5) && f.autos < 5;
            if due {
                f.last_auto = Some(Instant::now());
                f.autos += 1;
                Some(f.game_dir.clone())
            } else {
                None
            }
        })
        .flatten() else {
            return;
        };
        let stem = next_stem(&dir, "-panic");
        match write(&stem, &format!("automatic: panic: {message} at {location}"), "(panic: the context of a capture by key is not available here)") {
            Ok(p) => eprintln!("[client] flight recorder saved on a panic: {}", p.display()),
            Err(e) => eprintln!("[client] flight recorder could not be saved: {e}"),
        }
    });
}

/// The program ends with a crash: the last dump, whatever the rate limit says.
pub fn on_crash(game_dir: &Path, message: &str) {
    if !enabled() {
        return;
    }
    let stem = next_stem(game_dir, "-crash");
    if let Ok(p) = write(&stem, &format!("automatic: the client crashed: {message}"), "(crash)") {
        eprintln!("[client] flight recorder saved on the crash: {}", p.display());
    }
}

// --- the watchdog: a main thread that stops drawing frames -------------------------------------------------------------------------------

/// Milliseconds since the program started at the last frame's start (0: no frame yet).
static BEAT_MS: AtomicU64 = AtomicU64::new(0);
/// The main thread has not started a frame for this long: the watchdog saves the recorder (once per stall).
const STALL_MS: u64 = 20_000;
/// With a panic of another thread behind it, a stall this long ends the client with a crash report.
const CRASH_STALL_MS: u64 = 45_000;
/// A panic on another thread this recent before the stall began is taken for its cause: the client ends with a crash report.
const PANIC_WINDOW_MS: u64 = 120_000;

/// The main thread starts a frame (the watchdog reads it; one clock read and a store).
pub fn heartbeat() {
    if let Some((_, start)) = HOME.get() {
        BEAT_MS.store((start.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Fine,
    /// Save the recorder: the main thread stalled.
    Save,
    /// Save and end with a crash report: another thread panicked shortly before the main thread stalled.
    Crash,
}

/// What the watchdog does at time `now` (ms): `beat` is the last frame start (0: none yet), `saved` whether this stall was saved already,
/// `panic_age` the age of the last panic of a thread that is not the main one.
fn judge(now: u64, beat: u64, saved: bool, panic_age: Option<u64>) -> Verdict {
    let stalled = now.saturating_sub(beat);
    if beat == 0 || stalled < STALL_MS {
        return Verdict::Fine;
    }
    // (the panic happened before the stall began, or a little after the last frame; a stall of 20 s may still end by itself, one of 45 s with a
    // dead thread behind it does not)
    if stalled >= CRASH_STALL_MS && panic_age.is_some_and(|age| age < PANIC_WINDOW_MS + stalled) {
        return Verdict::Crash;
    }
    if saved {
        Verdict::Fine
    } else {
        Verdict::Save
    }
}

/// Starts the watchdog thread (once, at program start). `crash` ends the program with the crash report (`client_panicked`) and does not return.
pub fn start_watchdog(game_dir: PathBuf, crash: fn(&Path, String)) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // (called on the main thread: the stack a stall reports, DEEP-BEACON-HANG)
        crate::stall_stack::register_main_thread();
        mc_server::crash_watch::set_stacks_hook(crate::stall_stack::server_hang_text);
        let _ = std::thread::Builder::new().name("flight-watchdog".into()).spawn(move || {
            let mut saved_for = 0u64;
            // (`MC_STALL_STACK_TEST=1`: one report of the main thread's stack 4 s after the start, to see that the capture works on this build)
            let mut selftest = std::env::var_os("MC_STALL_STACK_TEST").is_some();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let Some((_, start)) = HOME.get() else { continue };
                let (now, beat) = (start.elapsed().as_millis() as u64, BEAT_MS.load(Ordering::Relaxed));
                if selftest && now >= 4000 {
                    selftest = false;
                    eprintln!("[client] stall stack self test: {:?}", crate::stall_stack::write_report(&game_dir, "self test"));
                }
                let panic_info = OTHER_PANIC.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let panic_age = panic_info.as_ref().map(|p| p.3.elapsed().as_millis() as u64);
                match judge(now, beat, saved_for == beat, panic_age) {
                    Verdict::Fine => {}
                    Verdict::Save => {
                        saved_for = beat;
                        let secs = now.saturating_sub(beat) / 1000;
                        let _ = std::panic::catch_unwind(|| {
                            event("warn", format_args!("the main thread has not started a frame for {secs} s"));
                            if enabled() {
                                let stem = next_stem(&game_dir, "-stall");
                                let _ = write(&stem, &format!("automatic: the main thread has not started a frame for {secs} s"), "(stall: the context of a capture by key is not available here)");
                            }
                        });
                        eprintln!("[client] the main thread has not started a frame for {secs} s (the flight recorder was saved)");
                        // (DEEP-BEACON-HANG: where the main thread is, in `crash-reports/stall-DATE-client-stack.txt`; also with the recorder off)
                        let stack = std::panic::catch_unwind(|| crate::stall_stack::write_report(&game_dir, &format!("the main thread has not started a frame for {secs} s")));
                        if let Ok(Some(p)) = stack {
                            eprintln!("[client] the main thread's stack: {}", p.display());
                        }
                    }
                    Verdict::Crash => {
                        let (name, message, location) = panic_info.map_or_else(|| ("?".into(), "a panic".into(), "?".into()), |(n, m, l, _)| (n, m, l));
                        crash(&game_dir, format!("{message} (thread {name} at {location}; the game then stopped responding)"));
                    }
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voice audit 2026-11-11 (3): a `MCRS|Voice` packet's dump (the Hello's key, a group's password) never reaches the recorder's lines, in either direction.
    #[test]
    fn voice_packets_are_logged_without_their_payload() {
        use mc_net::packets::CustomPayload;
        use mc_net::{JString, Packet};
        let key = [0xABu8; 32];
        let mut data = vec![0u8; 8];
        data.extend_from_slice(&key);
        data.extend_from_slice(b"hunter2");
        let p = CustomPayload { channel: JString::from("MCRS|Voice"), size: data.len() as i32, data: Some(data) };
        let line = redact_packet(p.id(), humanize(&p.dump()));
        assert_eq!(line, "(MCRS|Voice payload left out)");
        // another channel keeps its dump, and so does every other packet
        let other = CustomPayload { channel: JString::from("MCRS|Ext"), size: 1, data: Some(vec![2]) };
        let kept = redact_packet(other.id(), humanize(&other.dump()));
        assert!(kept.contains("MCRS|Ext"), "{kept}");
        assert_eq!(redact_packet(3, "MCRS|Voice".to_string()), "MCRS|Voice");
    }

    /// The recorder is one global: the tests that start it run one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn voice_frames_and_the_voice_screens_keys_are_not_recorded() {
        assert_eq!(redact_packet(248, "VoiceFrame { pcm: [1, 2] }".into()), "(voice frame left out)");
        assert_eq!(redact_packet(3, "chat".into()), "chat");
        assert_eq!(key_line(30, "VoiceScreen"), "key (left out) screen=VoiceScreen");
        assert_eq!(key_line(30, "game"), "key 30 screen=game");
    }

    #[test]
    fn a_ring_keeps_the_newest_lines_in_order() {
        let mut r: Ring<32> = Ring::new(3);
        for i in 0..5u64 {
            r.push(i, i as u32, 0, format_args!("line {i}"));
        }
        let got: Vec<String> = r.iter().map(|l| l.text()).collect();
        assert_eq!(got, ["line 2", "line 3", "line 4"]);
    }

    #[test]
    fn a_long_line_is_cut_not_overflowed() {
        let mut r: Ring<8> = Ring::new(2);
        r.push(1, 0, 0, format_args!("0123456789"));
        assert_eq!(r.iter().next().unwrap().text(), "01234567");
    }

    #[test]
    fn a_packet_dump_is_read_back_into_values() {
        let d = "x=d406ed00000000000;yaw=f00000000;onGround=z1;channel=s004d0043007c004200720061006e0064;size=7;pitch=f42b40000;e=[d0,d3ff0000000000000];";
        assert_eq!(humanize(d), "x=246.5;yaw=0;onGround=true;channel=\"MC|Brand\";size=7;pitch=90;e=[0,1];");
    }

    #[test]
    fn the_stage_report_splits_a_frame_and_leaves_the_limiter_out_of_the_work() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        init(Path::new("flight-test-unused"));
        // an empty record reports no frames and does not divide by zero
        let mut s = String::new();
        write_stages(&mut s, &[]);
        assert!(s.contains("(no frames)"), "{s}");
        for tick_frame in [true, false, false, true] {
            frame_begin();
            stage_add(Stage::World, 4000);
            stage_add(Stage::Swap, 1500);
            stage_add(Stage::EmuWait, 900);
            stage_add(Stage::Limiter, 2000);
            if tick_frame {
                stage_add(Stage::Ticks, 3000);
                stage_add(Stage::TickCount, 1);
            }
            frame_end(12_000);
        }
        let text = render("test", "").unwrap();
        assert!(text.contains("== frame stages"), "{text}");
        // 12000 us total, 2000 of them the limiter's sleep: 10000 of work
        assert!(text.contains("work       avg   10000 median   10000"), "{text}");
        assert!(text.contains("frames with client ticks: 2 (avg work 10000, ticks 3000, net 0); without: 2 (avg work 10000)"), "{text}");
        assert!(text.contains("limiter sleep (not work) 2000 us"), "{text}");
        // the stage names and the stage list stay in step
        assert_eq!(STAGE_NAMES[Stage::TickCount as usize], "n_ticks");
        assert_eq!(STAGE_NAMES[Stage::Gpu as usize], "gpu");
        assert_eq!(STAGE_NAMES[Stage::GTerrain as usize], "g_terrain");
        assert_eq!(STAGE_NAMES[Stage::GPart as usize], "g_part");
        // (P-0: the render thread's subsystem columns, named after `render_vk::emu::rt_stats::NAMES` in the order of its tags after `other`)
        for (stage, name) in [(Stage::RtEnt, "rt_ent"), (Stage::RtBe, "rt_be"), (Stage::RtTerrain, "rt_terrain"), (Stage::RtPart, "rt_part"), (Stage::RtGui, "rt_gui"), (Stage::RtSky, "rt_sky"), (Stage::RtFrame, "rt_frame"), (Stage::RtOther, "rt_other"), (Stage::RtIdle, "rt_idle"), (Stage::RtCalls, "rt_calls"), (Stage::RtBreaks, "rt_breaks"), (Stage::RtUploadsKb, "rt_uploads_kb"), (Stage::RtVkCmds, "rt_vkcmds")] {
            assert_eq!(STAGE_NAMES[stage as usize], name);
        }
        assert_eq!(STAGE_NAMES[Stage::RtPresent as usize + 1], "rt_ent");
        assert_eq!(STAGE_NAMES[Stage::RtVkCmds as usize + 1], "gpu");
        assert_eq!(stage_of("terrain"), Some(Stage::Terrain));
        assert_eq!(stage_of("mesh_upload"), None);
        // (P-1)
        assert_eq!(stage_of("release_held"), Some(Stage::ReleaseHeld));
        assert_eq!(stage_of("integ_scan"), Some(Stage::IntegScan));
        assert_eq!(STAGE_NAMES[Stage::RtStaging as usize], "rt_stage_us");
        assert_eq!(STAGE_NAMES[Stage::GPose as usize + 1], "release_held");
        assert_eq!(lap_stage("l_blockent"), Some(Stage::WBlockEnt));
        assert_eq!(lap_stage("l_terrain"), None);
        assert_eq!(STAGE_NAMES[Stage::WHand as usize], "w_hand");
        assert_eq!(STAGE_NAMES[Stage::EntSkip as usize], "ent_skip");
        assert_eq!(STAGE_NAMES[Stage::HangSkipped as usize], "hang_skipped");
        // HUD-GUI-REST: the gui laps and their columns stay in step
        assert_eq!(lap_stage("h_f3"), Some(Stage::GuiF3));
        assert_eq!(lap_stage("h_start"), None);
        assert_eq!(STAGE_NAMES[Stage::GuiPrep as usize], "gui_prep");
        assert_eq!(STAGE_NAMES[Stage::GuiScreen as usize], "gui_screen");
        assert_eq!(STAGE_NAMES[Stage::GuiXp as usize], "gui_xp");
        ENABLED.store(false, Ordering::Relaxed);
    }

    #[test]
    fn frames_without_a_gpu_readback_stay_out_of_the_gpu_columns() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        init(Path::new("flight-test-unused"));
        for timed in [true, false, true, false] {
            frame_begin();
            stage_add(Stage::World, 4000);
            if timed {
                stage_add(Stage::Gpu, 1000);
                stage_add(Stage::GTerrain, 800);
            }
            stage_add(Stage::DynLights, 2);
            frame_end(5000);
        }
        let text = render("test", "").unwrap();
        // (the two frames with no readback would pull a plain average down to 500 and 400)
        assert!(text.contains("gpu and g_* figures: 2 of 4 frames had a GPU readback"), "{text}");
        assert!(text.contains("gpu        avg    1000 median    1000"), "{text}");
        assert!(text.contains("g_terrain  avg     800 median     800"), "{text}");
        // (the other columns still count every frame; the light count is one)
        assert!(text.contains("dyn_lights avg       2 median       2"), "{text}");
        assert!(text.contains("world      avg    4000 median    4000"), "{text}");
        assert_eq!(STAGE_NAMES[Stage::DynLights as usize], "dyn_lights");
    }

    #[test]
    fn letters_map_to_the_lwjgl_codes_and_back() {
        assert_eq!(letter_code('r'), Some(19));
        assert_eq!(letter_code('Q'), Some(16));
        assert_eq!(letter_code('m'), Some(50));
        assert_eq!(letter_code('1'), None);
        assert_eq!(DEFAULT_KEY, letter_code('R').unwrap());
    }

    #[test]
    fn entity_draws_are_kept_compact_and_the_gl_state_only_in_the_capture_frame() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let draw = |id: u64| EntityDraw { id, net: 7, label: Label::player("Steve"), pos: (1.5, 64.0, -2.25), rel: (0.5, -1.0, 3.0), yaw: 90.0, body_yaw: 45.0, level: 15728880, dry: id == 2 };
        init(Path::new("flight-test-unused"));
        assert!(enabled());
        // an ordinary frame: no GL state wanted, the line comes without it
        frame_begin();
        assert!(!detail_frame());
        let order = entity_slot().unwrap();
        entity_draw(order, draw(1), None);
        // a capture request: the frame after it is the detail frame, and only its end takes the request
        request_capture();
        assert!(!take_capture_request());
        frame_begin();
        assert!(detail_frame());
        let order = entity_slot().unwrap();
        entity_draw(order, draw(2), Some(String::from("gl lighting 1")));
        assert!(take_capture_request());
        assert!(!take_capture_request());
        let text = render("test", "").unwrap();
        let lines: Vec<&str> = text.lines().filter(|l| l.contains("Player(Steve)")).collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains("id=1 net=7 Player(Steve) at 1.500,64.000,-2.250 rel 0.50,-1.00,3.00 yaw 90.0 bodyyaw 45.0 light 15728880 (sky 15 block 15) lightmap (240,240)"), "{}", lines[0]);
        assert!(!lines[0].contains("| gl"));
        assert!(lines[1].ends_with("lightmap (240,240) dry | gl lighting 1"), "{}", lines[1]);
        ENABLED.store(false, Ordering::Relaxed);
    }

    /// FLIGHT-SAVE-FREEZE: the stamp has dots (`12.30.05`), so `Path::with_extension` swapped its seconds for `txt` and `next_stem` never found a
    /// free name for a second save within the same minute: it looped for ever on the main thread.
    #[test]
    fn two_saves_in_the_same_minute_get_two_names_and_no_loop() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let path = dir.path().to_path_buf();
        // (a thread, so that a hang fails the test instead of stopping it)
        std::thread::spawn(move || {
            let stems: Vec<PathBuf> = (0..5).map(|_| next_stem(&path, "")).collect();
            let _ = tx.send(stems);
        });
        let stems = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("next_stem did not return");
        let mut names: Vec<PathBuf> = stems.iter().map(|s| with_ext(s, "txt")).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 5, "{stems:?}");
        // the stem keeps its dots: the extension is appended
        let first = with_ext(&stems[0], "png");
        assert!(first.to_string_lossy().ends_with(".png") && first.to_string_lossy().contains("flight-"), "{first:?}");
        assert_eq!(with_ext(Path::new("a/flight-2026-11-08_12.30.05"), "txt"), Path::new("a/flight-2026-11-08_12.30.05.txt"));
        // the panic and crash suffixes too
        assert_eq!(with_ext(Path::new("flight-2026-11-08_12.30.05-panic"), "txt"), Path::new("flight-2026-11-08_12.30.05-panic.txt"));
        // every txt exists (reserved) in the folder
        assert_eq!(std::fs::read_dir(folder(dir.path())).unwrap().count(), 5);
    }

    #[test]
    fn a_save_runs_on_its_own_thread_writes_the_snapshot_and_tells_the_chat() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        frame_begin();
        event("input", format_args!("a marker line"));
        frame_end(9_000);
        let _ = take_done();
        let (a, b) = (next_stem(dir.path(), ""), next_stem(dir.path(), ""));
        assert_ne!(a, b);
        save_async(a.clone(), "test one".into(), "context one".into(), 1);
        save_async(b.clone(), "test two".into(), "context two".into(), 1);
        let mut lines = Vec::new();
        let t0 = Instant::now();
        while lines.len() < 2 && t0.elapsed().as_secs() < 10 {
            lines.extend(take_done());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines.iter().all(|l| l.starts_with("Saved flight recorder: flight-")), "{lines:?}");
        let (ta, tb) = (std::fs::read_to_string(with_ext(&a, "txt")).unwrap(), std::fs::read_to_string(with_ext(&b, "txt")).unwrap());
        assert!(ta.contains("test one") && ta.contains("context one") && ta.contains("a marker line"), "{ta}");
        assert!(tb.contains("test two") && tb.contains("context two"), "{tb}");
        // the recording went on while the saves ran: the live rings are not held by a save
        event("input", format_args!("after"));
        assert!(render("t", "").unwrap().contains("after"));
        ENABLED.store(false, Ordering::Relaxed);
    }

    #[test]
    fn a_save_of_the_capture_frame_carries_its_gl_state_and_never_waits_for_a_lock() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        request_capture();
        frame_begin();
        let order = entity_slot().unwrap();
        entity_draw(order, EntityDraw { id: 3, net: 1, label: Label::Kind("Item"), pos: (0.0, 0.0, 0.0), rel: (0.0, 0.0, 0.0), yaw: 0.0, body_yaw: 0.0, level: 0, dry: false }, Some("gl lighting 0".into()));
        let frame = FRAME_NO.load(Ordering::Relaxed);
        // the recorder's lock is taken (a thread is in the middle of a line): no snapshot now, the save thread takes it a moment later
        let held = FLIGHT.lock().unwrap();
        assert!(take_snapshot().is_none());
        let stem = next_stem(dir.path(), "");
        save_async(stem.clone(), "locked".into(), "ctx".into(), frame);
        drop(held);
        let t0 = Instant::now();
        let mut lines = Vec::new();
        while lines.is_empty() && t0.elapsed().as_secs() < 10 {
            lines = take_done();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(lines.len(), 1, "{lines:?}");
        let text = std::fs::read_to_string(with_ext(&stem, "txt")).unwrap();
        assert!(text.contains("Item at 0.000,0.000,0.000") && text.contains("| gl lighting 0"), "{text}");
        ENABLED.store(false, Ordering::Relaxed);
    }

    #[test]
    fn a_poisoned_recorder_lock_does_not_end_the_recording() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        init(Path::new("flight-test-unused"));
        let _ = std::thread::spawn(|| {
            let _g = FLIGHT.lock().unwrap();
            panic!("poison the recorder's lock");
        })
        .join();
        event("input", format_args!("after the poison"));
        assert!(render("t", "").unwrap().contains("after the poison"));
        ENABLED.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_watchdog_saves_a_stall_once_and_ends_the_game_only_after_another_threads_panic() {
        let s = |n: u64| n * 1000;
        // frames come: fine; no frame yet: fine
        assert_eq!(judge(s(100), s(99), false, None), Verdict::Fine);
        assert_eq!(judge(s(100), 0, false, None), Verdict::Fine);
        // a 30 s stall: saved once
        assert_eq!(judge(s(130), s(100), false, None), Verdict::Save);
        assert_eq!(judge(s(131), s(100), true, None), Verdict::Fine);
        // a panic on another thread 90 s before: a short stall is only saved, a long one is a crash
        assert_eq!(judge(s(130), s(100), false, Some(s(40))), Verdict::Save);
        assert_eq!(judge(s(150), s(100), true, Some(s(60))), Verdict::Crash);
        // an old panic is not the cause
        assert_eq!(judge(s(1000), s(500), true, Some(s(990))), Verdict::Fine);
    }

    #[test]
    fn a_panic_on_another_thread_is_noted_for_the_watchdog() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        *OTHER_PANIC.lock().unwrap() = None;
        // (no automatic dump: the five a session may write are used up)
        with(|f| f.autos = 5);
        let t = std::thread::Builder::new().name("worker-x".into()).spawn(|| on_panic("boom", "x.rs:1")).unwrap();
        t.join().unwrap();
        let noted = OTHER_PANIC.lock().unwrap().clone();
        let o = noted.expect("noted");
        assert_eq!((o.0.as_str(), o.1.as_str()), ("worker-x", "boom"));
        *OTHER_PANIC.lock().unwrap() = None;
        ENABLED.store(false, Ordering::Relaxed);
    }
}
