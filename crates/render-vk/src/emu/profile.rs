//! `MC_EMU_PROFILE`: what the fixed-function emulator costs, per frame and per subsystem (`docs/CLIENT_PERF_VULKAN.md` 6.1a). The emulator is
//! a bootstrap; each native path (entities, GUI, sky ...) retires the share it covers, and this counter says which share is largest. The
//! caller tags what it draws (`render_gl::emu_tag`); every GL call the emulator handles is charged to the tag in force: its CPU time,
//! one call, and for a draw its vertices.
//!
//! `MC_EMU_PROFILE=1` prints a report every 120 frames, `=N` every N frames, unset / `0` / empty is off (no clock is read then).

use super::Counts;

/// The subsystem tags, by index: the same order as `render_gl::emu_tag::Tag` (a test with the `gl-stub` feature compares them).
pub const TAG_NAMES: [&str; COUNT] = ["other", "gui", "text", "hud", "sky", "terrain", "entities", "block_entities", "hand", "particles", "shadows", "name_tags"];
pub const COUNT: usize = 12;

/// A tag as an index into [`TAG_NAMES`] (an out-of-range index counts as `other`).
pub type Tag = usize;

pub const OTHER: Tag = 0;
pub const GUI: Tag = 1;
pub const HUD: Tag = 3;
pub const TERRAIN: Tag = 5;
pub const ENTITIES: Tag = 6;
pub const SKY: Tag = 4;

/// What one tag was charged over the reporting window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagCounters {
    pub calls: u64,
    pub draws: u64,
    pub vertices: u64,
    pub ns: u64,
}

/// Counters that are not per tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub pipeline_binds: u64,
    pub pipelines_built: u64,
    pub texture_binds: u64,
    pub uniform_binds: u64,
    pub uploads: u64,
    pub uploaded_bytes: u64,
    pub pass_breaks: u64,
    /// Barrier commands recorded for texture uploads (IGPU-5: two for all the frame's queued uploads, two for each upload that breaks the scope).
    pub upload_barriers: u64,
    pub unsupported_calls: u64,
    /// Display lists made static device meshes.
    pub mesh_uploads: u64,
    /// Recorded commands replayed by `glCallList(s)` (they are GL calls the game did not make one by one).
    pub list_ops: u64,
    /// Native passes recorded inside the frame (VK7b: the terrain, the particles) and the CPU time they took: they are not emulator work,
    /// listed so a frame's total can be told from the emulator's share.
    pub native_passes: u64,
    pub native_ns: u64,
    /// The native entity path (N1): batches recorded, model parts (instances) in them, and instanced draws (runs of one mesh). The batches' CPU
    /// time is charged to the tag that was in force when their first part was drawn.
    pub entity_batches: u64,
    pub entity_instances: u64,
    pub entity_draws: u64,
    /// Bindless batches (N1c) are drawn by `vkCmdDrawIndexedIndirect`: the calls (a batch is one unless its meshes sit in several arena chunks).
    pub entity_indirect_calls: u64,
    /// The `vkCmdDrawIndexed*` commands the entity batches issued (SOD-16): one per run drawn directly, one per arena chunk drawn indirectly.
    pub entity_vk_draws: u64,
    /// Why batches ended (only counted while profiling): a part under another [`crate::entities::batch::Prep`] (by the part of it that differs;
    /// several can differ at once), and the rest (the emulator recorded something else: another draw, a clear, an upload).
    pub entity_end_prep: [u64; 6],
    pub entity_end_state: u64,
    /// CPU time (ns, only counted while profiling) of the native entity path: `entity_draw` calls (including the batches they end and the
    /// preps below), the state of a new batch (`Prep` and the texture's table entries), and recording the batches.
    pub entity_draw_ns: u64,
    pub entity_prep_ns: u64,
    /// How often that state was built (a part under a new epoch).
    pub entity_preps: u64,
    pub entity_flush_ns: u64,
    /// Merged draws (N2 / N5, `merge`): the draws that joined a batch, the batches recorded, glyphs that joined without their GL calls
    /// (`Emu::gui_glyph`'s fast path) and tesselator batches handed over whole (`Emu::tess_draw`).
    pub merge_joined: u64,
    pub merge_batches: u64,
    pub merge_glyphs: u64,
    pub tess_draws: u64,
    /// The dry sink (SOD-17): runs handed over, the GL calls they absorbed and the commands they ran.
    pub dry_batches: u64,
    pub dry_absorbed: u64,
    pub dry_ran: u64,
    /// The model walk's batches (SOD-18): region ops that reached the worker as one command, and the ops in them.
    pub walk_batches: u64,
    pub walk_ops: u64,
    /// E2-0 (`docs/extensions/perf/E2-GPU-POSE-PLAN.md`): the render thread's matrix work per model part, in TSC ticks ([`tick`]; only counted while
    /// profiling): the part-matrix ops of the regions (`pose_math`), the normal matrix of the records (`pose_nrm`), the record build (`inst_new`: rows copy,
    /// normal matrix; `inst_write`: the 128 bytes into the batch's bytes). Counts: ops, parts, `Mat4::rotate` cache lookups and misses.
    pub pose_math_ticks: u64,
    pub pose_ops: u64,
    pub pose_nrm_ticks: u64,
    pub pose_nrm_calls: u64,
    pub inst_new_ticks: u64,
    pub inst_write_ticks: u64,
    pub pose_parts: u64,
    pub pose_rot_calls: u64,
    pub pose_rot_misses: u64,
    /// E2-1: parts posed on the GPU (tagged records), parts the tape left to the CPU (a chain too long), tape words written, dispatches, the CPU time of the
    /// tape's own appends (ticks), and the chain-length histogram (`pose::HIST_EDGES`).
    pub gpu_pose_parts: u64,
    pub gpu_pose_cpu_parts: u64,
    pub gpu_pose_tape_words: u64,
    pub gpu_pose_dispatches: u64,
    pub gpu_pose_tape_ticks: u64,
    pub gpu_pose_hist: [u64; 12],
}

/// A cheap monotonic tick (the TSC on x86-64; nanoseconds elsewhere): two reads cost a few ns, where `Instant::now` costs 20-30 each on Windows.
#[inline(always)]
pub fn tick() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: `rdtsc` reads a counter
        unsafe { core::arch::x86_64::_rdtsc() }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
    }
}

/// Nanoseconds per [`tick`], measured between the first call (the profile's start) and now.
fn ns_per_tick() -> f64 {
    static START: std::sync::OnceLock<(std::time::Instant, u64)> = std::sync::OnceLock::new();
    let (t0, k0) = START.get_or_init(|| (std::time::Instant::now(), tick()));
    let (dt, dk) = (t0.elapsed().as_nanos() as f64, tick().wrapping_sub(*k0) as f64);
    if dk > 0.0 && dt > 1e6 {
        dt / dk
    } else {
        1.0
    }
}

/// SOD-18: the GL calls (and region ops) the game thread handed to the emulator, by the line of the forwarder that made them (only counted
/// while profiling; the report lists the largest per frame).
type SiteMap = std::collections::HashMap<(&'static str, u32), u64>;
static SITES: std::sync::Mutex<Option<SiteMap>> = std::sync::Mutex::new(None);

/// One call from `loc` (a `#[track_caller]` chain ending at the forwarder).
pub fn note_site(loc: &'static std::panic::Location<'static>) {
    let mut g = SITES.lock().unwrap_or_else(|e| e.into_inner());
    *g.get_or_insert_with(Default::default).entry((loc.file(), loc.line())).or_default() += 1;
}

/// The sites counted since the last report, largest first, and starts over.
fn take_sites() -> Vec<((&'static str, u32), u64)> {
    let mut g = SITES.lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<_> = g.take().map(|m| m.into_iter().collect()).unwrap_or_default();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

pub struct Profile {
    pub enabled: bool,
    every: u32,
    frames: u32,
    by_tag: [TagCounters; COUNT],
    totals: Totals,
    /// CPU time that was charged to another tag than the call it ran inside of (a batch recorded by the call that ended it): the call's own
    /// time is shortened by this much.
    carve: u64,
    /// Frames since the start (for the exit summary).
    pub all_frames: u64,
}

/// `MC_EMU_PROFILE`'s value: the frames between reports. `None` when it is off.
pub fn parse_every(v: Option<&str>) -> Option<u32> {
    let v = v?.trim();
    if v.is_empty() || v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") {
        return None;
    }
    match v.parse::<u32>() {
        Ok(n) if n > 0 => Some(if n == 1 { 120 } else { n }),
        // any other text ("on", "true") means the default window
        _ => Some(120),
    }
}

impl Profile {
    pub fn new(every: Option<u32>) -> Profile {
        if every.is_some() {
            let _ = ns_per_tick();
            crate::entities::instance::NRM_PROFILE.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Profile {
            enabled: every.is_some(),
            every: every.unwrap_or(120),
            frames: 0,
            by_tag: [TagCounters::default(); COUNT],
            totals: Totals::default(),
            carve: 0,
            all_frames: 0,
        }
    }

    pub fn from_env() -> Profile {
        Profile::new(parse_every(std::env::var("MC_EMU_PROFILE").ok().as_deref()))
    }

    /// One GL call took `ns` of CPU time in the emulator.
    pub fn call(&mut self, tag: Tag, ns: u64) {
        let c = &mut self.by_tag[tag.min(COUNT - 1)];
        c.calls += 1;
        c.ns += ns;
    }

    /// `ns` of CPU time went into work for `tag` that ran inside a call charged to another tag: it is charged to `tag`, and the running call
    /// gives it up ([`Profile::take_carve`]).
    pub fn carve_to(&mut self, tag: Tag, ns: u64) {
        self.by_tag[tag.min(COUNT - 1)].ns += ns;
        self.carve += ns;
    }

    /// The time carved out of the call that just ran (and the start of the next count).
    pub fn take_carve(&mut self) -> u64 {
        std::mem::take(&mut self.carve)
    }

    /// A draw of `vertices` vertices was issued.
    pub fn draw(&mut self, tag: Tag, vertices: u64) {
        let c = &mut self.by_tag[tag.min(COUNT - 1)];
        c.draws += 1;
        c.vertices += vertices;
    }

    pub fn totals_mut(&mut self) -> &mut Totals {
        &mut self.totals
    }

    pub fn counters(&self, tag: Tag) -> TagCounters {
        self.by_tag[tag.min(COUNT - 1)]
    }

    /// The frame ended. Returns the report text when the window is full (and starts the next window).
    pub fn end_frame(&mut self, extra: &Counts) -> Option<String> {
        self.all_frames += 1;
        if !self.enabled {
            return None;
        }
        self.frames += 1;
        if self.frames < self.every {
            return None;
        }
        let text = self.report(extra);
        self.frames = 0;
        self.by_tag = [TagCounters::default(); COUNT];
        self.totals = Totals::default();
        Some(text)
    }

    /// The report for the window so far (per-frame averages).
    pub fn report(&self, extra: &Counts) -> String {
        let n = f64::from(self.frames.max(1));
        let sum: TagCounters = self.by_tag.iter().fold(TagCounters::default(), |a, c| TagCounters {
            calls: a.calls + c.calls,
            draws: a.draws + c.draws,
            vertices: a.vertices + c.vertices,
            ns: a.ns + c.ns,
        });
        let t = &self.totals;
        let mut s = format!(
            "[emu-profile] {} frames: {:.3} ms/frame in the emulator, {:.0} calls, {:.0} draws, {:.0} pipeline binds, {:.0} texture binds, {:.0} uniform binds, {} uploads ({:.1} KiB/frame), {:.1} pass breaks/frame, {} pipelines built, {} unsupported calls, {} pipelines, {:.1} MiB rings, {} mesh uploads, {:.0} replayed list commands/frame\n",
            self.frames,
            sum.ns as f64 / 1e6 / n,
            sum.calls as f64 / n,
            sum.draws as f64 / n,
            t.pipeline_binds as f64 / n,
            t.texture_binds as f64 / n,
            t.uniform_binds as f64 / n,
            t.uploads,
            t.uploaded_bytes as f64 / 1024.0 / n,
            t.pass_breaks as f64 / n,
            t.pipelines_built,
            t.unsupported_calls,
            extra.pipelines,
            extra.ring_bytes as f64 / 1048576.0,
            t.mesh_uploads,
            t.list_ops as f64 / n,
        );
        if t.upload_barriers > 0 {
            s.push_str(&format!("[emu-profile]   texture upload barriers: {:.1}/frame for {:.1} uploads/frame\n", t.upload_barriers as f64 / n, t.uploads as f64 / n));
        }
        if t.entity_batches > 0 {
            s.push_str(&format!(
                "[emu-profile]   native entities: {:.1} batches/frame, {:.0} model parts, {:.0} instanced draws, {:.1} indirect calls/frame, {:.1} Vulkan draw commands/frame
",
                t.entity_batches as f64 / n,
                t.entity_instances as f64 / n,
                t.entity_draws as f64 / n,
                t.entity_indirect_calls as f64 / n,
                t.entity_vk_draws as f64 / n
            ));
        }
        if t.entity_batches > 0 && t.entity_end_state > 0 {
            let why: Vec<String> =
                crate::entities::batch::PREP_FIELDS.iter().zip(t.entity_end_prep).filter(|(_, c)| *c > 0).map(|(f, c)| format!("{f} {:.1}", c as f64 / n)).collect();
            s.push_str(&format!(
                "[emu-profile]   native entity batches ended by a part under another state: {:.1}/frame ({}); by another command: {:.1}/frame
",
                t.entity_end_state as f64 / n,
                why.join(", "),
                t.entity_batches.saturating_sub(t.entity_end_state) as f64 / n
            ));
        }
        if t.entity_batches > 0 && t.entity_draw_ns > 0 {
            s.push_str(&format!(
                "[emu-profile]   native entities CPU: {:.3} ms/frame in draw calls (of which {:.3} building the state of a new part {:.0} times, {:.3} recording batches)
",
                t.entity_draw_ns as f64 / 1e6 / n,
                t.entity_prep_ns as f64 / 1e6 / n,
                t.entity_preps as f64 / n,
                t.entity_flush_ns as f64 / 1e6 / n
            ));
        }
        if t.merge_batches > 0 || t.tess_draws > 0 {
            s.push_str(&format!(
                "[emu-profile]   merged draws: {:.0} draws joined {:.1} batches/frame ({:.0} glyphs by the fast path); {:.0} tesselator batches handed over whole/frame
",
                t.merge_joined as f64 / n,
                t.merge_batches as f64 / n,
                t.merge_glyphs as f64 / n,
                t.tess_draws as f64 / n
            ));
        }
        if t.dry_batches > 0 {
            s.push_str(&format!(
                "[emu-profile]   dry sink: {:.0} runs/frame took {:.0} GL calls and ran {:.0} commands
",
                t.dry_batches as f64 / n,
                t.dry_absorbed as f64 / n,
                t.dry_ran as f64 / n
            ));
        }
        if t.walk_batches > 0 {
            s.push_str(&format!(
                "[emu-profile]   model walk: {:.0} batches/frame took {:.0} region ops\n",
                t.walk_batches as f64 / n,
                t.walk_ops as f64 / n
            ));
        }
        if t.pose_parts > 0 {
            let k = ns_per_tick() / 1e6 / n;
            let miss = if t.pose_rot_calls > 0 { 100.0 * t.pose_rot_misses as f64 / t.pose_rot_calls as f64 } else { 0.0 };
            s.push_str(&format!(
                "[emu-profile]   E2-0 pose: {:.0} CPU-posed parts/frame, {:.0} part-matrix ops ({:.0} Mat4::rotate lookups, {:.1} % misses): matrix math {:.3} ms/frame, normal matrices {:.3} ms ({:.0} computed), record build {:.3} ms (+ {:.3} ms write)\n",
                t.pose_parts as f64 / n,
                t.pose_ops as f64 / n,
                t.pose_rot_calls as f64 / n,
                miss,
                t.pose_math_ticks as f64 * k,
                t.pose_nrm_ticks as f64 * k,
                t.pose_nrm_calls as f64 / n,
                t.inst_new_ticks as f64 * k,
                t.inst_write_ticks as f64 * k
            ));
        }
        if t.gpu_pose_parts > 0 || t.gpu_pose_cpu_parts > 0 {
            let k = ns_per_tick() / 1e6 / n;
            let hist: Vec<String> = crate::entities::pose::HIST_LABELS.iter().zip(t.gpu_pose_hist).filter(|(_, c)| *c > 0).map(|(l, c)| format!("{l}:{:.0}", c as f64 / n)).collect();
            s.push_str(&format!(
                "[emu-profile]   GPU pose: {:.0} parts/frame posed on the GPU (+{:.0} CPU for a long chain), {:.0} tape words, {:.1} dispatches, tape appends {:.3} ms/frame; chain length histogram per frame {}\n",
                t.gpu_pose_parts as f64 / n,
                t.gpu_pose_cpu_parts as f64 / n,
                t.gpu_pose_tape_words as f64 / n,
                t.gpu_pose_dispatches as f64 / n,
                t.gpu_pose_tape_ticks as f64 * k,
                hist.join(" ")
            ));
        }
        if t.native_passes > 0 {
            s.push_str(&format!(
                "[emu-profile]   native passes outside the emulator: {:.1}/frame, {:.3} ms/frame\n",
                t.native_passes as f64 / n,
                t.native_ns as f64 / 1e6 / n
            ));
        }
        let sites = take_sites();
        if !sites.is_empty() {
            let total: u64 = sites.iter().map(|x| x.1).sum();
            s.push_str(&format!("[emu-profile]   calls handed over by the game thread: {:.0}/frame; the largest sites (file:line, per frame)\n", total as f64 / n));
            for ((file, line), c) in sites.iter().take(45) {
                let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
                s.push_str(&format!("[emu-profile]     site {file}:{line} {:.1}\n", *c as f64 / n));
            }
        }
        s.push_str("[emu-profile]   subsystem        ms/frame   calls/frame  draws/frame  vertices/frame\n");
        for (tag, name) in TAG_NAMES.iter().enumerate() {
            let c = self.by_tag[tag];
            if c.calls == 0 && c.draws == 0 {
                continue;
            }
            s.push_str(&format!(
                "[emu-profile]   {:<14} {:>9.3} {:>13.0} {:>12.0} {:>15.0}\n",
                name,
                c.ns as f64 / 1e6 / n,
                c.calls as f64 / n,
                c.draws as f64 / n,
                c.vertices as f64 / n,
            ));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_turns_it_on_with_a_window() {
        assert_eq!(parse_every(None), None);
        assert_eq!(parse_every(Some("")), None);
        assert_eq!(parse_every(Some("0")), None);
        assert_eq!(parse_every(Some("off")), None);
        assert_eq!(parse_every(Some("1")), Some(120));
        assert_eq!(parse_every(Some("30")), Some(30));
        assert_eq!(parse_every(Some(" 60 ")), Some(60));
        assert_eq!(parse_every(Some("on")), Some(120));
    }

    #[test]
    fn calls_and_draws_are_charged_to_their_tag() {
        let mut p = Profile::new(Some(2));
        p.call(GUI, 1000);
        p.call(GUI, 500);
        p.call(ENTITIES, 200);
        p.draw(GUI, 24);
        p.draw(GUI, 8);
        assert_eq!(p.counters(GUI), TagCounters { calls: 2, draws: 2, vertices: 32, ns: 1500 });
        assert_eq!(p.counters(ENTITIES), TagCounters { calls: 1, draws: 0, vertices: 0, ns: 200 });
        assert_eq!(p.counters(SKY), TagCounters::default());
    }

    #[test]
    fn a_report_comes_every_n_frames_and_resets() {
        let extra = Counts { pipelines: 3, ring_bytes: 2 * 1048576 };
        let mut p = Profile::new(Some(2));
        p.call(HUD, 2_000_000);
        p.draw(HUD, 12);
        assert!(p.end_frame(&extra).is_none());
        p.call(HUD, 2_000_000);
        let r = p.end_frame(&extra).expect("the second frame fills the window");
        assert!(r.contains("2 frames: 2.000 ms/frame"), "{r}");
        assert!(r.contains("hud"), "{r}");
        assert!(!r.contains("terrain"), "tags with nothing are left out: {r}");
        assert!(r.contains("3 pipelines, 2.0 MiB rings"), "{r}");
        // the window starts over
        assert_eq!(p.counters(HUD), TagCounters::default());
        assert!(p.end_frame(&extra).is_none());
        assert_eq!(p.all_frames, 3);
    }

    #[test]
    fn native_passes_are_listed_apart_from_the_emulator_when_there_were_any() {
        let mut p = Profile::new(Some(2));
        p.call(HUD, 1_000_000);
        assert!(!p.report(&Counts::default()).contains("native passes"), "none made, none listed");
        p.totals_mut().native_passes += 4;
        p.totals_mut().native_ns += 2_000_000;
        p.end_frame(&Counts::default());
        let r = p.end_frame(&Counts::default()).expect("the window is full");
        assert!(r.contains("native passes outside the emulator: 2.0/frame, 1.000 ms/frame"), "{r}");
    }

    #[test]
    fn merged_draws_are_listed_when_there_were_any() {
        let mut p = Profile::new(Some(2));
        p.call(GUI, 1_000);
        assert!(!p.report(&Counts::default()).contains("merged draws"), "none made, none listed");
        let t = p.totals_mut();
        t.merge_joined += 40;
        t.merge_batches += 4;
        t.merge_glyphs += 20;
        t.tess_draws += 6;
        p.end_frame(&Counts::default());
        let r = p.end_frame(&Counts::default()).expect("the window is full");
        assert!(r.contains("merged draws: 20 draws joined 2.0 batches/frame (10 glyphs by the fast path); 3 tesselator batches handed over whole/frame"), "{r}");
    }

    #[test]
    fn off_never_reports() {
        let mut p = Profile::new(None);
        assert!(!p.enabled);
        for _ in 0..500 {
            assert!(p.end_frame(&Counts::default()).is_none());
        }
        assert_eq!(p.all_frames, 500);
    }

    #[test]
    fn the_report_averages_over_the_frames() {
        let mut p = Profile::new(Some(4));
        let mut report = None;
        for _ in 0..4 {
            p.call(TERRAIN, 1_000_000);
            p.draw(TERRAIN, 100);
            p.totals_mut().uploaded_bytes += 2048;
            p.totals_mut().pass_breaks += 2;
            report = p.end_frame(&Counts::default());
        }
        // (the 4th frame completes the window)
        let r = report.expect("report");
        assert!(r.contains("1.000 ms/frame"), "{r}");
        assert!(r.contains("2.0 KiB/frame"), "{r}");
        assert!(r.contains("2.0 pass breaks/frame"), "{r}");
        assert!(r.contains("terrain"), "{r}");
    }
}
