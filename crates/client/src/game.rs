//! The in-world game: the client's view of a world (`Minecraft` with a `ClientWorld`): a server game (the integrated server's or a
//! dedicated one's; `remote.rs`, the chunks and entities arrive as packets) or a viewed scene (`--scene`: saved chunks, nothing
//! ticks). The camera, the renderer's frame (`render_world`), the HUD, the F3 lines, the loading screen and `GameMenuScreen`. The
//! old client-side simulated world (the sandbox) is gone (slice 1.7, docs/SANDBOX.md).

use crate::sky_render::CloudPhase;
use crate::gui::{self, Button};
use crate::hud_fade;
use crate::item_render::{self, lighting, ItemRenderer, RESCALE_NORMAL};
use crate::player::{OpenContainer, SandboxPlayer, SharedPlayer};
use crate::options_screens::OptionsScreen;
use crate::atlas::Atlas;
use crate::frustum::Frustum;
use crate::mesh_queue::{self, MeshQueue};
use crate::render_world::{self, Colormaps, WorldRenderer};
use crate::survival::{self, Bars};
use crate::screen::{draw_background_texture, render_background, Action, Base, MessageScreen, Screen};
use crate::world_load::LoadedWorld;
use crate::Ctx;
use mc_core::block;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::math_helper;
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use mc_core::world::{WalkClient, WalkKeys, World};
use render_gl::{gl, glu_perspective};
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::Arc;

pub mod audio;
mod arrival_hold;
mod hand;
mod light_overlay;
mod f3_modern;
pub mod horse_jump;
pub mod message_line;
mod play;
mod play_d210;
pub mod remote;
mod apply_pace;
mod pickup;
mod scene_sim;
mod stairs_aim;
pub mod sign;
mod sleep;
mod orbit;
mod limp;
pub mod third_person;

/// `ClientPlayerInteractionManager.getReach()`: 5 blocks in creative, 4.5 in survival.
/// `Entity.getLook(1.0F)`: the view direction from the angles, in floats with the table sines.
fn vanilla_look(yaw: f32, pitch: f32) -> (f64, f64, f64) {
    use mc_core::math_helper::{cos, sin};
    const DEG_TO_RAD: f32 = (std::f64::consts::PI / 180.0) as f32;
    let a = cos(-yaw * DEG_TO_RAD - std::f32::consts::PI);
    let b = sin(-yaw * DEG_TO_RAD - std::f32::consts::PI);
    let c = -cos(-pitch * DEG_TO_RAD);
    let d = sin(-pitch * DEG_TO_RAD);
    ((b * c) as f64, d as f64, (a * c) as f64)
}

fn reach(creative: bool) -> f64 {
    if creative {
        5.0
    } else {
        4.5
    }
}
/// The performance layer's group budget for a frame without a time limit (frame rate "max": vanilla makes one
/// `compileChunks` call; the layer merges up to this many milliseconds of calls into it).
const MESH_GROUP_MS: f64 = 4.0;
/// P19-9: the most ticks a lower render distance is held back (10 s).
#[cfg(feature = "vulkan")]
const RD_HOLD_MAX_TICKS: u32 = 200;
/// How often (ticks) `prune_render_window` looks.
const PRUNE_TICKS: i32 = 20;
/// GPU-COST-1: the vignette quad changes no pixel while its brightness is under this (a quarter of an 8-bit step at most: `render_vignette`).
const VIGNETTE_NOOP_BELOW: f32 = 1.0 / 1024.0;
/// RD80-1: it runs only when a chunk was removed or the window moved since its last run, or after this many looks regardless (a compile that finished for a column that
/// had gone while it ran: the window and the loaded set did not change again, so nothing else would send it).
const PRUNE_LOOKS_MAX: u32 = 30;

/// A `setupFog` call has set `GL_FOG_DISTANCE_MODE_NV` to `GL_EYE_RADIAL_NV` (GL context state: it outlives the world that set it).
static NV_RADIAL_SET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the client's half of the performance layer (meshes made ahead, groups of `compileChunks` calls, the fill gate) is on:
/// the layer is, and `MC_CLIENT_MESH=vanilla` (a measuring aid: the server keeps its layer) is not set.
#[cfg(feature = "perf-layer")]
fn client_layer_on() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    mc_core::perf::config().enabled && !*OFF.get_or_init(|| std::env::var("MC_CLIENT_MESH").is_ok_and(|v| v == "vanilla"))
}

/// The fill budget (chunk-load-speed): while a fill is running (many sections waiting) `update_chunks` meshes for a time budget
/// of the main thread per frame instead of the vanilla count (one `compileChunks` call at "max" frame rate, the rest of a cap's
/// 8 ms otherwise, which a slow frame has spent already). With the meshes made ahead a call costs ~0.1 ms (integrate and upload),
/// so the budget is 15 to 60 sections a frame. The budget is a share of the frame (0.5 to 6 ms, `budget_ms`): a fast frame takes a small hitch,
/// not 6 ms, and out-of-view sections get only a third of it once the ones in view are done. Which sections are picked, in which order, is
/// unchanged (`take_next`), and with nothing waiting the vanilla deadline is used as before.
/// PERF-STREAM: the share is taken of the frame WITHOUT its meshing (the smoothed frame minus the time `compile_dirty` took in it), so a fill
/// does not lengthen its own budget: at 800 fps (1.2 ms frames) the frame gets ~0.8 ms of meshing, not 1.5 ms; at 60 fps the same 6 ms as before.
/// (With the misses meshed on the workers, `mesh_defer.rs`, the main thread only integrates: ~0.05 to 0.15 ms a section.)
mod fill_budget {
    use std::time::{Duration, Instant};

    /// Sections waiting (dirty + held) from which a fill is running.
    pub const BACKLOG: usize = 64;
    /// The most main-thread time one frame spends on meshing while a fill runs (ms). Frames stay far under 33 ms.
    pub const MAX_BUDGET_MS: f64 = 6.0;
    /// The least (ms): a fast frame (1000 per second and more) takes a meshing hitch of this size, not the whole maximum (measured 2026-11-01: a 6 ms budget
    /// made 1300 frames of 800 over 5 ms while flying into new terrain; 1.5 ms made 120, the fill reached the same share of its sections at the same second;
    /// PERF-STREAM 2026-11-03: with the misses on the workers 0.5 ms keeps the fill as fast, see docs/decisions/pending/perf-stream.md).
    pub const MIN_BUDGET_MS: f64 = 0.5;
    /// The share of a frame without its meshing (smoothed) the meshing may take: a 60 fps frame gets the maximum, a 1000+ fps frame the minimum.
    /// (2/3 of the frame without meshing is the 0.4 of the whole frame the budget was before PERF-STREAM, at a frame that uses all of it.)
    pub const SHARE: f64 = 2.0 / 3.0;
    /// The part of the budget out-of-view sections may use in a frame: the sections in view are meshed first (`DirtyChunkSorter`), and once a call took
    /// none, the frame is not spent on what nobody sees (the invisible ones follow in the next frames).
    pub const INVISIBLE_SHARE: f64 = 0.35;
    /// The share of a slow frame the meshing may take at most: the 0.4 a fast frame already gives (`MIN_BUDGET_MS` x 800 fps), per second of wall time.
    pub const SLOW_FRAME_SHARE: f64 = 0.4;
    /// The most a slow frame spends on meshing (ms): at 30 fps 13 ms of a 33 ms frame, at 15 fps no more than this.
    pub const SLOW_MAX_MS: f64 = 14.0;

    thread_local! {
        /// A fill is running: from more than `BACKLOG` waiting until the queue is empty (so the tail of a fill is not left to one call a frame).
        static ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// The smoothed frame length without its meshing (ms) and when `deadline` was last called.
        static FRAME: std::cell::Cell<(f64, Option<Instant>)> = const { std::cell::Cell::new((16.0, None)) };
        /// The meshing time of the frame since the last `deadline` (ms, [`spent`]).
        static SPENT: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    }

    /// The tunables (`MC_FILL_SHARE`, `MC_FILL_MIN_MS`, `MC_FILL_MAX_MS`: A/B runs) or the constants.
    fn tuned() -> (f64, f64, f64) {
        static T: std::sync::OnceLock<(f64, f64, f64)> = std::sync::OnceLock::new();
        *T.get_or_init(|| {
            let env = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d);
            (env("MC_FILL_SHARE", SHARE), env("MC_FILL_MIN_MS", MIN_BUDGET_MS), env("MC_FILL_MAX_MS", MAX_BUDGET_MS))
        })
    }

    /// The meshing budget (ms) for frames of `base_ms` without their meshing: [`SHARE`] of it between the minimum and the maximum.
    pub fn budget_ms(base_ms: f64) -> f64 {
        let (share, min, max) = tuned();
        budget_with(base_ms, share, min, slow_max(base_ms, max))
    }

    /// The maximum for frames of `base_ms`: the fixed `max`, but at least [`SLOW_FRAME_SHARE`] of a slow frame, up to [`SLOW_MAX_MS`]. The fixed 6 ms
    /// was 40 % of a frame at 800 fps (0.5 ms x 800) but 18 % at 30 fps (6 ms x 30): a weak iGPU filled sections ~2x slower per second than the
    /// frame had room for. Frames up to 15 ms (67 fps and more) keep the 6 ms.
    pub fn slow_max(base_ms: f64, max: f64) -> f64 {
        max.max((base_ms * SLOW_FRAME_SHARE).min(SLOW_MAX_MS))
    }

    fn budget_with(base_ms: f64, share: f64, min: f64, max: f64) -> f64 {
        (base_ms * share).clamp(min, max.max(min))
    }

    /// The frame's meshing took `ms` (`compile_dirty`'s wall time): left out of the frame length the budget follows.
    pub fn spent(ms: f64) {
        SPENT.set(SPENT.get() + ms.max(0.0));
    }

    /// The length of a frame without its meshing: `dt_ms` less the `spent_ms` of meshing in it (at least a tenth of a millisecond).
    pub fn base_of(dt_ms: f64, spent_ms: f64) -> f64 {
        (dt_ms - spent_ms).max(0.1)
    }

    /// The time out-of-view sections may use in a frame whose budget is `budget_ms` (ms).
    pub fn invisible_ms(budget_ms: f64) -> f64 {
        budget_ms * INVISIBLE_SHARE
    }

    /// Whether the frame's out-of-view budget (`budget_ms`) is used up: the last group had nothing in view and the groups like it have taken
    /// `spent_ms`. The time spent on sections in view is not counted: out-of-view sections get a share of what is left, never before the
    /// ones in view (PT10-FOV-FIRST).
    pub fn invisible_spent_out(last_visible: bool, spent_ms: f64, budget_ms: f64) -> bool {
        !last_visible && spent_ms >= budget_ms
    }

    /// The smoothed frame length (ms) after a frame that took `dt_ms` (a long pause counts as 100 ms).
    pub fn smooth(prev_ms: f64, dt_ms: f64) -> f64 {
        0.8 * prev_ms + 0.2 * dt_ms.min(100.0)
    }

    /// The time out-of-view sections may use in this frame's fill (ms), None when no fill is running.
    pub fn invisible_budget() -> Option<f64> {
        ACTIVE.get().then(|| invisible_ms(budget_ms(FRAME.get().0)))
    }

    /// The `renderTimeLimit` of this frame: the vanilla one (None: no limit, one call), pushed to at least `now + budget_ms(frame length)`
    /// while a fill runs (`waiting` sections in the queue).
    pub fn deadline(vanilla: Option<Instant>, now: Instant, waiting: usize) -> Option<Instant> {
        let (mut frame_ms, last) = FRAME.get();
        if let Some(t) = last {
            frame_ms = smooth(frame_ms, base_of(now.saturating_duration_since(t).as_secs_f64() * 1000.0, SPENT.get()));
        }
        SPENT.set(0.0);
        FRAME.set((frame_ms, Some(now)));
        let mut active = ACTIVE.get();
        let d = deadline_with(&mut active, vanilla, now, waiting, budget_ms(frame_ms));
        ACTIVE.set(active);
        d
    }

    fn deadline_with(active: &mut bool, vanilla: Option<Instant>, now: Instant, waiting: usize, budget_ms: f64) -> Option<Instant> {
        if waiting == 0 {
            *active = false;
        } else if waiting > BACKLOG {
            *active = true;
        }
        if !*active {
            return vanilla;
        }
        let floor = now + Duration::from_secs_f64(budget_ms / 1000.0);
        Some(vanilla.map_or(floor, |v| v.max(floor)))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A frame loop in virtual time: `render_ms` of drawing per frame (the frame is at least `1000 / fps` ms), then the
        /// compile loop of `compile_dirty` (one call at least, more while the deadline has not passed) at `call_ms` a call.
        /// Returns the seconds until `n` sections are meshed and the longest frame in ms (after the first 30: the smoothed length starts at 16 ms).
        fn fill(n: usize, fps: f64, render_ms: f64, call_ms: f64, capped: bool) -> (f64, f64) {
            let t0 = Instant::now();
            let at = |ms: f64| t0 + Duration::from_secs_f64(ms / 1000.0);
            let (mut now, mut left, mut worst) = (0.0f64, n, 0.0f64);
            let min_frame = 1000.0 / fps;
            let mut last_render_end = 0.0f64;
            let mut active = false;
            let mut frame_ms = 16.0f64;
            let mut frames = 0;
            while left > 0 {
                frames += 1;
                let frame_start = now;
                now += render_ms;
                let vanilla = capped.then(|| at(last_render_end + 1000.0 / 120.0));
                let dl = deadline_with(&mut active, vanilla, at(now), left, budget_with(frame_ms, SHARE, MIN_BUDGET_MS, MAX_BUDGET_MS));
                let mesh_start = now;
                loop {
                    now += call_ms;
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                    let Some(d) = dl else { break };
                    if at(now) >= d {
                        break;
                    }
                }
                last_render_end = now;
                now = now.max(frame_start + min_frame);
                if frames > 30 {
                    worst = worst.max(now - frame_start);
                }
                frame_ms = smooth(frame_ms, base_of(now - frame_start, last_render_end - mesh_start));
            }
            (now / 1000.0, worst)
        }

        #[test]
        fn out_of_view_work_is_cut_by_its_own_time_only() {
            // a group with a section in view never ends the frame's meshing, whatever it took
            assert!(!invisible_spent_out(true, 50.0, 2.0));
            // groups without one end it once they have used their share, not before: the time spent on the sections in view is not theirs
            assert!(!invisible_spent_out(false, 1.9, 2.0));
            assert!(invisible_spent_out(false, 2.0, 2.0));
        }

        #[test]
        fn nothing_waiting_is_vanilla() {
            let now = Instant::now();
            let mut a = false;
            assert_eq!(deadline_with(&mut a, None, now, 0, 6.0), None);
            assert_eq!(deadline_with(&mut a, None, now, BACKLOG, 6.0), None);
            let v = now + Duration::from_millis(3);
            assert_eq!(deadline_with(&mut a, Some(v), now, 10, 6.0), Some(v));
        }

        #[test]
        fn a_fill_gets_the_budget_and_never_less_than_vanilla() {
            let now = Instant::now();
            let floor = now + Duration::from_millis(6);
            let mut a = false;
            assert_eq!(deadline_with(&mut a, None, now, 500, 6.0), Some(floor));
            assert_eq!(deadline_with(&mut a, Some(now - Duration::from_millis(40)), now, 500, 6.0), Some(floor), "a spent cap budget");
            let late = now + Duration::from_millis(8);
            assert_eq!(deadline_with(&mut a, Some(late), now, 500, 6.0), Some(late), "a cap with more left keeps it");
            assert_eq!(deadline_with(&mut a, None, now, 3, 6.0), Some(floor), "the tail of a fill keeps it");
            assert_eq!(deadline_with(&mut a, None, now, 0, 6.0), None, "an empty queue ends it");
            assert_eq!(deadline_with(&mut a, None, now, 3, 6.0), None);
            // a fast frame gets the small budget
            let b = |base: f64| budget_with(base, SHARE, MIN_BUDGET_MS, MAX_BUDGET_MS);
            assert_eq!(deadline_with(&mut a, None, now, 500, b(0.5)), Some(now + Duration::from_secs_f64(MIN_BUDGET_MS / 1000.0)));
        }

        /// Meshing time per second of wall time (ms/s) at `fps`, the meshing's own time not in the frame length (`base`).
        fn per_second(fps: f64, slow: bool) -> f64 {
            let base = 1000.0 / fps;
            let max = if slow { slow_max(base, MAX_BUDGET_MS) } else { MAX_BUDGET_MS };
            budget_with(base, SHARE, MIN_BUDGET_MS, max) * fps
        }

        #[test]
        fn slow_frames_mesh_the_same_share_per_second_as_fast_ones() {
            // 800 fps: 0.8 ms x 800 = 640 ms/s; the fixed 6 ms maximum gave 30 fps only 180 ms/s and 60 fps 360 ms/s
            assert!(per_second(800.0, true) > 600.0);
            assert!(per_second(30.0, false) < 200.0);
            assert!(per_second(30.0, true) > 390.0, "{}", per_second(30.0, true));
            assert!(per_second(60.0, true) > 390.0, "{}", per_second(60.0, true));
            // fast frames are unchanged, a slow one is bounded, a stall does not mean a long hitch
            assert_eq!(slow_max(10.0, MAX_BUDGET_MS), MAX_BUDGET_MS);
            assert_eq!(slow_max(1.2, MAX_BUDGET_MS), MAX_BUDGET_MS);
            assert_eq!(slow_max(1000.0, MAX_BUDGET_MS), SLOW_MAX_MS);
            assert!(budget_with(100.0, SHARE, MIN_BUDGET_MS, slow_max(100.0, MAX_BUDGET_MS)) <= SLOW_MAX_MS);
        }

        #[test]
        fn the_budget_follows_the_frame_between_its_bounds() {
            let b = |base: f64| budget_with(base, SHARE, MIN_BUDGET_MS, MAX_BUDGET_MS);
            assert_eq!(b(0.5), MIN_BUDGET_MS, "2000 fps");
            assert!((b(1.2) - 0.8).abs() < 1e-9, "800 fps: under a millisecond, not the 1.5 ms of before");
            assert_eq!(b(10.7), MAX_BUDGET_MS, "60 fps with 6 ms of meshing: the same 6 ms as before");
            assert_eq!(b(100.0), MAX_BUDGET_MS);
            assert!((b(4.8) - 3.2).abs() < 1e-9, "125 fps whose frame has 3.2 ms of meshing: the 3.2 ms it had before");
            assert!(invisible_ms(b(1.2)) < 0.3 && invisible_ms(MAX_BUDGET_MS) < 2.2);
            // the tunables: a share, a floor that wins over the share, a maximum under the floor is the floor
            assert_eq!(budget_with(10.0, 0.1, 0.5, 6.0), 1.0);
            assert_eq!(budget_with(1.0, 0.1, 0.5, 6.0), 0.5);
            assert_eq!(budget_with(100.0, 1.0, 2.0, 1.0), 2.0);
            // the meshing of a frame is left out of the length the budget follows (a fill does not feed its own budget)
            assert_eq!(base_of(2.0, 0.8), 1.2);
            assert_eq!(base_of(2.0, 5.0), 0.1, "a clock step never gives a zero or negative frame");
            // the smoothed length follows the frames and a pause does not run away
            let mut f = 16.0;
            for _ in 0..40 {
                f = smooth(f, 2.0);
            }
            assert!((f - 2.0).abs() < 0.05);
            assert!(smooth(2.0, 5000.0) <= 0.8 * 2.0 + 0.2 * 100.0 + 1e-9);
        }

        #[test]
        fn a_fill_takes_the_same_frames_at_any_frame_rate() {
            // (a fast PC: 1.2 ms of drawing, unlimited; the frames of the fill stay under 2.5 times that)
            let (t_fast_pc, w_fast_pc) = fill(6000, 5000.0, 1.2, 0.1, false);
            assert!(w_fast_pc <= 1.2 + 0.8 + 0.1 + 1e-6, "800 fps: frames of {w_fast_pc} ms");
            assert!(t_fast_pc < 9.0, "800 fps: {t_fast_pc} s");
            // 0.1 ms a call (a mesh made ahead): ~60 sections in a 6 ms budget; the frame rate only sets how long a frame is
            let n = 6000;
            let (t_slow, w_slow) = fill(n, 30.0, 27.0, 0.1, true);
            let (t_fast, w_fast) = fill(n, 200.0, 2.0, 0.1, true);
            let (t_unl, _) = fill(n, 1000.0, 2.0, 0.1, false);
            let t_old = n as f64 / 30.0; // one section a frame at 30 fps
            eprintln!("fill {n}: 30 fps {t_slow:.2} s (longest frame {w_slow:.1} ms), 200 fps {t_fast:.2} s ({w_fast:.1} ms), unlimited {t_unl:.2} s; old 30 fps {t_old:.0} s");
            assert!(t_slow < 4.0, "30 fps: {t_slow}");
            assert!(t_fast < 2.5, "200 fps: {t_fast}");
            assert!(t_unl < 2.5, "unlimited: {t_unl}");
            assert!(t_slow < 4.0 * t_fast + 0.5, "a slow frame rate is not far behind a fast one");
            assert!(w_slow < 33.5 && w_fast < 33.5, "frames stay under 33 ms: {w_slow} {w_fast}");
        }

        #[test]
        fn a_capped_60_fps_fill_finishes() {
            // vanilla's 8.3 ms budget is spent by a 16 ms frame: one call a frame; now the 6 ms budget
            let (t60, _) = fill(3000, 60.0, 10.0, 0.1, true);
            assert!(t60 < 3.0, "{t60}");
        }

        #[test]
        fn a_small_queue_is_one_call_a_frame() {
            let (t, _) = fill(BACKLOG, 30.0, 27.0, 0.1, false);
            assert!(t > 1.5, "{t}");
        }
    }
}

/// The performance layer's meshing scheduler (PERF.md, round 3): how many `compileChunks` calls `compile_dirty` merges
/// into one parallel group. It tracks the measured wall time per call (an exponential average over groups, kept across
/// frames) and picks the group so that its predicted wall time fits what is left of the frame's budget. Idle cores make
/// calls cheap and the group grows to the number of workers; a busy machine makes them dear and the group shrinks to one
/// call, so a frame never overshoots the budget by a whole `workers`-call group. Which sections are picked, and in
/// which order, does not depend on it (`take_next` reads the dirty list, the visibility and the distances only).
mod mesh_sched {
    use std::cell::Cell;

    thread_local! {
        /// Average wall milliseconds per merged call; 0 = not measured yet.
        static MS_PER_CALL: Cell<f64> = const { Cell::new(0.0) };
    }

    pub fn group_for(remaining_ms: f64, max_group: usize) -> usize {
        if max_group <= 1 {
            return 1;
        }
        // `MC_MESH_SCHED=fixed`: round 2's fixed group of `workers` calls (for A/B runs)
        static FIXED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *FIXED.get_or_init(|| std::env::var("MC_MESH_SCHED").is_ok_and(|v| v == "fixed")) {
            return max_group;
        }
        let per = MS_PER_CALL.get();
        if per <= 0.0 {
            return 1;
        }
        ((remaining_ms / per).floor().max(0.0) as usize).clamp(1, max_group)
    }

    pub fn observe(calls: usize, wall_ms: f64) {
        let per = wall_ms / calls.max(1) as f64;
        let old = MS_PER_CALL.get();
        MS_PER_CALL.set(if old <= 0.0 { per } else { 0.6 * old + 0.4 * per });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn group_follows_the_measured_cost() {
            assert_eq!(group_for(12.0, 8), 1, "nothing measured yet");
            assert_eq!(group_for(12.0, 1), 1);
            observe(2, 1.0); // 0.5 ms a call
            assert_eq!(group_for(12.0, 8), 8, "cheap calls: the full group");
            assert_eq!(group_for(2.0, 8), 4);
            assert_eq!(group_for(-3.0, 8), 1, "over budget: still one call");
            for _ in 0..30 {
                observe(1, 9.0); // a busy machine
            }
            assert_eq!(group_for(12.0, 8), 1, "dear calls: a single call");
            assert_eq!(group_for(40.0, 8), 4);
            MS_PER_CALL.set(0.0);
        }
    }
}

/// The block the crosshair is on.
#[derive(Clone, Copy)]
struct Hit {
    x: i32,
    y: i32,
    z: i32,
    face: usize,
    /// Where on the face the block was hit (0..1): slabs and stairs go by the clicked height.
    fx: f32,
    fy: f32,
    fz: f32,
}

pub struct Game {
    /// The profile's name (`--username`): the body's name, which decides the skin and cape it wears.
    local_name: String,
    renderer: WorldRenderer,
    atlas: Arc<Atlas>,
    /// `TextureAtlas.animatedSprites` with their `activeFrame` / `frameTicks`; a scene that pins the frames switches it off.
    atlas_anim: crate::atlas::AtlasAnimator,
    /// SOD-8 (`anim_lazy`): the lazy sprite uploads are set up for this game (the hub and the context follow `anim_lazy::enabled`).
    lazy_anim: bool,
    /// SOD-8: the animated sprites the frame's block particles sample (`anim_lazy`'s bits).
    particle_sprites: u64,
    /// The animation differential drives the block atlas's ticks (`start_live_animation`): the game's own tick leaves them alone.
    anim_driven: bool,
    anim_pinned: bool,
    /// The scene's animation tick, handed to the context's held / inventory block sprites at the next world render.
    pin_block_anim: Option<i32>,
    /// A scene's pinned book animation was made.
    tables_pinned: bool,
    /// `options.ambientOcclusion` as the chunks are compiled.
    ao: i32,
    colors: Arc<Colormaps>,
    fancy: bool,
    /// `options.advancedOpengl` as the renderer was last reloaded (`GameOptions.set` reloads the world renderer).
    advanced_opengl: bool,
    /// `lastWalkDistance` of the body (`Entity.baseTick` copies `walkDistance` at the start of each tick).
    last_walk_distance: f32,
    world: Option<Box<World>>,
    /// The chunks of a world that is only viewed (a scene, D155): what the sky and light lookups read then.
    view_chunks: mc_core::pos_hash::ChunkMap<mc_core::chunk::Chunk>,
    /// WG-D6: the vertical bounds of a viewed world (its chunks'; a live world carries its own): vanilla `0..256` unless the chunks have bands.
    view_bounds: mc_core::worldgen_ext::WorldBounds,
    /// The saved sky state of a viewed world (a live world carries its own).
    sky: crate::sky::SkyEnv,
    /// WG-E2: the sky of the band biome the camera is in, faded (see `update_band_sky`); None in every world without band biomes.
    band_sky: Option<crate::sky::BandSky>,
    /// `GameRenderer.lightmapTexture` and its pixels (`updateLightMap` each frame).
    lightmap: render_gl::LightMapTexture,
    /// `WorldRenderer`'s sky lists (sky planes, stars) and cloud drawing.
    sky_renderer: crate::sky_render::SkyRenderer,
    /// `GameRenderer.fogRed / fogGreen / fogBlue` of this frame.
    fog: [f32; 3],
    /// The fog `setup_fog` last set (what the native terrain reads, there being no GL state to read back).
    fog_state: Cell<crate::terrain_sink::FogState>,
    /// The end of the sky's own fog this frame (`setupFog(-1)`, 0.8 of the render distance); None when `renderSky` is not called (LOWEND-FOG's exact culling).
    sky_fog_end: Cell<Option<f32>>,
    /// ATM-3 (not vanilla): the render-distance fog end of the last frame before the atmosphere's shortening (the Simple tier's colour share is
    /// measured against it; `sky_env` runs before `setup_fog`).
    atmos_base_far: Cell<Option<f32>>,
    /// ATM-3: the partial tick of the frame's `sky_env` (the fog tier is interpolated between two client ticks).
    atmos_partial: Cell<f32>,
    /// ATM-4: the Vulkan renderer holds a Full-tier haze block now (so the next frame that has none clears it, and a game that never uses the tier never calls it).
    atmos_sent: Cell<bool>,
    /// ATM-7: the last frame had a light (sun or moon) in view for the light shafts, so this frame's world goes through the world target for them.
    shafts_seen: Cell<bool>,
    /// DEEP-FOG-EDGE: the share of the render-distance fog's distance the void clamp of a Deep world leaves, as the last frame eased it, and when.
    void_fog_ease: Cell<Option<(f32, std::time::Instant)>>,
    /// `GameRenderer.fogBrightness` / `lastFogBrightness` (smoothed per tick towards the camera cell's brightness).
    fog_brightness: f32,
    last_fog_brightness: f32,
    /// `GameRenderer.skyDarkness` / `lastSkyDarkness`: the sky darkens while a wither fights (`BossBar.modifiesSkyColor`).
    sky_darkness: f32,
    last_sky_darkness: f32,
    /// `WorldRenderer.ticks` (the clouds drift with it; a scene pins it to its `anim`).
    render_ticks: i32,
    /// The camera: the body's eye position (its `y`), and the previous tick's for interpolation.
    pos: (f64, f64, f64),
    prev: (f64, f64, f64),
    /// The walking player body and the client's input state around it (made when the world is first ticked).
    body: Option<Box<PlayerEntity>>,
    walk: WalkClient,
    pub yaw: f32,
    pub pitch: f32,
    /// Ticks since the world was entered (the controls tip fades out).
    age: i32,
    pub debug: bool,
    /// The inventory, the selected slot, the game mode and `GameGui`'s tick state.
    pub player: SharedPlayer,
    /// `GameGui.vignetteBrightness`.
    vignette_brightness: Cell<f32>,
    /// HUD-FADE: the idle timers of the hotbar, the status bars and the crosshair (`hud_fade.rs`).
    hud_fade: RefCell<crate::hud_fade::Fade>,
    /// C10 (`hud_cache.rs`): the recorded command streams of the HUD's segments.
    hud_cache: RefCell<crate::hud_cache::Cache>,
    /// `options.hideGui` (a scene capture): no HUD, no block outline.
    pub hide_gui: bool,
    /// `options.perspective` (F5): 0 first person, 1 behind the player, 2 in front of it (D214).
    pub perspective: i32,
    /// ORBIT-CAM (not vanilla): the orbit view while it is on (`game/orbit.rs`), the perspective it replaced, the dimension it started in and the
    /// clock of its frames.
    orbit: Option<crate::orbit_cam::Orbit>,
    orbit_saved_perspective: i32,
    orbit_dimension: i32,
    orbit_clock: Option<std::time::Instant>,
    /// RAGDOLL (not vanilla): the bodies that went limp (the own player's, `game/limp.rs`) and the perspective the collapse replaced.
    ragdoll: crate::ragdoll::Bodies,
    ragdoll_perspective: Option<i32>,
    /// RAGDOLL V2: a movement key was held last tick (a new press while limp asks for the get-up).
    ragdoll_moves_down: bool,
    /// `Camera.x / y / z` of a third person view (the camera's offset from the eye), as the last frame's setup left it.
    camera_offset: Cell<(f64, f64, f64)>,
    /// A viewed scene's chunks as a world, for the third person camera's rays (made when first needed).
    scene_rays: Option<Box<World>>,
    /// The entities of a viewed scene (D170): frozen, drawn by `render_entities`.
    scene_entities: Vec<mc_core::entity::Entity>,
    /// A scene with the GUI displayed for the entities' name tags only (`Minecraft.isDisplayGui()`; the HUD stays off).
    pub scene_name_tags: bool,
    /// A scene with the block outline drawn (`outline=x:y:z`, D209; the HUD stays off).
    pub scene_outline: bool,
    /// The light level overlay's cells and geometry (EXT-LIGHTOV; empty while it is off).
    light_overlay: crate::light_overlay::State,
    /// F3 + G of the modern debug screen (`bp_modern_f3`): the chunk borders are drawn.
    pub chunk_borders: bool,
    /// A modern F3 shortcut was used since F3 went down (the F3 press that began it does not show or hide the screen then).
    pub f3_combo: bool,
    /// A scene's `crack=x:y:z:stage` (`WorldRenderer.updateBlockMiningProgress` made by the scene, not by mining).
    pub scene_crack: Option<((i32, i32, i32), i32)>,
    /// A scene with the HUD drawn (`hotbar=...`, D209).
    pub scene_hud: bool,
    /// `vignette=` (A2b): the vignette's brightness starts every frame at 0 (SceneShot pins `GameGui.vignetteBrightness` the same way).
    pub scene_vignette_pin: bool,
    /// `hudstate=` of a scene (GUI-AUDIT): what the HUD shows of the survival player.
    scene_hud_state: Option<crate::hud_scene::SceneHud>,
    /// `scoreboard=` of a scene (GUI-AUDIT): the scoreboard of the viewed world.
    scene_scoreboard: Option<std::rc::Rc<std::cell::RefCell<mc_core::scoreboard::Scoreboard>>>,
    /// `plist=<max>;<name>:<ping>;...` of a scene (GUI-AUDIT): the player list with its key held.
    scene_list: Option<(i32, Vec<(String, i32)>)>,
    /// `GameRenderer.lightMapDirty` (set by each tick), the pixels it last computed with the options' gamma and the dimension they
    /// were for, and the torch flicker (`lightMapFlicker`, `lightMapFlickerTotal`, and the second pair `updateLightMap` never reads).
    lightmap_dirty: bool,
    lightmap_pixels: [u32; 256],
    lightmap_key: (u32, i32),
    flicker: [f32; 4],
    /// `Math.random()`.
    math_random: mc_jvm::JavaRandom,
    /// A hand scene (`hand=`): the stack in the hand and the arm's swing progress, pinned (D176).
    scene_hand: Option<crate::worlds::SceneHand>,
    /// A `sim=` scene's player after its live ticks (the body the third person view draws).
    scene_body: Option<Box<mc_core::entity::PlayerEntity>>,
    /// Where that player was before its last live tick (the camera is drawn between this and `scene_body`'s place).
    scene_prev: Option<(f64, f64, f64)>,
    /// A `ride=` scene: the id of the entity the camera's player rides, and (`horsejump=`) the pinned charge of the jump bar.
    scene_ride: Option<u64>,
    scene_jump: f32,
    /// A scene's pinned FOV multiplier (the oracle scenes' camera flies: 1.1); None in play, where `Ctx::movement_fov` (the renderer's
    /// `lastFov` / `movementFovMultiplier`, ticked by `tick_fov`) is read.
    pub fov_pin: Option<f32>,
    /// The thrower of the GUI's drops when the body does not exist yet, and the client's own Random (`ClientNetworkHandler.random`:
    /// the pitch of the pickup sound).
    drop_random: mc_jvm::JavaRandom,
    /// `EntityPickupParticle`s in flight (D207).
    pickups: Vec<crate::pickup_fx::PickupFx>,
    /// No screen was open at the last tick (`KeyBinding.pressed` is cleared while one is): the player list may show.
    list_playing: bool,
    target: Option<Hit>,
    /// `crosshairTarget` as the tick began (`gameRenderer.pick(1.0F)` at the start of `Minecraft.tick`): what the held left button works on, whatever a click of
    /// the same tick has broken since.
    tick_pick: Option<Hit>,
    /// The dirty render chunks and their order of compiling (`WorldRenderer.dirtyChunks`, D181).
    mesh: MeshQueue,
    /// CLIENT-PERF-6 A: the inputs of the last culls (`cull_memo`).
    cull_memo: crate::cull_memo::CullMemo,
    /// The performance layer: meshes made ahead on workers, used where they equal the inline mesh (`mesh_ahead.rs`).
    #[cfg(feature = "perf-layer")]
    mesh_ahead: Option<crate::mesh_ahead::MeshAhead>,
    /// PERF-STREAM: picks waiting for their mesh worker instead of being meshed on the frame thread (`mesh_defer.rs`).
    #[cfg(feature = "perf-layer")]
    deferred: crate::mesh_defer::Deferred,
    /// `mesh_inline_cap`: the time this frame's `compile_dirty` has spent meshing waiting sections on this thread.
    inline_spent: std::time::Duration,
    /// `MC_SANDBOX_PLAY=torch`: the hash of the mesh each section got last, and a snapshot of them (None: not recording).
    mesh_hashes: Option<MeshHashes>,
    /// The sneak key was down at the last tick (a sneaking click with an item in hand does not use the block).
    sneaking: bool,
    /// EXT-ZOOM (not vanilla): the zoom key is held and no screen is open (`set_zoom`, from the frame): the world's FOV is a quarter.
    zoom: crate::zoom::ZoomState,
    /// EXT-ZOOM2: when `set_zoom` last ran (the glide's real-time step).
    zoom_clock: Option<std::time::Instant>,
    /// F8, the cinematic camera (`GameRenderer`'s mouse smoothing).
    smooth: crate::smooth_camera::SmoothCamera,
    /// A container menu was opened by the last click: the client opens its screen.
    screen_request: bool,
    /// The last use was a book (`openEditBookScreen`): `screen_request` is the book's screen, not a container's.
    book_request: bool,
    /// `handleOpenSignEditor` (133): the editor the screens should open, and the sign sessions being edited (see `game/sign.rs`).
    sign_request: Option<sign::SignOpen>,
    sign_sessions: Vec<crate::sign_screen::Shared>,
    /// The F3 counts of the last frame (`WorldRenderer` / `renderEntities`, `debug_info`).
    render_counts: crate::debug_info::RenderCounts,
    /// `Minecraft.useKeyCooldown`: holding the right button uses again every fourth tick.
    use_key_cooldown: i32,
    /// `Minecraft.attackCooldown`: 10 after a left click that hit nothing (survival); while it runs the left button neither clicks nor digs. The
    /// button not being held resets it every tick.
    attack_cooldown: i32,
    /// The game is on a server's world (an integrated one too): the pick is the world's ray trace.
    server_world: bool,
    /// `ItemInHandRenderer`: the stack shown in the hand and the equip animation.
    hand: crate::map_render::HandState,
    /// The camera's angles at the start of the tick (`prevYaw`, `prevPitch`) and `InputClientPlayerEntity.easedYaw / easedPitch` with
    /// their last values: the hand lags behind the head.
    last_yaw: f32,
    last_pitch: f32,
    eased_yaw: f32,
    eased_pitch: f32,
    last_eased_yaw: f32,
    last_eased_pitch: f32,
    /// `options.viewDistance` as of the last tick (a new world's renderer needs it), as a window key (`GameOptions::window_key`: with a
    /// custom render distance of the Vulkan renderer, VK-RD, the one the window was last made for).
    view_distance: i32,
    /// VK-RD: a window key the render distance slider moved to and for how many ticks it has stayed (`tick`).
    rd_pending: (i32, u32),
    /// P19-9: the ticks a lower render distance has been held back for the distant terrain to load under the columns it gives up.
    rd_hold_ticks: u32,
    /// RD80-1: what `prune_render_window` last ran at (the world's removed chunks, the renderer's window epoch) and how many looks have skipped since.
    prune_at: Option<(u64, u64)>,
    prune_skipped: u32,
    /// LIVE-GFX: the `gfx_options` generations of `client_relight` and `slab_shading_fix` this game has applied (`reload_renderers` builds the
    /// sections again when one moved), and the mip levels and anisotropy the native terrain's atlas has (`apply_mip_options`).
    live_gen: (u64, u64),
    /// CULL-FACES: the `face_cull::generation` this game has meshed with (`reload_renderers` meshes every section again when the switch changed).
    face_gen: u64,
    /// LOWEND-1: the `leaf_cull::generation` this game has meshed with (`reload_renderers` meshes every section again when the depth changed).
    leaf_gen: u64,
    /// `mc_core::bp_ext::render::generation()` as the sections were last meshed under.
    bp_render_gen: u32,
    /// GFXFIX-2: the `biome_blend::generation` this game has meshed with.
    blend_gen: u64,
    /// SOD-5: the `vk_backend::vertex_palette_generation` this game has meshed with (the terrain drops its sections when the vertex form changes).
    palette_gen: u64,
    /// SOD-10: the `vk_backend::solid_split_generation` this game has meshed with (the solid quads are in their own buckets from the change on).
    solid_gen: u64,
    mip_applied: (u8, u8),
    /// LIVE-GFX: which backend paths this game follows (`follow_backend_paths`): the world renders through the native terrain; the sky was
    /// compiled for `sky_path=native`.
    terrain_native: bool,
    sky_native: bool,
    /// VK-RD: the radius, in chunks, a server (not the integrated one) is seen to send round the player (`update_served_radius`; the highest seen on this
    /// connection); the fog of a custom render distance on that server ends there (P8-5).
    served_radius: i32,
    /// LOD (L2, `lod_client`): where a single-player world lives (None on a server), the ingest into the distant-terrain cache while the setting is on, and
    /// the tick count that paces its settings check.
    pub lod_site: Option<crate::lod_client::LodSite>,
    lod: Option<crate::lod_client::LodClient>,
    /// SESSION-AUDIT 1115: the cache of the next LOD client being opened on a thread of its own (the game thread never waits for it).
    lod_opening: Option<crate::lod_client::LodOpening>,
    /// The client-built cache of this connection was started empty already (later LOD clients of the connection keep it).
    lod_wiped: bool,
    lod_age: u32,
    /// LOD-SERVER-CACHE: on a server (not single player) the game folder and the server's cache key, the capabilities its `MCRS|Lod` Hello was answered
    /// with, and when and for which distance the Hello went out.
    pub lod_server: Option<(std::path::PathBuf, String)>,
    lod_caps: Option<crate::lod_remote::Caps>,
    lod_hello: Option<(std::time::Instant, u32)>,
    /// L4 (`MCRS|Gen`): the newest generator message of the server (its number and bytes), offered to every LOD client this connection opens.
    lod_gen: Option<(u64, std::sync::Arc<Vec<u8>>)>,
    /// Wall nanoseconds the frame thread spent in the LOD tick, and the ticks (the measurements of LOD-SERVER-CACHE).
    lod_ns: u64,
    lod_ticks: u64,
    /// `GameRenderer.lastWorldRenderTime`: when the last frame's world render ended (the next frame's chunk compile limit).
    last_world_render: Option<std::time::Instant>,
    /// TAAU (AA-2): the hand of the frame, drawn after the world at the window's size instead of into the jittered world target: the hand FOV, the
    /// far plane and the partial tick (`render_deferred_hand`).
    deferred_hand: Option<(f32, f32, f32)>,
    /// The game is on a server (D179): the connection and its state; the world is then the chunks the server sent.
    remote: Option<Box<remote::RemoteGame>>,
    /// `DownloadingTerrainScreen` is the open screen (set by the app before each tick): while the game is paused its `tick` is the
    /// one thing that still runs, the network handler's.
    pub downloading_screen: bool,
    /// The client's particles (`ParticleManager`, D178): the layers, the block displays and the events' particles.
    particles: crate::particles::ParticleManager,
    /// ATM-2 (not vanilla): the biome atmosphere's per-game state (idle unless `biome_atmosphere` is on and a pack brought profiles).
    atmos: crate::atmos_client::AtmosClient,
}

/// `Minecraft.runTick`: a left click runs `handleMouseClick(0)` only when the player is not using an item (`hasItemInUse`).
fn attack_click_runs(item_in_use: bool) -> bool {
    !item_in_use
}

#[cfg(test)]
mod attack_click_tests {
    use super::attack_click_runs;

    #[test]
    fn eating_or_drinking_drops_the_left_click() {
        assert!(attack_click_runs(false), "nothing in use: the click runs");
        assert!(!attack_click_runs(true), "an item in use: no swing, attack or mining start");
    }
}

/// `getHealth()` and `getMaxHealth()` of a living entity (None for the others: carts, boats).
/// HUD-FADE: the state a translucent GUI part is drawn under - blending on with the usual function, no alpha test (it would cut the part off at
/// an alpha of 0.1 - the fade should go all the way to zero).
fn translucent_state() {
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Disable(gl::ALPHA_TEST);
    }
}

/// HUD-FADE: [`translucent_state`] with the current colour's alpha set, for the textured quads and the text that follow.
fn translucent_gui(alpha: f32) {
    translucent_state();
    unsafe { gl::Color4f(1.0, 1.0, 1.0, alpha) };
}

/// HUD-FADE: back to the opaque GUI state of the HUD ([`translucent_gui`] undone).
fn opaque_gui() {
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::ALPHA_TEST);
        gl::Disable(gl::BLEND);
    }
}

/// What `Game::hud_keys` reads of the frame's HUD.
struct HudInputs<'a> {
    width: i32,
    height: i32,
    ticks: i32,
    selected: i32,
    survival: bool,
    armor: i32,
    bars: Bars,
    alphas: [f32; 3],
    no_bars: bool,
    no_crosshair: bool,
    hotbar: &'a [Option<ItemStack>; 9],
    pops: [i32; 9],
    partial: f32,
    boss: Option<f32>,
    hardcore: bool,
}

fn living_health(e: &Entity) -> Option<(f32, f32)> {
    match e {
        Entity::PathMob(m) => Some((m.living.health, m.living.max_health)),
        Entity::Bat(b) => Some((b.living.health, b.living.max_health)),
        Entity::Player(p) => Some((p.living.health, p.living.max_health)),
        _ => None,
    }
}

/// The sandbox's inventory and the body's trade places (and the selected slot goes to the body): done before and after
/// whatever acts on the body, so it acts on the inventory the player sees.
fn swap_inventory(player: &SharedPlayer, b: &mut PlayerEntity) {
    let mut p = player.borrow_mut();
    std::mem::swap(&mut p.inv, &mut b.inventory);
    b.selected_slot = p.selected as i32;
}

/// The message of a caught panic.
type MeshHashes = (mc_core::pos_hash::PosMap<(i32, i32, i32), u64>, mc_core::pos_hash::PosMap<(i32, i32, i32), u64>);

/// A checksum of a compiled section's vertex data (0: nothing drawn), for the scripted re-mesh checks.
fn mesh_hash(m: Option<&render_world::CompiledChunk>) -> u64 {
    use std::hash::{Hash, Hasher};
    let Some(m) = m else { return 0 };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for l in &m.layers {
        match l {
            Some(b) => {
                1u8.hash(&mut h);
                b.vertex_count.hash(&mut h);
                b.data.hash(&mut h);
            }
            None => 0u8.hash(&mut h),
        }
    }
    h.finish()
}

/// `RenderChunk.compile`'s `world.getBlockEntity(x, y, z)` for the blocks of a section that have a block entity (y, z, x order).
fn create_block_entities(w: &mut World, key: (i32, i32, i32)) {
    let (cx, sy, cz) = key;
    for y in sy * 16..sy * 16 + 16 {
        for z in cz * 16..cz * 16 + 16 {
            for x in cx * 16..cx * 16 + 16 {
                let id = w.get_block(x, y, z);
                if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
                    let _ = w.get_block_entity(x, y, z);
                }
            }
        }
    }
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    let s = if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown failure".to_string()
    };
    s.chars().take(160).collect()
}

/// `WorldRenderer.renderEntities`: `culler.isVisible(entity.shape)` for the camera's own entity (drawn only when it sleeps), against the
/// frustum of the GL matrices as they stand (the camera's), with the camera at `cam`.
/// `GameRenderer.transformCamera`: `lastX + (x - lastX) * tickDelta` for each axis (the frame's eye, between the last two ticks; a `float`
/// partial tick widens to a `double`). This is the whole of the first-person camera's smoothing, the crouch's included.
fn lerp_camera(prev: (f64, f64, f64), pos: (f64, f64, f64), partial: f32) -> (f64, f64, f64) {
    let p = partial as f64;
    (prev.0 + (pos.0 - prev.0) * p, prev.1 + (pos.1 - prev.1) * p, prev.2 + (pos.2 - prev.2) * p)
}

/// `MC_TRACE_CAM=1`: every frame prints the tick, the partial tick and the camera's eye height (the live crouch curve).
fn trace_cam() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_TRACE_CAM").is_some())
}

/// `MC_TRACE_P86=1` (P8-6 harness): one `[p86]` line per tick of a server game with the body, the column of blocks and the held stack
/// (compared with the original client's `SIM` lines by `tools/scripts/check_p8_6_inside.py`).
fn trace_p86() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_TRACE_P86").is_some())
}

/// Milliseconds since the first call (the trace's clock).
fn trace_ms() -> u128 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis()
}

fn camera_entity_in_frustum(b: &mc_core::entity::EntityBase, cam: (f64, f64, f64)) -> bool {
    let s = &b.shape;
    Frustum::from_gl().is_visible(cam, [s.min_x, s.min_y, s.min_z], [s.max_x, s.max_y, s.max_z])
}

impl Game {
    pub fn new(ctx: &mut Ctx, w: LoadedWorld) -> Self {
        // (MAP-TEX: a new game has no maps: the textures and stamps of the last one go)
        crate::map_render::reset();
        let atlas = w.atlas.expect("the world is loaded with its atlas");
        let mut renderer = match crate::vk_backend::terrain_sink() {
            Some(sink) => WorldRenderer::with_sink(&atlas, 0, ctx.options.window_key(), &w.meshes, sink),
            None => WorldRenderer::new(&atlas, 0, ctx.options.window_key(), &w.meshes),
        };
        renderer.reset_atlas_first_frames(&atlas);
        let atlas_anim = crate::atlas::AtlasAnimator::new(&atlas);
        let pos = (w.camera.0, w.camera.1, w.camera.2);
        let mut world = w.world.map(|s| s.0);
        // (a viewed scene has no world)
        if let Some(wd) = world.as_mut() {
            // (the client relight's light of a world that is already there: a scene's; a game on a server starts empty)
            crate::client_light::ensure_loaded(wd.chunk_map(), wd.has_sky_light);
            wd.dirty.clear();
            wd.light_dirty.clear();
            wd.track_dirty = true;
        }
        let colors = w.colors.unwrap_or_else(|| Arc::new(Colormaps::load(&mut ctx.res)));
        // a live world starts with every render chunk dirty (`WorldRenderer.setWorld` -> `reload()`): the sections are
        // compiled frame by frame as vanilla's are (`world_load` meshes everything up front only for a viewed world)
        let mut mesh = MeshQueue::new(render_world::chunk_count(ctx.options.window_key()));
        // WG-D6: the sections of a column follow the world's bounds (vanilla: 0..16)
        let view_bounds = w.chunks.values().next().map_or(mc_core::worldgen_ext::WorldBounds::VANILLA, |c| c.bounds());
        let bounds = world.as_ref().map_or(view_bounds, |wd| wd.bounds());
        mesh.set_span(bounds.min_section(), bounds.section_count());
        renderer.set_section_range(bounds.min_section(), bounds.section_count());
        if let Some(wd) = world.as_ref() {
            for &(x, z) in wd.chunk_map().keys() {
                for sy in bounds.min_section()..bounds.max_section() {
                    mesh.mark_section((x, sy, z));
                }
            }
        }
        Self {
            local_name: ctx.local.name.clone(),
            renderer,
            atlas,
            atlas_anim,
            lazy_anim: false,
            particle_sprites: 0,
            anim_driven: false,
            anim_pinned: false,
            pin_block_anim: None,
            tables_pinned: false,
            ao: w.ao,
            colors,
            fancy: w.fancy,
            advanced_opengl: ctx.options.advanced_opengl,
            last_walk_distance: 0.0,
            world,
            view_chunks: w.chunks,
            view_bounds,
            sky: w.sky,
            band_sky: None,
            lightmap: render_gl::LightMapTexture::new(),
            sky_renderer: crate::sky_render::SkyRenderer::new(),
            fog: [0.0; 3],
            sky_fog_end: Cell::new(None),
            atmos_base_far: Cell::new(None),
            atmos_partial: Cell::new(1.0),
            atmos_sent: Cell::new(false),
            shafts_seen: Cell::new(false),
            void_fog_ease: Cell::new(None),
            fog_state: Cell::new(crate::terrain_sink::FogState { kind: crate::terrain_sink::FogKind::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false }),
            fog_brightness: 0.0,
            last_fog_brightness: 0.0,
            sky_darkness: 0.0,
            last_sky_darkness: 0.0,
            render_ticks: 0,
            pos,
            prev: pos,
            body: None,
            walk: WalkClient::default(),
            yaw: w.camera.3,
            pitch: w.camera.4,
            age: 0,
            debug: false,
            player: Rc::new(RefCell::new(SandboxPlayer::new())),
            vignette_brightness: Cell::new(1.0),
            hud_fade: RefCell::new(crate::hud_fade::Fade::default()),
            hud_cache: RefCell::new(crate::hud_cache::Cache::default()),
            hide_gui: false,
            perspective: 0,
            camera_offset: Cell::new((0.0, 0.0, 0.0)),
            scene_rays: None,
            scene_entities: Vec::new(),
            scene_name_tags: false,
            scene_outline: false,
            light_overlay: Default::default(),
            chunk_borders: false,
            f3_combo: false,
            scene_crack: None,
            scene_hud: false,
            scene_vignette_pin: false,
            scene_hud_state: None,
            scene_scoreboard: None,
            scene_list: None,
            lightmap_dirty: true,
            lightmap_pixels: [0; 256],
            lightmap_key: (0, 0),
            flicker: [0.0; 4],
            math_random: mc_jvm::JavaRandom::new(crate::clock_seed()),
            fov_pin: None,
            scene_hand: None,
            scene_body: None,
            scene_prev: None,
            scene_ride: None,
            scene_jump: 0.0,
            drop_random: mc_jvm::JavaRandom::new(crate::clock_seed()),
            pickups: Vec::new(),
            list_playing: false,
            target: None,
            tick_pick: None,
            mesh,
            cull_memo: Default::default(),
            #[cfg(feature = "perf-layer")]
            mesh_ahead: None,
            #[cfg(feature = "perf-layer")]
            deferred: Default::default(),
            inline_spent: std::time::Duration::ZERO,
            mesh_hashes: None,
            sneaking: false,
            zoom: crate::zoom::ZoomState::default(),
            zoom_clock: None,
            smooth: Default::default(),
            orbit: None,
            orbit_saved_perspective: 0,
            orbit_dimension: 0,
            orbit_clock: None,
            ragdoll: Default::default(),
            ragdoll_perspective: None,
            ragdoll_moves_down: false,
            screen_request: false,
            book_request: false,
            sign_request: None,
            sign_sessions: Vec::new(),
            render_counts: Default::default(),
            use_key_cooldown: 0,
            attack_cooldown: 0,
            server_world: false,
            hand: Default::default(),
            last_yaw: 0.0,
            last_pitch: 0.0,
            eased_yaw: 0.0,
            eased_pitch: 0.0,
            last_eased_yaw: 0.0,
            last_eased_pitch: 0.0,
            view_distance: ctx.options.window_key(),
            rd_pending: (0, 0),
            rd_hold_ticks: 0,
            prune_at: None,
            prune_skipped: 0,
            live_gen: (crate::gfx_options::relight_generation(), crate::gfx_options::slab_generation()),
            leaf_gen: crate::leaf_cull::generation(),
            face_gen: crate::face_cull::generation(),
            bp_render_gen: mc_core::bp_ext::render::generation(),
            blend_gen: crate::biome_blend::generation(),
            palette_gen: crate::vk_backend::vertex_palette_generation(),
            solid_gen: crate::vk_backend::solid_split_generation(),
            mip_applied: crate::vk_backend::terrain_filter_key(),
            terrain_native: crate::vk_backend::terrain_active(),
            sky_native: crate::vk_backend::sky_native(),
            served_radius: {
                crate::rd_state::set_served_radius(0);
                0
            },
            lod_site: None,
            lod: None,
            lod_opening: None,
            lod_wiped: false,
            lod_age: 0,
            lod_server: None,
            lod_caps: None,
            lod_hello: None,
            lod_gen: None,
            lod_ns: 0,
            lod_ticks: 0,
            particles: crate::particles::ParticleManager::new(crate::clock_seed()),
            atmos: crate::atmos_client::AtmosClient::default(),
            last_world_render: None,
            deferred_hand: None,
            remote: None,
            downloading_screen: false,
        }
    }

    /// A scene capture pins the camera every frame (the eye position, yaw, pitch and the previous tick's, which the frame lerps by the partial tick).
    pub fn pin_camera(&mut self, cam: (f64, f64, f64, f32, f32), last: (f64, f64, f64, f32, f32)) {
        // (a `sim=` scene's camera is where its live ticks left the player: `run_scene_sim`; the viewed game's own ticks would make the last
        // place this one)
        if let Some((b, prev)) = self.scene_body.as_deref().zip(self.scene_prev) {
            self.pos = (b.base.x, b.base.y, b.base.z);
            self.prev = prev;
            return;
        }
        self.pos = (cam.0, cam.1, cam.2);
        self.prev = (last.0, last.1, last.2);
        self.yaw = cam.3;
        self.pitch = cam.4;
        self.last_yaw = last.3;
        self.last_pitch = last.4;
    }

    /// The first person hand of a viewed scene (`hand=<id>[:<damage>]`, `swing=<progress>`): what the original shows once its equip
    /// animation is over - the hand fully up, the head's eased angles caught up with its own.
    /// The particles of a viewed scene (D178): made at once from the viewed chunks, as constructed; a viewed world never
    /// ticks, so they stay as they are (the original's scene restores every field after each tick).
    pub fn set_scene_particles(&mut self, p: Option<Box<crate::particles::scene::SceneParticles>>) {
        let Some(sp) = p else { return };
        let mut w = World::new(true);
        for c in self.view_chunks.values() {
            w.insert_chunk(c.clone());
        }
        self.particles.make_scene(&mut w, &self.colors, self.pos, &sp, &|id, meta| Self::bounds_of(id, meta));
    }

    /// `outline=x:y:z` (D209): the block outline of the block the camera looks at is drawn (the HUD stays off).
    pub fn set_scene_outline(&mut self, on: bool) {
        self.scene_outline = on;
        if on {
            self.target = self.raycast();
        }
    }

    /// `outlinedump=` (D209): the selection box of every block of the capture's `outline.txt` ("x y z id meta" and the original's
    /// six doubles as hex) against ours. Prints one line per difference and a summary; the process exits with 3 on a difference.
    pub fn check_outline_dump(&self, dump: &str) {
        let (mut n, mut bad) = (0, 0);
        for line in dump.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() != 11 {
                continue;
            }
            let (x, y, z, id, meta): (i32, i32, i32, i32, i32) = (f[0].parse().unwrap(), f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap());
            let want: Vec<f64> = f[5..].iter().map(|h| f64::from_bits(u64::from_str_radix(h, 16).unwrap())).collect();
            n += 1;
            let got = self.selection_box_at(x, y, z);
            let here = self.chunk_at(x >> 4, z >> 4).map(|c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)));
            if here != Some((id, meta)) {
                // (the capture's client world and the world the server saved a moment later differ where a random tick ran)
                println!("outline note: ({x},{y},{z}) the world has {here:?}, the original {id}:{meta}");
                continue;
            }
            // an `updateShape` with no case for the metadata keeps the bounds the block object had (the last block of its class
            // that was drawn or traced): ladders outside 2..5 and buttons outside 1..4
            if (id == 65 && !(2..=5).contains(&meta)) || ((id == 77 || id == 143) && !(1..=4).contains(&(meta & 7))) {
                println!("outline note: ({x},{y},{z}) block {id}:{meta} keeps earlier bounds");
                continue;
            }
            let same = got.is_some_and(|g| g.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()));
            if !same {
                bad += 1;
                println!("outline: ({x},{y},{z}) block {id}:{meta} ours {got:?} original {want:?}");
            }
        }
        println!("outline dump: {n} blocks, {bad} different");
        if bad > 0 {
            std::process::exit(3);
        }
    }

    pub fn set_scene_hand(&mut self, hand: Option<crate::worlds::SceneHand>) {
        self.scene_hand = hand;
        if let Some((id, meta)) = hand.and_then(|h| h.item) {
            let item = (id > 0).then(|| ItemStack::new(id, 1, meta));
            self.hand = crate::map_render::HandState { item, slot: 0, height: 1.0, last_height: 1.0 };
        }
    }

    /// The entities of a viewed scene (D170).
    pub fn set_scene_entities(&mut self, e: Vec<mc_core::entity::Entity>) {
        self.scene_entities = e;
    }

    /// A test hook (`MC_GFX_DIFF_JITTER`): about half of the scene's mobs move by up to `amp` blocks along x and z, their previous places with them (a mob that
    /// walked there: the renderers interpolate from the place of the last tick); the others stay where they were.
    pub fn jitter_scene_entities(&mut self, rnd: &mut dyn FnMut() -> f64, amp: f64) {
        use mc_core::entity::Entity;
        for e in &mut self.scene_entities {
            if !matches!(e, Entity::PathMob(_) | Entity::Bat(_)) || rnd() < 0.5 {
                continue;
            }
            let (dx, dz) = ((rnd() * 2.0 - 1.0) * amp, (rnd() * 2.0 - 1.0) * amp);
            match e {
                Entity::PathMob(m) => {
                    m.living.last_x += dx;
                    m.living.last_z += dz;
                }
                Entity::Bat(m) => {
                    m.living.last_x += dx;
                    m.living.last_z += dz;
                }
                _ => {}
            }
            let b = e.base_mut();
            b.set_position(b.x + dx, b.y, b.z + dz);
            b.prev_x += dx;
            b.prev_z += dz;
        }
    }

    /// A test hook (`MC_SCENE_MOVE`): the scene's entities slide `dx` blocks along x, with their previous positions, so a frame draws them there.
    pub fn move_scene_entities(&mut self, dx: f64) {
        use mc_core::entity::Entity;
        // (the first call starts a slide: the entity is one step ahead of its last tick's place, as one that walks is)
        static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let first = !STARTED.swap(true, std::sync::atomic::Ordering::Relaxed);
        for e in &mut self.scene_entities {
            // (the renderers interpolate from the position of the last tick, which lives in different places by kind)
            match e {
                Entity::PathMob(m) => m.living.last_x += dx,
                Entity::Bat(m) => m.living.last_x += dx,
                Entity::Player(p) => p.living.last_x += dx,
                Entity::Minecart(m) => m.last_x += dx,
                Entity::Boat(m) => m.last_x += dx,
                Entity::FallingBlock(f) => f.last_x += dx,
                _ => {}
            }
            let b = e.base_mut();
            b.x += dx;
            b.prev_x += dx;
            if first {
                b.x += dx;
            }
        }
    }

    /// Ticks since the world was entered.
    pub fn age(&self) -> i32 {
        self.age
    }

    pub fn can_edit(&self) -> bool {
        // (a server game: the survival inventory sends its clicks, the creative screen its slots (packet 107))
        self.world.is_some()
    }

    /// A port diagnostic ("Not ported: ..."): stderr only, not the overlay above the hotbar nor the chat (Q23).
    fn report(&self, text: &str) {
        message_line::diagnostic(text);
    }

    /// EXT-ZOOM (not vanilla): the frame says whether the world is zoomed now (`crate::zoom::held` and no screen open). The zoom's divisor
    /// follows (EXT-ZOOM2: the amount of the options or of the wheel, and the glide in real time when `zoom_easing` is on). `snap` (a still
    /// scene) lands the glide at once.
    pub fn set_zoom(&mut self, zoomed: bool, snap: bool) {
        let now = std::time::Instant::now();
        let dt = self.zoom_clock.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.zoom.frame(zoomed, &crate::gfx_options::zoom(), if snap { 1e9 } else { dt });
    }

    /// Mouse look (`GameRenderer.updateCameraAndRender`: sensitivity curve, then `Entity.updateLocalPlayerCamera` of the camera's player,
    /// every frame): the angles move at once and the previous tick's angles move by the same amount, so the frame's lerp of them
    /// (the camera, the model's head pitch in F5) follows the mouse and not the ticks.
    pub fn look(&mut self, ctx: &Ctx, dx: f64, dy: f64) {
        let f = ctx.options.sensitivity * 0.6 + 0.2;
        let f = f * f * f * 8.0;
        // (EXT-ZOOM: 1 / the zoom amount as fast while the zoom key is held; times exactly 1 otherwise)
        let f = f * crate::zoom::mouse_factor(self.zoom.mouse_divisor(crate::zoom::held(ctx), &crate::gfx_options::zoom()));
        let (mx, my) = (dx as f32 * f, -dy as f32 * f);
        let inv = if ctx.options.invert_mouse { -1.0 } else { 1.0 };
        // ORBIT-CAM (not vanilla): the mouse moves the orbit view, the player keeps its facing
        if let Some(o) = self.orbit.as_mut() {
            o.mouse(mx * 0.15, -my * inv * 0.15, ctx.mouse_middle);
            return;
        }
        // F8 (`options.smoothCamera`): the motion waits for the tick's smoothing, the frame turns the camera (`smooth_look_frame`)
        if ctx.options.smooth_camera {
            self.smooth.add(mx, my);
            return;
        }
        self.turn_camera(mx, my * inv);
    }

    /// `Entity.updateLocalPlayerCamera(dx, dy)` of the camera's player and of its body.
    fn turn_camera(&mut self, mx: f32, my: f32) {
        third_person::update_local_player_camera(&mut self.yaw, &mut self.pitch, &mut self.last_yaw, &mut self.last_pitch, mx, my);
        // (the same entity: the body's own fields, which the model of the third person views reads)
        if let Some(b) = self.body.as_mut() {
            third_person::update_local_player_camera(&mut b.base.yaw, &mut b.living.pitch, &mut b.living.last_yaw, &mut b.living.last_pitch, mx, my);
        }
    }

    /// `GameRenderer.updateCameraAndRender` with the cinematic camera on: each frame the camera turns by the tick's smoothed motion times the
    /// part of the tick since the last frame (also when the mouse did not move).
    pub fn smooth_look_frame(&mut self, ctx: &Ctx, partial: f32) {
        if !ctx.options.smooth_camera || self.orbit.is_some() {
            return;
        }
        let (dx, dy) = self.smooth.frame(partial);
        let inv = if ctx.options.invert_mouse { -1.0 } else { 1.0 };
        self.turn_camera(dx, dy * inv);
    }

    /// Mouse wheel over the game: the selected hotbar slot (vanilla: `inventory.changeCurrentItem`).
    pub fn wheel(&mut self, ctx: &Ctx, events: &[i32]) {
        // SPECTATOR (extension): the wheel is the fly speed
        if self.is_spectator() {
            self.spectator_wheel(events);
            return;
        }
        // ORBIT-CAM (not vanilla): the wheel zooms the orbit view; the hotbar keeps its slot
        if let Some(o) = self.orbit.as_mut() {
            o.zoom(events, &crate::orbit_cam::params());
            return;
        }
        // (EXT-ZOOM2: with the zoom key held and `zoom_scroll` on the wheel sets the zoom's amount, not the slot)
        let player = &self.player;
        crate::zoom::route_wheel(&mut self.zoom, crate::zoom::held(ctx), &crate::gfx_options::zoom(), events, |events| {
            let mut h = player.borrow_mut();
            for &d in events {
                let step = if d > 0 { -1 } else { 1 };
                let s = (h.selected as i32 + step).rem_euclid(9) as usize;
                h.select(s);
            }
        });
    }

    pub fn select_slot(&mut self, i: usize) {
        self.player.borrow_mut().select(i);
    }

    /// `player.dropItem(stack)` for what the inventory screens dropped: thrown from the camera as
    /// `PlayerEntity.dropItem(stack, false)` throws it (at eye height - 0.3, 0.3 along the look, scattered).
    fn throw_drops(&mut self) {
        // (the drops and the errors of the screens are taken; a client drops nothing into the world: `joinEntityItemWithWorld` of the
        // multiplayer player does nothing, the server's item entity comes with the tracker)
        self.player.borrow_mut().drops.clear();
        let errors: Vec<_> = std::mem::take(&mut self.player.borrow_mut().errors);
        for e in errors {
            self.report(&format!("Not ported: {e}"));
        }
    }

    /// One tick of the player body (the vanilla movement of D127 from the key bindings), mining, the
    /// world's tick, and the re-meshing of what changed.
    /// `paused`: the open screen pauses the game (`shouldPauseGame`); the inventory screens do not.
    /// Slice M1 (`MC_MEMSTAT`): the sizes of what the client keeps (display lists, the dirty queue, worlds, entities, particles, sounds).
    fn mem_counts(&self) -> Vec<(&'static str, usize)> {
        let [secs, lists] = self.renderer.mem_counts();
        let [cols, col_index, state, touched] = self.mesh.mem_counts();
        let mut v = vec![("sections", secs), ("lists", lists), ("mq_cols", cols), ("mq_index", col_index), ("mq_state", state), ("mq_touched", touched)];
        if let Some(w) = self.world.as_ref() {
            for (k, n) in w.mem_counts() {
                let name = match k {
                    "chunks" => "w_chunks",
                    "entities" => "w_entities",
                    "dirty" => "w_dirty",
                    "chunk_list" | "be_list" | "removed_ents" | "removed_pos" | "ghosts" | "add_log" | "light_dirty" | "heard" | "events" | "changed_blocks" | "client_particles" | "remote_sounds" | "remote_particles" => k,
                    _ => continue,
                };
                v.push((name, n));
            }
        }
        // Slice M0: bytes per structure (KB), far columns apart from the real ones, the live heap (the counting allocator, `memstat` builds) and the process
        let far_set = self.remote.as_ref().map(|r| &r.net.far);
        let far = |x: i32, z: i32| far_set.is_some_and(|f| f.is_far((x, z)));
        v.extend(self.renderer.mem_bytes(&far));
        if let Some(w) = self.world.as_ref() {
            let [fn_, fkb, rn, rkb, table] = w.chunk_bytes(&far);
            v.extend([("chunks_far_n", fn_), ("chunks_far_KB", fkb), ("chunks_real_n", rn), ("chunks_real_KB", rkb), ("chunk_table_KB", table)]);
        }
        let mem = crate::debug_info::memory();
        v.extend([("ws_MB", (mem.used >> 20) as usize), ("private_MB", (mem.allocated >> 20) as usize), ("live_heap_MB", mc_core::memstat::live_bytes() >> 20)]);
        v.push(("pickups", self.pickups.len()));
        // (LOD-FLY-LEAK: the snapshots at the live worker, the chunks waiting for their quiet time, the snapshots dropped at the cap)
        if let Some(l) = self.lod.as_ref() {
            v.extend([("lod_live_waiting", l.live_waiting()), ("lod_pending", l.waiting()), ("lod_dropped", l.dropped as usize)]);
        }
        v.push(("particles", self.particles.counts().iter().sum()));
        if let Some(r) = self.remote.as_ref() {
            v.push(("net_entities", r.net.entities.map.len()));
            v.extend(r.net.net_mem_counts());
            v.push(("net_log", r.net.log.len()));
            v.push(("net_online", r.net.online.len()));
        }
        if let Some([delayed, log, moving, loops, carts, cache_mb]) = crate::sound::with(|e| e.mem_counts()) {
            v.extend([("snd_delayed", delayed), ("snd_log", log), ("snd_moving", moving), ("snd_loops", loops), ("snd_carts", carts), ("snd_cache_MB", cache_mb)]);
        }
        v
    }

    /// Slice M1: frees what only a position the window and the loaded chunks have both left could still hold. Vanilla's render
    /// chunks are the window's slots (`WorldRenderer.chunks`): after a teleport `sortChunks` gives every slot a new position and the
    /// old sections do not exist any more. The port keys sections by absolute position and kept the display lists and the dirty
    /// marks of every column it ever compiled, until a re-compile of the column replaced them - which a column far away from
    /// the camera got last or never: the working set grew with every far teleport (~45 MB a minute in the soak).
    fn prune_render_window(&mut self) {
        let Some(w) = self.world.as_ref() else { return };
        if !self.renderer.window_known() {
            return;
        }
        // RD80-1: a column can only have become "gone" by a chunk leaving the map or the window moving off it (the walk over every column and every section of an RD 80
        // window took 5-15 ms of the one frame a second it ran in)
        let stamp = (w.chunk_removals(), self.renderer.window_epoch());
        if self.prune_at == Some(stamp) && self.prune_skipped < PRUNE_LOOKS_MAX {
            self.prune_skipped += 1;
            return;
        }
        self.prune_at = Some(stamp);
        self.prune_skipped = 0;
        let renderer = &self.renderer;
        // (the cheap test first: nearly every column is in the window)
        self.mesh.prune_columns(|x, z| !renderer.in_window(x, z) && !w.column_loaded(x, z));
        self.renderer.drop_outside_window(|x, z| w.column_loaded(x, z));
    }

    /// `TextureAtlas.bindAndTick` of the blocks atlas: every animated sprite ticks and a changed frame is uploaded (nothing with `animated_textures` off).
    pub fn tick_block_atlas(&mut self, ctx: &mut Ctx) {
        self.sync_lazy_animation(ctx);
        if self.lazy_anim {
            // SOD-8: every sprite ticks (the animation phase is vanilla's) and the bind is the same; the frames are written when a draw samples them
            let changed = self.atlas_anim.advance_enabled(crate::gfx_options::animated_textures(), &self.atlas);
            self.renderer.atlas_texture().bind();
            crate::anim_lazy::note_shown(&changed);
            for &(i, frame) in &changed {
                ctx.note_block_frame(&self.atlas.sprites[i].name, frame);
            }
            return;
        }
        let changed = self.atlas_anim.tick(&self.atlas, self.renderer.atlas_texture(), crate::gfx_options::animated_textures());
        // (VK9: the native terrain re-reads the sprites whose frame changed; the GL path ignores it)
        self.renderer.atlas_sprites_changed(&self.atlas, &changed);
        for &(i, frame) in &changed {
            let texels = self.atlas.sprites[i].frames[frame].len();
            crate::anim_lazy::count_gl(texels);
            if self.renderer.wants_view() {
                crate::anim_lazy::count_terrain(texels);
            }
        }
        for (i, frame) in changed {
            let s = &self.atlas.sprites[i];
            ctx.set_block_frame(&s.name, s.width, &s.frames[frame]);
        }
    }

    /// SOD-8: follows the switch of the lazy sprite uploads (`anim_lazy::enabled`; never for a scene that pins the animation). Switching on seeds the
    /// hub and the context from the animator (every destination holds what the eager path left in it); switching off first brings every
    /// destination up to date, so the eager path goes on from the same textures.
    pub fn sync_lazy_animation(&mut self, ctx: &mut Ctx) {
        let want = crate::anim_lazy::enabled() && (!self.anim_pinned || self.anim_driven);
        if want == self.lazy_anim {
            return;
        }
        if want {
            let frames = self.atlas_anim.strip_frames();
            crate::anim_lazy::enable(self.atlas.clone(), self.renderer.atlas_texture(), &frames, true);
            let named: Vec<(String, usize)> = frames.iter().map(|&(i, f)| (self.atlas.sprites[i].name.clone(), f)).collect();
            ctx.lazy_blocks_on(&named);
        } else {
            crate::anim_lazy::flush_all_gl();
            self.renderer.flush_terrain_sprites();
            ctx.lazy_blocks_off(&self.atlas);
            crate::anim_lazy::disable();
        }
        self.lazy_anim = want;
    }

    /// The animation runs live from its first frames: a viewed scene pins it (`pin_render_ticks`), the animation benchmark and the animation
    /// differential run need the sprites to tick as in a game. The atlas is uploaded again from the first frames and the animator starts over.
    pub fn start_live_animation(&mut self, ctx: &mut Ctx) {
        self.anim_driven = false;
        self.sync_lazy_animation(ctx);
        // (the scene stays pinned otherwise: the torch flicker, the tables; only the sprites' ticks come from the driver)
        self.anim_driven = true;
        self.pin_block_anim = None;
        self.renderer.reset_atlas_first_frames(&self.atlas);
        self.atlas_anim = crate::atlas::AtlasAnimator::new(&self.atlas);
        ctx.restart_block_animation();
    }

    pub fn tick(&mut self, ctx: &mut Ctx, playing: bool, paused: bool) {
        // F8: the totals of the tick are smoothed (`GameRenderer.tick`)
        if ctx.options.smooth_camera && !paused {
            let f = ctx.options.sensitivity * 0.6 + 0.2;
            self.smooth.tick(f * f * f * 8.0);
        }
        self.tick_inner(ctx, playing, paused);
        // (SNDAUDIT: the `[snd]` lines of the sound engine are stamped with the ticks completed so far, as `SoundLog.java` stamps them)
        crate::sound::with(|e| e.trace_tick += 1);
    }

    /// WG-E2: one tick of the camera biome's sky fade (`BandSky::step`): the target is the sky colour of the band biome holding the camera, if
    /// the server defined it. Nothing happens in a world without band biomes (no definitions).
    fn update_band_sky(&mut self) {
        if self.band_sky.is_none() && mc_core::client_bands::count() == 0 {
            return;
        }
        let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
        let target = if self.world.as_ref().is_some_and(|w| w.dimension == 0) {
            // the band cell at the camera, else (WG-F4) the column's biome if it is a custom one with a definition
            self.chunk_at(x >> 4, z >> 4).and_then(|c| crate::sky::target_at(c, x & 15, y, z & 15))
        } else {
            None
        };
        self.band_sky = crate::sky::BandSky::step(self.band_sky, target);
    }

    /// GP-1 R1: the real meshes of the columns past N + 3 that the distant terrain draws are freed (the mesh queue marks them again when the ring lets
    /// go of the column).
    fn ring_free(&mut self) {
        let Some(r) = crate::lod_ring::current() else { return };
        let freed = self.renderer.free_columns(&|x, z| r.frees(x, z));
        if !freed.is_empty() {
            self.mesh.ring_freed(&freed);
        }
    }

    fn tick_inner(&mut self, ctx: &mut Ctx, playing: bool, paused: bool) {
        self.verify_meshes_at();
        self.sync_span();
        // GP-1 R1: the full detail ring (None with it off: nothing below changes)
        self.mesh.set_ring(crate::lod_ring::current());
        if self.age % 20 == 7 {
            self.ring_free();
        }
        // RENDER-AUDIT: the sections the native terrain lost are meshed again
        for key in self.renderer.poll_audit() {
            self.mesh.mark_section_audit(key);
        }
        self.update_band_sky();
        if self.age % PRUNE_TICKS == 0 {
            crate::frame_log::span("prune", || self.prune_render_window());
        }
        if mc_core::memstat::enabled() && self.age % 600 == 0 {
            mc_core::memstat::report(&format!("client age={}", self.age), &self.mem_counts());
        }
        let key = ctx.options.window_key();
        if self.view_distance != key && crate::rd_state::custom_involved(key, self.view_distance) {
            // the Vulkan renderer's render distance moved (VK-RD; the presets of vanilla and GL never take this way): the window and the mesh queue
            // are made again once the value has stayed for half a second (a slider drag passes many values), as `loadRenderers` does for a preset
            let (pending, apply) = crate::rd_state::debounce(self.rd_pending, key);
            self.rd_pending = pending;
            if apply && self.rd_drop_waits(key) {
                // (P19-9: the columns the lower render distance gives up are drawn by the real terrain until the distant terrain draws them: the window is made smaller
                // once it does, or after `RD_HOLD_MAX_TICKS`)
                self.rd_pending = (key, crate::rd_state::TICKS_TO_APPLY - 1);
                self.rd_hold_ticks += 1;
                if self.rd_hold_ticks == 1 && std::env::var_os("MC_LOD_LOG").is_some() {
                    eprintln!("[lod-rd] the window of {} columns is held while the distant terrain takes the columns a window of {} gives up", render_world::chunk_count(self.view_distance), render_world::chunk_count(key));
                }
            } else if apply {
                if std::env::var_os("MC_LOD_LOG").is_some() {
                    eprintln!("[lod-rd] window of {} columns made after {} held ticks (age {})", render_world::chunk_count(key), self.rd_hold_ticks, self.age);
                }
                self.rd_hold_ticks = 0;
                self.view_distance = key;
                self.rebuild_chunks(ctx);
            }
        } else {
            self.view_distance = key;
            self.rd_pending = (0, 0);
        }
        if self.age % 10 == 0 && ctx.multiplayer {
            self.update_served_radius();
        }
        self.list_playing = playing;
        // `options.particles` (all, decreased, minimal) is read by the particle factory of each tick
        self.particles.settings.particles = ctx.options.particles;
        self.reload_renderers(ctx);
        // `Minecraft.tick`: `if (!paused) textureManager.tick()` - the block atlas's animated sprites
        if !paused && !self.anim_pinned && !self.anim_driven {
            // (`animated_textures`, VK-D: off, the sprites keep the frame the atlas was uploaded with - frame 0 - and no tick uploads one)
            self.tick_block_atlas(ctx);
            self.renderer.atlas_texture().bind();
            // `MC_ATLAS_DUMP=<dir>`: the atlas texture as the GPU holds it after every tick (raw: width, height as u32, RGBA), for checks
            if let Some(dir) = std::env::var("MC_ATLAS_DUMP").ok().filter(|_| self.age < 80) {
                // (SOD-8: with the lazy uploads the texture is current only for what was drawn: bring it up to date, so the dump is the animation's phase)
                crate::anim_lazy::flush_all_gl();
                let (w, h) = (self.atlas.width, self.atlas.height);
                let mut px = vec![0u8; (w * h * 4) as usize];
                unsafe { gl::GetTexImage(gl::TEXTURE_2D, 0, gl::RGBA, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _) };
                let mut out = Vec::with_capacity(px.len() + 8);
                out.extend_from_slice(&(w as u32).to_le_bytes());
                out.extend_from_slice(&(h as u32).to_le_bytes());
                out.extend_from_slice(&px);
                let _ = std::fs::write(std::path::Path::new(&dir).join(format!("atlas_{}.raw", self.age)), out);
            }
        }
        // `World.updateEntities` on the client (`if (!paused)`): the enchanting tables' books
        if !paused && !self.anim_pinned {
            let players = self.table_players();
            let chunks = match self.world.as_ref() {
                Some(w) => w.chunk_map(),
                None => &self.view_chunks,
            };
            let world_gen = self.world.as_ref().map(|w| w.chunk_set_generation());
            crate::frame_log::span("be_tick", || crate::block_entity_render::tick_tables(chunks, world_gen, &players));
        }
        self.store_container();
        self.tick_world(ctx, playing, paused);
        // `ParticleManager.tick`: the pickup particles
        if !paused {
            self.tick_pickups();
        }
        self.audio_tick(ctx, paused);
        // GameRenderer.tick: the fog brightness eases towards the camera cell's; WorldRenderer.tick: ticks++
        // (both only `if (!paused)`: the clouds and the fog stand still behind the game menu)
        if !paused {
            self.last_fog_brightness = self.fog_brightness;
            let target = self.fog_brightness_target(ctx);
            self.fog_brightness += (target - self.fog_brightness) * 0.1;
            self.render_ticks += 1;
            // `GameRenderer.tick`: `tickRain` after `ticks++`
            self.tick_rain(ctx);
            // (`lastSkyDarkness = skyDarkness`, then up by 0.05 while a boss modified the sky this frame, else down by 0.0125)
            self.last_sky_darkness = self.sky_darkness;
            if crate::entity_render::take_boss_sky() {
                self.sky_darkness = (self.sky_darkness + 0.05).min(1.0);
            } else if self.sky_darkness > 0.0 {
                self.sky_darkness -= 0.0125;
            }
            self.tick_light_map();
        }
    }

    /// `InputClientPlayerEntity.getAdjustedMovementSpeed`: 1.1 while flying, the speed attribute against the walk speed (sprinting and
    /// the speed potions are modifiers of it), and a bow being drawn narrows it by up to 15%.
    pub(crate) fn adjusted_movement_speed(b: &PlayerEntity) -> f32 {
        let mut var1 = 1.0f32;
        if b.abilities.flying {
            var1 *= 1.1f32;
        }
        let attribute = World::walk_attribute(b);
        let mut var5 = (var1 as f64 * ((attribute / b.abilities.walk_speed as f64 + 1.0) / 2.0)) as f32;
        let bow = b.item_in_use.is_some_and(|slot| b.inventory.items[slot].as_ref().is_some_and(|s| s.id == 261));
        if bow {
            // `getRemainingItemUseDuration()`: `itemInUse.getUseDuration() - itemUseTimer` (72000 for a bow): the ticks drawn so far
            let mut var4 = (72000 - b.item_use_timer) as f32 / 20.0f32;
            if var4 > 1.0f32 {
                var4 = 1.0f32;
            } else {
                var4 *= var4;
            }
            var5 *= 1.0f32 - var4 * 0.15f32;
        }
        var5
    }

    /// `GameRenderer.tickFov`: the multiplier eases halfway towards the camera entity's `getAdjustedMovementSpeed` each tick, within
    /// 0.1 .. 1.5. It starts at 0 with the renderer (which outlives the worlds), so the first world after a launch opens up from a
    /// narrow view.
    fn tick_fov(&mut self, ctx: &Ctx) {
        let Some(b) = self.body.as_ref() else { return };
        let fov = Self::adjusted_movement_speed(b);
        let (_, mut now) = ctx.movement_fov.get();
        let last = now;
        now += (fov - now) * 0.5f32;
        now = now.clamp(0.1f32, 1.5f32);
        static TRACE_FOV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *TRACE_FOV.get_or_init(|| std::env::var_os("MC_TRACE_FOV").is_some()) {
            eprintln!("[trace] fov multiplier {last} -> {now} (target {fov})");
        }
        ctx.movement_fov.set((last, now));
    }

    /// `GameRenderer.tickLightMap`: the torch flicker takes a random step (a scene pins it to 0) and the lightmap is dirty.
    fn tick_light_map(&mut self) {
        if !self.anim_pinned {
            let r = &self.math_random;
            let [mut total, mut total2, mut flicker, mut flicker2] = self.flicker;
            let step = || (r.next_double() - r.next_double()) * r.next_double() * r.next_double();
            total = (total as f64 + step()) as f32;
            total2 = (total2 as f64 + step()) as f32;
            total = (total as f64 * 0.9) as f32;
            total2 = (total2 as f64 * 0.9) as f32;
            flicker += (total - flicker) * 1.0f32;
            flicker2 += (total2 - flicker2) * 1.0f32;
            self.flicker = [total, total2, flicker, flicker2];
        }
        self.lightmap_dirty = true;
    }

    /// `GameRenderer.getNightVisionScale(player, tickDelta)` while the player has the effect (id 16): 1 for more than 200 ticks
    /// left, then a pulse that dips towards 0.4.
    fn night_vision_scale(&self, partial: f32) -> Option<f32> {
        let duration = self.player.borrow().effects.iter().find(|e| e.0 == 16)?.2;
        Some(if duration > 200 { 1.0 } else { 0.7f32 + math_helper::sin((duration as f32 - partial) * std::f32::consts::PI * 0.2f32) * 0.3f32 })
    }

    /// The duration left of the player's Blindness (id 15), when it has it.
    fn blindness_ticks(&self) -> Option<i32> {
        self.player.borrow().effects.iter().find(|e| e.0 == 15).map(|e| e.2)
    }

    /// ATM-4 (not vanilla): hands the Vulkan renderer this frame's Full-tier haze (`atmos_client::FullFrame`: the blended profile fog, the camera and the noise's
    /// drift), once, after the camera is set up and before anything is drawn. Under water or lava or with Blindness (the game's own fog takes over there), with
    /// the tier off, and with no profile fog at the camera, the renderer gets no block and every shader skips the haze. A game that never runs the tier makes
    /// one `Cell` read and one flag test here and nothing else.
    /// ATM-7: whether the world should go through the world target for the light shafts (the option is on and the last frame had a light in view).
    pub fn shafts_wanted(&self) -> bool {
        self.shafts_seen.get() && crate::gfx_options::atmos().shafts
    }

    /// ATM-7 (not vanilla; `light_shafts`, default off): tells the renderer this frame's light (the sun or the moon, its colour and strength, tinted by the
    /// biome atmosphere's haze colour where a profile has one) so it can draw the shafts on the finished world, and remembers whether the light shows (the next
    /// frame's world is then brought into the world target). Nothing under water or lava, with Blindness, with the sky or the sun and moon switched off, or
    /// in a dimension without a sun. With the option off: one flag test, and the flag is cleared.
    fn shafts_frame(&self, ctx: &Ctx, env: &crate::sky::SkyEnv, cam: (f64, f64, f64), partial: f32) {
        if !crate::gfx_options::atmos().shafts {
            self.shafts_seen.set(false);
            return;
        }
        let drawn = ctx.options.sky_preset() < 2 && crate::gfx_options::sky() && crate::gfx_options::sun_moon() && self.blindness_ticks().is_none() && !matches!(self.liquid_inside(cam), 8..=11);
        let light = if drawn { crate::shafts::light(env.dimension, env.sun_angle(partial), env.rain, self.atmos.shaft_tint(partial)) } else { None };
        let view = light.and_then(|l| crate::cam_matrix::current().map(|(proj, mv)| (proj, mv, l)));
        let shown = crate::vk_backend::shafts_frame(view.as_ref().map(|(proj, mv, l)| (proj, mv, l.dir, l.color, l.strength)));
        self.shafts_seen.set(shown);
    }

    fn atmos_full_frame(&self, cam: (f64, f64, f64), partial: f32) {
        let want = self.atmos.full_active();
        if !want && !self.atmos_sent.get() {
            return;
        }
        let frame = if want && self.blindness_ticks().is_none() && !matches!(self.liquid_inside(cam), 8..=11) {
            crate::cam_matrix::current().and_then(|(_, mv)| {
                let o = self.camera_offset.get();
                let mut f = self.atmos.full_frame(partial, [cam.0 + o.0, cam.1 + o.1, cam.2 + o.2], mv)?;
                // the shader mixes toward a fixed colour, so the colour is lit here the way the game's fog colour is: the profile's colour is the haze at noon, and the
                // time of day, rain and storm dim it (`SkyEnv::fog_color` with the whole fog taken by the haze), then the depth darkens it as it darkens the fog
                // (`setup_clear_color`: the Deep's tint turns black at its floor, and a Deep profile's haze must follow)
                let lit = crate::sky::SkyEnv { atmos: Some(crate::sky::AtmosSky { color: f.fog.color, fog_mix: 1.0, sky_tint: 0.0 }), ..self.sky_env(partial) };
                let min_y = f64::from(self.bounds().min_y);
                let fog_size = if self.flat_world() { 1.0 } else { 0.03125 };
                let term = crate::depth_fog::scale((cam.1 - min_y) * fog_size, crate::gfx_options::depth_fog());
                f.fog.color = crate::depth_fog::darken(lit.fog_color(partial), term);
                Some(f)
            })
        } else {
            None
        };
        if frame.is_none() && !self.atmos_sent.get() {
            return;
        }
        crate::vk_backend::set_atmos(frame.as_ref());
        self.atmos_sent.set(frame.is_some());
    }

    /// `hudstate=...` of a viewed scene (GUI-AUDIT): the survival HUD with that state (see `hud_scene.rs`).
    pub fn set_scene_hud(&mut self, spec: &str) {
        let h = crate::hud_scene::parse(spec).unwrap_or_else(|e| crate::fatal(&format!("hudstate: {e}")));
        h.apply_items(&mut self.player.borrow_mut());
        self.scene_hud = true;
        self.scene_hud_state = Some(h);
    }

    /// `hotbar=<id>:<count>:<damage>:<pop>,...` of a viewed scene (D209): the creative HUD with those stacks in the hotbar, each with its
    /// `popAnimationTime`, slot `selected` chosen.
    pub fn set_scene_hotbar(&mut self, hotbar: Option<&[(i32, i32, i32, i32)]>, selected: usize) {
        let Some(h) = hotbar else { return };
        self.scene_hud = true;
        let mut p = self.player.borrow_mut();
        p.creative = true;
        p.selected = selected;
        p.item_selected_timer = 0;
        for i in 0..9 {
            let (id, count, damage, pop) = h.get(i).copied().unwrap_or((0, 0, 0, 0));
            p.inv.items[i] = (id > 0).then(|| ItemStack::new(id, count, damage));
            p.inv.pop[i] = pop;
        }
    }

    /// `nightvision=<ticks left>` of a viewed scene: the player has the effect with that duration.
    pub fn set_scene_night_vision(&mut self, duration: Option<i32>) {
        if let Some(d) = duration {
            self.player.borrow_mut().effects = vec![(16, 0, d, false)];
        }
    }

    /// `rideme=<N>`, `horsejump=<size>` of a viewed scene (Q9): the camera's player sits on scene entity N, and the jump bar has that charge.
    pub fn set_scene_ride(&mut self, mount: Option<u64>, jump: Option<f32>) {
        self.scene_ride = mount;
        self.scene_jump = jump.unwrap_or(0.0);
        // (`startRiding` sets `vehicle.rider`: a horse shows its reins to a rider)
        if let Some(m) = mount.and_then(|id| self.scene_entities.iter_mut().find(|e| e.base().id == id)) {
            m.base_mut().rider = Some(0);
        }
    }

    /// `portal=<f>` of a viewed scene: `portalTime` and `lastPortalTime` pinned (the partial tick does not matter then).
    pub fn set_scene_portal(&mut self, portal: Option<f32>) {
        if let Some(f) = portal {
            self.walk.portal_time = f;
            self.walk.last_portal_time = f;
        }
    }

    /// `blindness=<ticks left>` of a viewed scene: the player has the effect with that duration.
    pub fn set_scene_blindness(&mut self, duration: Option<i32>) {
        if let Some(d) = duration {
            self.player.borrow_mut().effects.push((15, 0, d, false));
        }
    }

    /// The diff harness' reload: what the options changed since the last tick (`MC_GFX_DIFF=vertex_palette`).
    pub(crate) fn reload_renderers_now(&mut self, ctx: &Ctx) {
        self.reload_renderers(ctx);
    }

    /// `GameOptions.set` for graphics, ambient occlusion and advanced OpenGL: `WorldRenderer.reload()` - the chunk
    /// renderers are all dirty again (compiled with the new settings) and the sort starts over. A live world queues
    /// every section; a viewed one is compiled at once.
    fn reload_renderers(&mut self, ctx: &Ctx) {
        let o = &ctx.options;
        // LIVE-GFX: the options of the Rust graphics screen that change what the sections are meshed from (or what the atlas is)
        let mut remesh = self.follow_backend_paths();
        self.apply_mip_options();
        let live = (crate::gfx_options::relight_generation(), crate::gfx_options::slab_generation());
        if live != self.live_gen {
            remesh = true;
            let was = std::mem::replace(&mut self.live_gen, live);
            if live.0 != was.0 {
                // (the overlay is made again from the chunks that are there, or dropped; the sections are meshed again below)
                let (has_sky, chunks) = match self.world.as_ref() {
                    Some(w) => (w.has_sky_light, w.chunk_map()),
                    None => (self.sky.dimension != -1 && self.sky.dimension != 1, &self.view_chunks),
                };
                crate::client_light::restart(chunks, has_sky);
            }
        }
        // LOWEND-1: the leaf culling depth changed (Options > Extensions > Graphics): every section is meshed again with the new rule
        let leaf_gen = crate::leaf_cull::generation();
        if leaf_gen != self.leaf_gen {
            self.leaf_gen = leaf_gen;
            remesh = true;
        }
        // CULL-FACES: the switch changed (Video > Performance > Cull Hidden Faces): every section is meshed again
        let face_gen = crate::face_cull::generation();
        if face_gen != self.face_gen {
            self.face_gen = face_gen;
            remesh = true;
        }
        // the backports the mesher reads changed (a server's announcement after the first chunks of a join): the sections meshed before it are meshed again
        let bp_gen = mc_core::bp_ext::render::generation();
        if bp_gen != self.bp_render_gen {
            self.bp_render_gen = bp_gen;
            remesh = true;
        }
        // GFXFIX-2: the biome blend radius changed (Video > Biome Blend): every section is meshed again with the new square
        let blend_gen = crate::biome_blend::generation();
        if blend_gen != self.blend_gen {
            self.blend_gen = blend_gen;
            remesh = true;
        }
        // SOD-5: `vk_vertex_palette` changed: the native terrain dropped every section (its arenas changed their vertex form), mesh them all again
        let palette_gen = crate::vk_backend::vertex_palette_generation();
        if palette_gen != self.palette_gen {
            self.palette_gen = palette_gen;
            remesh = true;
        }
        // SOD-10: `vk_solid_split` changed: the sections are meshed again, with their solid quads in their own buckets or without
        let solid_gen = crate::vk_backend::solid_split_generation();
        if solid_gen != self.solid_gen {
            self.solid_gen = solid_gen;
            remesh = true;
        }
        if !remesh && o.fancy_graphics == self.fancy && o.ambient_occlusion == self.ao && o.advanced_opengl == self.advanced_opengl {
            return;
        }
        self.fancy = o.fancy_graphics;
        self.ao = o.ambient_occlusion;
        self.advanced_opengl = o.advanced_opengl;
        self.rebuild_chunks(ctx);
    }

    /// LIVE-GFX: the Vulkan backend (`VkState::apply_options`, at the start of the frame) switched `terrain_path` or `sky_path`. The world renderer
    /// goes to the other terrain sink (the atlas fed to it again, animations starting over as at a start) and the sky's display lists are compiled
    /// again (the merged draws of the lists are decided when they are compiled). True when the sections have to be compiled again.
    fn follow_backend_paths(&mut self) -> bool {
        let mut remesh = false;
        let sky = crate::vk_backend::sky_native();
        if sky != self.sky_native {
            self.sky_native = sky;
            self.sky_renderer = crate::sky_render::SkyRenderer::new();
        }
        let terrain = crate::vk_backend::terrain_active();
        if terrain != self.terrain_native {
            self.terrain_native = terrain;
            let sink = crate::vk_backend::terrain_sink().unwrap_or_else(|| Box::<crate::terrain_sink::GlTerrainSink>::default());
            self.renderer.replace_sink(sink, &self.atlas);
            self.put_back_shown_frames();
            self.mip_applied = crate::vk_backend::terrain_filter_key();
            remesh = true;
        }
        remesh
    }

    /// LIVE-GFX: the atlas is uploaded again from its first frames (`replace_atlas`: the GL texture and the Vulkan terrain's image, with its mip chain
    /// as the filter wants it) and the sprites the animation is showing another frame of get that frame back; the animation goes on where it was.
    fn refeed_atlas(&mut self) {
        self.renderer.replace_atlas(&self.atlas);
        self.put_back_shown_frames();
    }

    /// The atlas holds the first frames (the world renderer just uploaded it): the frames the animator shows are uploaded over them, into the GL
    /// texture and the terrain sink, as a tick that changed them would (`tick_block_atlas`; the context's copy for the GUI never lost them).
    fn put_back_shown_frames(&mut self) {
        if self.lazy_anim {
            // SOD-8: the world renderer told the hub its textures hold the first frames again; what the animation shows is pending
            return;
        }
        let shown = self.atlas_anim.shown();
        if shown.is_empty() {
            return;
        }
        self.renderer.atlas_texture().bind();
        for &(i, frame) in &shown {
            let s = &self.atlas.sprites[i];
            crate::atlas::upload_sub(&s.frames[frame], s.width, s.height, s.x, s.y);
        }
        self.renderer.atlas_sprites_changed(&self.atlas, &shown);
    }

    /// LIVE-GFX: `mipmap_levels` / `anisotropic` changed. The Vulkan terrain makes its atlas sampler again and the atlas is uploaded again with
    /// the chain (or without it), animations starting over as at a start (the sections keep their meshes: the chain is not in them).
    fn apply_mip_options(&mut self) {
        let mip = crate::gfx_options::current().mip;
        let key = (mip.levels, mip.effective_anisotropy());
        if key == self.mip_applied {
            return;
        }
        let was = std::mem::replace(&mut self.mip_applied, key);
        // (only another number of levels changes the atlas image; the anisotropy is the sampler's)
        if crate::vk_backend::set_terrain_filter(mip) && was.0 != key.0 {
            self.refeed_atlas();
        }
    }

    /// `Minecraft.reloadResources` for the open world: the blocks atlas and the colour maps are the new packs' (`TextureManager`
    /// stitched the atlas again, its animations start over; the grass and foliage reloaders set the colour maps), and
    /// `worldRenderer.reload()` makes every chunk renderer dirty so the sections are compiled again with them.
    pub fn reload_resources(&mut self, ctx: &Ctx, atlas: Arc<Atlas>, colors: Arc<Colormaps>) {
        self.atlas = atlas;
        self.colors = colors;
        self.renderer.replace_atlas(&self.atlas);
        self.atlas_anim = crate::atlas::AtlasAnimator::new(&self.atlas);
        if self.lazy_anim {
            crate::anim_lazy::new_atlas(self.atlas.clone(), self.renderer.atlas_texture(), &self.atlas_anim.strip_frames());
        }
        self.rebuild_chunks(ctx);
    }

    /// One terrain pass (`WorldRenderer::render_pass`) over the sections the mesh queue flags visible. PERF-GEN-3: the renderer's bitmap of the visible
    /// slots is made current first (nothing is made again while the flags and the window are as they were), so the pass loop tests a bit per section.
    fn terrain_pass(&mut self, ctx: &Ctx, cam: (f64, f64, f64), pass: usize) -> i32 {
        let key = self.pass_key(ctx);
        let mesh = &self.mesh;
        let (since, changed) = mesh.visible_log();
        crate::frame_log::span("t_vis", || self.renderer.prepare_visibility(mesh.visible_epoch(), since, changed, &|k| mesh.is_visible(k), &|x, z, y0, n| mesh.visible_mask(x, z, y0, n)));
        self.mesh.clear_visible_log();
        crate::frame_log::span("t_render", || self.renderer.render_pass(cam, self.pos, key, pass, &|k| self.mesh.is_visible(k)))
    }

    /// The window key the terrain passes are made for: the options' (as vanilla reads it each frame), but while the render distance slider is
    /// still moving (VK-RD, `tick`) the window the game last made.
    /// P19-9: the window key the distant terrain's plan follows: the render distance the player has set once it has held for a few ticks (the window itself follows
    /// half a second later, or when the distant terrain has the columns a lower one gives up), else the key the window has.
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    fn lod_target_key(&self, ctx: &Ctx) -> i32 {
        let key = ctx.options.window_key();
        if self.rd_pending.0 == key && self.rd_pending.1 >= 2 {
            key
        } else {
            self.pass_key(ctx)
        }
    }

    /// P19-9: a lower render distance (window key `key`) waits for the distant terrain to draw the columns it gives up, at most `RD_HOLD_MAX_TICKS`.
    #[cfg(feature = "vulkan")]
    fn rd_drop_waits(&self, key: i32) -> bool {
        render_world::chunk_count(key) < render_world::chunk_count(self.view_distance) && self.rd_hold_ticks < RD_HOLD_MAX_TICKS && self.lod.as_ref().is_some_and(|l| !l.drop_covered())
    }

    #[cfg(not(feature = "vulkan"))]
    fn rd_drop_waits(&self, _key: i32) -> bool {
        false
    }

    fn pass_key(&self, ctx: &Ctx) -> i32 {
        let key = ctx.options.window_key();
        if crate::rd_state::custom_involved(key, self.view_distance) {
            self.view_distance
        } else {
            key
        }
    }

    /// VK-RD: how far a server sends, in chunks (its view distance, which the protocol does not tell a 1.6.4 client). The smallest run of loaded chunks
    /// from the player's chunk along the four axes, kept as the highest value seen on this connection (P8-5: the fog must not follow the loaded set).
    fn update_served_radius(&mut self) {
        let Some(w) = self.world.as_ref() else { return };
        let chunks = w.chunk_map();
        let (px, pz) = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
        let seen = crate::rd_state::axis_runs_min(|x, z| chunks.contains_key(&(x, z)), px, pz, crate::gfx_options::RENDER_DISTANCE_RANGE.1);
        static LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if seen != self.served_radius && *LOG.get_or_init(|| std::env::var("MC_RD_LOG").is_ok_and(|v| v == "1")) {
            eprintln!("[render-distance] the server sends {seen} chunks round the player (was {}); the render distance is {:?}", self.served_radius, crate::gfx_options::render_distance());
        }
        self.served_radius = crate::rd_state::served_step(self.served_radius, seen);
        crate::rd_state::set_served_radius(self.served_radius);
    }

    /// `GameRenderer.renderDistance` as the fog reads it, in blocks: `256 >> viewDistance`; with the Vulkan renderer's custom render distance
    /// (VK-RD) `16 *` its chunks, and on a server the smaller of that and the server's view distance (as seen: `served_radius`). In single player
    /// it is the render distance, constant (P8-5: never what happens to be loaded). Never below two chunks on a server: nothing has arrived yet.
    fn fog_far_blocks(&self, ctx: &Ctx) -> i32 {
        crate::rd_state::fog_far(ctx.options.render_distance_blocks(), ctx.options.render_distance_chunks().is_some(), self.world.is_some(), ctx.multiplayer, self.served_radius)
    }

    /// WG-D6: the vertical bounds of the world being drawn: a live world's, or the viewed chunks' (vanilla `0..256` unless it has bands).
    fn bounds(&self) -> mc_core::worldgen_ext::WorldBounds {
        self.world.as_ref().map_or(self.view_bounds, |w| w.bounds())
    }

    /// WG-D6: whether block y is inside the world (the core band is always inside).
    #[inline]
    fn y_in_world(&self, y: i32) -> bool {
        (y as u32) < 256 || self.bounds().contains_y(y)
    }

    /// WG-D6: the renderer's window and the mesh queue hold the sections of the world's bounds (a login to a world with bands announces them
    /// after the game exists; a dimension change brings other bounds). A change starts both over and marks every loaded section.
    fn sync_span(&mut self) {
        let b = self.bounds();
        let span = (b.min_section(), b.section_count());
        if self.renderer.section_range() == span && self.mesh.span() == span {
            return;
        }
        self.renderer.set_section_range(span.0, span.1);
        self.mesh.set_span(span.0, span.1);
        #[cfg(feature = "perf-layer")]
        if let Some(a) = self.mesh_ahead.as_mut() {
            a.clear();
        }
        #[cfg(feature = "perf-layer")]
        self.deferred.clear();
        if let Some(w) = self.world.as_ref() {
            let keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
            for (x, z) in keys {
                for sy in b.min_section()..b.max_section() {
                    self.mesh.mark_section((x, sy, z));
                }
            }
        }
    }

    /// DIMS-PANIC: the world was replaced (a dimension change): the mesh-ahead jobs, its column copies and the waiting picks held the old world.
    fn drop_mesh_jobs(&mut self) {
        #[cfg(feature = "perf-layer")]
        {
            if let Some(a) = self.mesh_ahead.as_mut() {
                a.clear();
            }
            self.deferred.clear();
        }
    }

    /// `WorldRenderer.reload()`: the window and the sort start over and every section is compiled again.
    fn rebuild_chunks(&mut self, ctx: &Ctx) {
        self.renderer.reset_window();
        self.mesh.reload(render_world::chunk_count(ctx.options.window_key()));
        #[cfg(feature = "perf-layer")]
        if let Some(a) = self.mesh_ahead.as_mut() {
            a.clear();
        }
        #[cfg(feature = "perf-layer")]
        self.deferred.clear();
        match self.world.as_ref() {
            Some(w) => {
                let keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
                let b = w.bounds();
                for (x, z) in keys {
                    for sy in b.min_section()..b.max_section() {
                        self.mesh.mark_section((x, sy, z));
                    }
                }
            }
            None => {
                // `compile_all` of the viewed chunks, and each section's emptiness for the culling state (F3 counts)
                let has_sky = self.sky.dimension != -1 && self.sky.dimension != 1;
                let mut cols: Vec<(i32, i32)> = self.view_chunks.keys().copied().collect();
                cols.sort();
                let b = self.view_bounds;
                let keys: Vec<(i32, i32, i32)> = cols.iter().flat_map(|&(cx, cz)| (b.min_section()..b.max_section()).map(move |sy| (cx, sy, cz))).collect();
                for (key, mesh) in render_world::compile_chunks(&self.view_chunks, &self.atlas, &self.colors, self.fancy, self.ao, has_sky, &keys) {
                    self.mesh.compiled(key, mesh.as_ref().is_none_or(|m| m.layers.iter().all(|l| l.as_ref().is_none_or(|b| b.is_empty()))));
                    if mesh.is_some() {
                        self.renderer.replace(key, mesh.as_ref());
                    }
                }
            }
        }
    }

    /// `GameRenderer.applyViewBobbing(tickDelta)` for the body: the camera sways with the distance walked.
    fn apply_view_bobbing(&self, partial: f32) {
        let Some(b) = self.body.as_ref() else { return };
        let var3 = b.base.walk_distance - self.last_walk_distance;
        let var4 = -(b.base.walk_distance + var3 * partial);
        let var5 = b.last_bob + (b.bob - b.last_bob) * partial;
        let var6 = b.living.last_tilt + (b.living.tilt - b.living.last_tilt) * partial;
        let pi = std::f32::consts::PI;
        crate::cam_matrix::translatef(math_helper::sin(var4 * pi) * var5 * 0.5, -(math_helper::cos(var4 * pi) * var5).abs(), 0.0);
        crate::cam_matrix::rotatef(math_helper::sin(var4 * pi) * var5 * 3.0, 0.0, 0.0, 1.0);
        crate::cam_matrix::rotatef((math_helper::cos(var4 * pi - 0.2) * var5).abs() * 5.0, 1.0, 0.0, 0.0);
        crate::cam_matrix::rotatef(var6, 1.0, 0.0, 0.0);
    }

    /// What the items atlas's compass and clock read each tick (`Minecraft.world`, `Minecraft.player`): none outside a world.
    pub fn sprite_world(&self) -> Option<crate::special_sprites::SpriteWorld> {
        let w = self.world.as_ref()?;
        let b = self.body.as_ref()?;
        let sky = crate::sky::SkyEnv { day_time: w.day_time, dimension: w.dimension, ..Default::default() };
        Some(crate::special_sprites::SpriteWorld {
            time_of_day: sky.time_of_day(1.0),
            natural: w.dimension == 0,
            spawn: (w.spawn_point.0, w.spawn_point.2),
            player: (b.base.x, b.base.z, self.yaw),
        })
    }

    /// `World.players`: the body, and the other players of a server game (x, y, z of each: a player's y is the eyes').
    fn table_players(&self) -> Vec<(f64, f64, f64)> {
        let mut v: Vec<(f64, f64, f64)> = Vec::new();
        if let Some(b) = self.body.as_ref() {
            v.push((b.base.x, b.base.y, b.base.z));
        }
        if let Some(r) = self.remote.as_ref() {
            let mut others: Vec<_> = r.net.entities.map.iter().filter_map(|(id, e)| if let Entity::Player(p) = &e.entity { Some((*id, (p.base.x, p.base.y, p.base.z))) } else { None }).collect();
            others.sort_by_key(|o| o.0);
            v.extend(others.into_iter().map(|o| o.1));
        }
        v
    }

    /// A scene's `chestlid=<ticks>:<viewers>`: the lid of every chest and ender chest as that many `tick()`s after rest with that many viewers.
    pub fn pin_chest_lids(&mut self, lid: Option<(i32, i32)>) {
        let Some((ticks, viewers)) = lid else { return };
        // (a scene's viewed world has no `World`)
        crate::block_entity_render::pin_chest_lids(&mut self.view_chunks, ticks, viewers);
    }

    /// A scene's `table=<ticks>:<seed>`: the books as that many ticks after rest with that `Random`, the camera's player near.
    pub fn pin_tables(&mut self, table: Option<(i32, i64)>, camera: (f64, f64, f64)) {
        // (a scene without the key keeps its tables at rest, as the capture does)
        let (ticks, seed) = table.unwrap_or((0, 0));
        if self.tables_pinned {
            return;
        }
        self.tables_pinned = true;
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        crate::block_entity_render::pin_tables(chunks, camera, ticks, seed);
    }

    /// `pin_render_ticks` without the animated sprites: the clouds' drift is the scene's, the sprites tick on (`start_live_animation`).
    pub fn pin_render_clock(&mut self, ticks: i32) {
        self.render_ticks = ticks;
    }

    /// A scene pins `WorldRenderer.ticks` (the clouds' drift) to its `anim`.
    pub fn pin_render_ticks(&mut self, ticks: i32) {
        self.anim_pinned = true;
        self.pin_block_anim = Some(ticks);
        self.render_ticks = ticks;
        // (`animated_textures` off, VK-D: the sprites stay at the frame the atlas was uploaded with, whatever the scene's `anim`)
        if crate::gfx_options::animated_textures() {
            self.renderer.set_atlas(&self.atlas, ticks);
        } else {
            self.renderer.pin_first_frames(&self.atlas);
        }
    }

    /// `ItemInHandRenderer.tick()` (`GameRenderer.tick`): the equip animation moves `handHeight` towards 1 while the stack in the
    /// hand is the selected one (the same slot, or another with the same item and damage), towards 0 while it is not; below 0.1 the
    /// hand takes the new stack. And the body's angles of this tick (`Entity.baseTick`) and `InputClientPlayerEntity`'s eased ones.
    fn tick_hand(&mut self) {
        self.last_yaw = self.yaw;
        self.last_pitch = self.pitch;
        self.last_eased_yaw = self.eased_yaw;
        self.last_eased_pitch = self.eased_pitch;
        self.eased_pitch = (self.eased_pitch as f64 + (self.pitch - self.eased_pitch) as f64 * 0.5) as f32;
        self.eased_yaw = (self.eased_yaw as f64 + (self.yaw - self.eased_yaw) as f64 * 0.5) as f32;
        let (selected, slot) = {
            let p = self.player.borrow();
            (p.selected_stack().cloned(), p.selected)
        };
        // (a hand scene's stack is pinned: the sandbox's hotbar is not what the original shows)
        if self.scene_hand.is_none() {
            self.hand.tick(selected.as_ref(), slot);
        }
    }

    fn tick_world(&mut self, ctx: &Ctx, playing: bool, paused: bool) {
        self.age += 1;
        // ORBIT-CAM (not vanilla): a death, a dimension change or a sleep ends the orbit view at once
        self.orbit_tick();
        self.prev = self.pos;
        // `Minecraft.tick`: `if (!paused) gui.tick()`, `gameRenderer.tick()` (the hand's equip animation): the game menu stops them,
        // the inventories and the sleep screen do not
        if !paused {
            // (`GameRenderer.tick` runs `tickFov` first and BEFORE `world.tickEntities` ticks the player: the multiplier eases towards
            // the speed of the tick before - a sprint that starts in tick N shows in the FOV from tick N + 1)
            self.tick_fov(ctx);
            self.tick_hand();
            self.player.borrow_mut().gui_tick();
        }
        // PlayerEntity.mobTick -> PlayerInventory.tick -> ItemStack.tick: the pop animation of the hotbar's stacks counts down (a server
        // game does it in tick_remote). Without it a picked-up stack stayed stretched and shaking for good
        ctx.chat.borrow_mut().ticks = self.player.borrow().gui_ticks;
        self.announce_death(ctx);
        self.throw_drops();
        if self.remote.is_some() {
            // (a server game ticks with a screen open too: the connection and the body do not wait)
            // (ORBIT-CAM, not vanilla: the player stands still while the orbit view is on, so no key moves it)
            let orbit = self.input_blocked();
            let key = |i: usize| !orbit && ctx.keys_down.contains(&ctx.options.keys[i].code);
            // (the Ctrl sprint is not vanilla and off unless `--ctrl-sprint` says so: a server game sprints by the double tap of forward only)
            let sprint = !orbit && crate::ctrl_sprint::sprint_key(crate::ctrl_sprint::enabled(), ctx.keys_down.contains(&crate::ctrl_sprint::LCONTROL));
            let keys = WalkKeys { forward: key(2), back: key(4), left: key(3), right: key(5), jump: key(6), sneak: key(7), sprint };
            // D210: the scripted checks of a server game (`MC_REMOTE_PLAY=d210:remote|place|throw`; the single-player game is a server
            // game as well, see play_d210.rs)
            if let Some(mode) = std::env::var("MC_REMOTE_PLAY").ok().filter(|m| m.starts_with("d210:")) {
                self.scripted_play(&mode);
            }
            // (the integrated server's game behind a pausing screen: `ClientWorld.tick` - the connection, the entities - is
            // `if (!paused)`; the server thread does not tick either)
            // (instant travel, not vanilla: a dimension change without the downloading screen waits for its first position packet the way the
            // screen's tick would: the connection only)
            let waiting = self.remote.as_ref().is_some_and(|r| crate::instant_travel::holds_body(crate::instant_travel::enabled(), r.travelling, r.started));
            if !paused && !waiting {
                self.tick_remote(ctx, playing, &keys);
                // (RAGDOLL, not vanilla: the limp body's physics, after the entity's tick)
                self.ragdoll_tick(ctx);
            } else if self.downloading_screen || waiting {
                self.tick_remote_network(ctx);
            }
            return;
        }
        // a viewed scene (`--scene`): the world is the saved chunks, nothing ticks and there is no body; the crosshair still finds the
        // block it looks at
        if !playing {
            self.sneaking = false;
            return;
        }
        self.sneaking = ctx.keys_down.contains(&ctx.options.keys[7].code);
        self.target = self.raycast();
        if self.use_key_cooldown > 0 {
            self.use_key_cooldown -= 1;
        }
    }

    /// The body has no health left (`getHealth() <= 0`): the death screen opens.
    pub fn is_dead(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.living.health <= 0.0)
    }

    /// The score of the death screen (`getScore()`).
    pub fn score(&self) -> i32 {
        self.body.as_ref().map_or(0, |b| b.score)
    }

    /// The message of a death (`DamageTracker.getDeathMessage`, sent to the chat by the server) in the chat.
    fn announce_death(&mut self, ctx: &Ctx) {
        let Some((key, attacker)) = self.world.as_mut().and_then(|w| w.last_player_death.take()) else { return };
        let name = self.body.as_ref().map_or("Player", |b| b.name.as_str()).to_string();
        let text = match attacker {
            Some(a) => ctx.lang.translate_format(key, &[&name, a]),
            None => ctx.lang.translate_format(key, &[&name]),
        };
        eprintln!("[client] {text}");
        ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
    }

    /// `Respawn` of the death screen: `PlayerManager.respawn` makes a new player at the world's spawn point (the bed's when
    /// set), the camera is put on it facing 0, 0; what the old one carried is on the ground.
    pub fn respawn(&mut self) {
        if self.remote.is_some() {
            self.remote_respawn();
        }
    }

    // ---- the world

    /// `RenderChunk.setOrigin` of the slots `sortChunks` just gave another position: their sections start over (`reset()`) and the ones of
    /// loaded chunks are dirty (`markDirty()`). Without this a far respawn or teleport kept showing the old meshes of the positions the
    /// window moved onto, while the nearer ones waited to be compiled (slice P6-7).
    fn reset_recycled_sections(&mut self) {
        let recycled = self.renderer.take_recycled();
        if recycled.is_empty() {
            return;
        }
        let Some(w) = self.world.as_ref() else { return };
        for key in recycled {
            self.mesh.recycle_section(key, w.chunk(key.0, key.2).is_some());
        }
    }

    /// `WorldRenderer.notifyBlockChanged` / `notifyLightChanged` for what the world logged in the tick. The sections are
    /// compiled per frame, in `render_world` (`update_chunks`), as vanilla's `GameRenderer.renderWorld` does.
    fn remesh(&mut self) {
        crate::frame_log::span("remesh", || self.collect_dirty());
    }

    /// `GameRenderer.renderWorld`'s `updatechunks` step, once per frame after `cullChunks`:
    /// `while (!compileChunks(camera, false) && renderTimeLimit != 0) { if the time left is < 0 or > 1 s: break }`.
    /// `renderTimeLimit` is 0 with the frame rate at "max" (`fpsLimit` 0: one call a frame), otherwise the end of the
    /// previous frame's world render plus `1e9 / getTargetFrameRate(fpsLimit)` ns.
    fn update_chunks(&mut self, fps_limit: i32, cam: (f64, f64, f64), frustum: &Frustum) {
        crate::mesh_order_log::camera(self.pos);
        self.mesh.set_ring(crate::lod_ring::current());
        // the performance layer's fill gate (`fill_gate.rs`): the never-compiled sections that may be compiled now join the queue
        #[cfg(feature = "perf-layer")]
        {
            // (lean marking in a live world: the sections of columns outside the renderer's window wait until it holds them)
            let window = if self.remote.is_some() { self.renderer.window_chunks() } else { None };
            self.mesh.set_window(std::time::Instant::now(), window);
            // (P-1: the gate's per-frame scans, with what they hold)
            crate::frame_log::span("release_held", || {
                self.release_held(cam, frustum);
                self.release_settled_sections();
            });
            crate::frame_log::count("#held", self.mesh.held_len() as u64);
            crate::frame_log::count("#settle", self.mesh.settling_len() as u64);
            crate::frame_log::count("#parked", self.mesh.parked_len() as u64);
        }
        #[cfg(not(feature = "perf-layer"))]
        let _ = (cam, frustum);
        crate::mesh_order_log::queue(self.mesh.len(), self.mesh.held_len());
        // (`GameRenderer.getTargetFrameRate`: 200, 120 for 1 (balanced), 35 for 2 (power saver))
        let target = match fps_limit {
            1 => 120,
            2 => 35,
            _ => 200,
        };
        let deadline = if fps_limit == 0 {
            None
        } else {
            // `lastWorldRenderTime` is 0 before the first world frame: the limit has passed, one call
            Some(self.last_world_render.map_or_else(std::time::Instant::now, |t| t + std::time::Duration::from_nanos(1_000_000_000 / target)))
        };
        crate::frame_log::span("updatechunks", || {
            crate::frame_log::span("collect_dirty", || self.collect_dirty());
            // `MCRS|Chunks` (HZ-2): the backlog and meshing rate the server's Auto chunk rate follows
            crate::chunk_pace_client::publish(self.mesh.len());
            // a running fill meshes for a time budget, not one call a frame (chunk-load-speed)
            let deadline = fill_budget::deadline(deadline, std::time::Instant::now(), self.mesh.len() + self.mesh.held_len() + self.deferred_len());
            let started = std::time::Instant::now();
            self.compile_dirty(false, deadline);
            // (the frame's meshing time: the budget follows the frames without it)
            fill_budget::spent(started.elapsed().as_secs_f64() * 1000.0);
        });
    }

    /// `Frustum.getInstance()` + `FrustumCuller.prepare(camera)` + `WorldRenderer.cullChunks` over the sections of the loaded chunks.
    fn cull_chunks(&mut self, cam: (f64, f64, f64)) -> Frustum {
        let frustum = Frustum::current();
        // CLIENT-PERF-6 A: a cull that cannot change a flag (the same frustum, camera, columns and section states for 16 culls) is not made
        if let Some(w) = self.world.as_ref().filter(|_| !crate::cp3_switch::off("cullmemo")) {
            let flags = u8::from(crate::region_cull::enabled()) | u8::from(self.mesh.pending_cull()) << 1;
            let key = crate::cull_memo::Key::new(&frustum, cam, self.mesh.span(), self.mesh.state_rev(), flags);
            if self.cull_memo.skip(key, || (0, w.chunk_set_generation())) {
                self.mesh.skip_cull();
                crate::frame_log::count("#cull_skipped", 1);
                return frustum;
            }
        }
        let visible = |key| {
            let (lo, hi) = mesh_queue::bounds(key);
            frustum.is_visible(cam, lo, hi)
        };
        // a viewed scene culls its own chunks (the F3 counts need the flags)
        match self.world.as_ref() {
            Some(w) => {
                // `cullChunks` walks every slot of the window: the sections of chunks that are gone too (their flags are tested, so a
                // mesh that is still there is drawn only where the frustum sees it, and sorts by the true flag in `DirtyChunkSorter`)
                let chunks = w.chunk_map();
                // (the column list is a buffer kept from frame to frame: slice VK-A)
                thread_local! {
                    static COLS: std::cell::RefCell<Vec<(i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
                    static COLS_ALL: std::cell::RefCell<Vec<(i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
                    /// RD80-1: the chunk-set generation `COLS_ALL` lists the columns of (0: none): a walk over the 46 MB table only when a chunk came or went.
                    static COLS_ALL_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
                    /// RD80-MOVE-2: the columns with flags and no chunk, and what the list was made for (flag columns' generation, chunk set generation, loaded columns).
                    static EXTRA: std::cell::RefCell<Vec<(i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
                    static EXTRA_KEY: std::cell::Cell<Option<(u64, u64, usize)>> = const { std::cell::Cell::new(None) };
                    /// RD80-MOVE-2: the loaded columns by region and which regions are settled.
                    static REGIONS: std::cell::RefCell<crate::cull_regions::RegionSet> = std::cell::RefCell::new(crate::cull_regions::RegionSet::default());
                }
                // (below this many loaded columns the hand-over to a worker costs more than half the work)
                const PAR_MIN_COLUMNS: usize = 1500;
                let mut cols = COLS.with(|c| std::mem::take(&mut *c.borrow_mut()));
                cols.clear();
                let (smin, scount) = self.mesh.span();
                if crate::region_cull::enabled() {
                    // SOD-19: regions, columns and quarter columns that are wholly in or out set their flags without the per-section test
                    let mut rc = crate::region_cull::RegionCuller::new(&frustum, cam).with_span(smin, scount);
                    let mut visible = visible;
                    // CLIENT-PERF-6 A: with many columns, half of them are looked at on a worker thread (read only: which have nothing to do), the rest by this one
                    let par = chunks.len() >= PAR_MIN_COLUMNS && !crate::cp3_switch::off("cullpar");
                    // RD80-MOVE-2: the columns by region of 8 x 8; a region the last cull found settled (all its columns left alone, the same class, the same flags, the
                    // same columns) is not planned at all, so a moving camera plans the regions that the frustum's planes cut and those whose flags changed
                    let by_region = par && !crate::cp3_switch::off("regsettle");
                    crate::frame_log::count("#cull_cols", chunks.len() as u64);
                    crate::frame_log::count("#cull_flagged", self.mesh.flagged_columns() as u64);
                    let mut regions_done = false;
                    if by_region {
                        let mut set = REGIONS.with(|c| std::mem::take(&mut *c.borrow_mut()));
                        let set_gen = w.chunk_set_generation();
                        if !set.current(set_gen, chunks.len()) {
                            set.rebuild(chunks.keys().copied(), set_gen);
                        }
                        if set.usable() {
                            let (view, fr) = (self.mesh.cull_view(), &frustum);
                            let rc0 = crate::region_cull::RegionCuller::new(fr, cam).with_span(smin, scount);
                            let mesh = &self.mesh;
                            let check = crate::cull_regions::check_on();
                            let items = set.select(|rx, rz| rc0.region_class(rx, rz), |rx, rz| mesh.region_stamp(rx, rz), (smin, scount), check);
                            crate::frame_log::count("#cull_regions", set.region_count() as u64);
                            crate::frame_log::count("#cull_regions_planned", items.len() as u64);
                            let vis_in = |key| {
                                let (lo, hi) = mesh_queue::bounds(key);
                                fr.is_visible(cam, lo, hi)
                            };
                            let (items_a, items_b) = items.split_at(set.split(&items));
                            let plan = |part: &[crate::cull_regions::Item]| {
                                let mut rc = crate::region_cull::RegionCuller::new(fr, cam).with_span(smin, scount);
                                let mut out = Vec::new();
                                let mut results = Vec::with_capacity(part.len());
                                for it in part {
                                    let before = out.len();
                                    let worked = view.plan(set.columns(it), |x, z, y0, y1| rc.class(x, z, y0, y1), &vis_in, &mut out);
                                    results.push((worked, out.len() - before));
                                }
                                (out, results)
                            };
                            let ((pa, ra), (pb, rb)) = crate::frame_log::span("cull_filter", || crate::fork_join::join(|| plan(items_a), || plan(items_b)));
                            crate::frame_log::span("cull_apply", || self.mesh.apply_cull_plans(pa.into_iter().chain(pb)));
                            for (it, (worked, planned)) in items_a.iter().chain(items_b.iter()).zip(ra.into_iter().chain(rb)) {
                                set.finish(it, worked, planned, (smin, scount));
                            }
                            crate::frame_log::count("#cull_regions_settled", set.settled_count() as u64);
                            regions_done = true;
                        }
                        REGIONS.with(|c| *c.borrow_mut() = set);
                    }
                    if regions_done {
                        // (planned and written above)
                    } else if par {
                        let mut all = COLS_ALL.with(|c| std::mem::take(&mut *c.borrow_mut()));
                        let set_gen = w.chunk_set_generation();
                        if COLS_ALL_GEN.get() != set_gen || all.len() != chunks.len() {
                            all.clear();
                            all.extend(chunks.keys().copied());
                            COLS_ALL_GEN.set(set_gen);
                        }
                        let (a, b) = all.split_at(all.len() / 2);
                        let (view, fr) = (self.mesh.cull_view(), &frustum);
                        let vis_in = |key| {
                            let (lo, hi) = mesh_queue::bounds(key);
                            fr.is_visible(cam, lo, hi)
                        };
                        let plan = |part: &[(i32, i32)]| {
                            let mut rc = crate::region_cull::RegionCuller::new(fr, cam).with_span(smin, scount);
                            let mut out = Vec::new();
                            view.plan(part, |x, z, y0, y1| rc.class(x, z, y0, y1), &vis_in, &mut out);
                            out
                        };
                        let (pa, pb) = crate::frame_log::span("cull_filter", || crate::fork_join::join(|| plan(a), || plan(b)));
                        COLS_ALL.with(|c| *c.borrow_mut() = all);
                        crate::frame_log::span("cull_apply", || self.mesh.apply_cull_plans(pa.into_iter().chain(pb)));
                    } else {
                    // (PERF-GEN-2: the loaded columns first, from the map itself; the cull gives each flags, so that more columns with flags than
                    // loaded ones are the ones whose chunk is gone, which are looked for (a hash lookup per column) only then)
                    crate::frame_log::span("cull_apply", || self.mesh.cull_classified_part(chunks.keys().copied(), |x, z, y0, y1| rc.class(x, z, y0, y1), &mut visible));
                    }
                    if self.mesh.flagged_columns() > chunks.len() {
                        // RD80-MOVE-2: the columns that have flags but no chunk are listed again only when a column came or went in either set (the list is a walk over the
                        // flags' map with a lookup of each column in the chunk table)
                        let key = (self.mesh.state_keys_generation(), w.chunk_set_generation(), chunks.len());
                        crate::frame_log::span("cull_extra", || {
                            let reuse = !crate::cp3_switch::off("regextra") && EXTRA_KEY.get() == Some(key);
                            if reuse {
                                EXTRA.with(|c| cols.extend(c.borrow().iter().copied()));
                            } else {
                                self.mesh.extend_columns_without(|x, z| chunks.contains_key(&(x, z)), &mut cols);
                                EXTRA.with(|c| {
                                    let mut c = c.borrow_mut();
                                    c.clear();
                                    c.extend(cols.iter().copied());
                                });
                                EXTRA_KEY.set(Some(key));
                            }
                            crate::frame_log::count("#cull_extra", cols.len() as u64);
                            self.mesh.cull_classified_part(cols.iter().copied(), |x, z, y0, y1| rc.class(x, z, y0, y1), &mut visible);
                        });
                    }
                    self.mesh.end_cull();
                } else {
                    cols.extend(chunks.keys().copied());
                    self.mesh.extend_columns_without(|x, z| chunks.contains_key(&(x, z)), &mut cols);
                    self.mesh.cull(cols.iter().flat_map(|&(x, z)| (smin..smin + scount).map(move |sy| (x, sy, z))), visible);
                }
                COLS.with(|c| *c.borrow_mut() = cols);
            }
            None => {
                let (smin, scount) = self.mesh.span();
                if crate::region_cull::enabled() {
                    let mut rc = crate::region_cull::RegionCuller::new(&frustum, cam).with_span(smin, scount);
                    self.mesh.cull_classified(self.view_chunks.keys().copied(), |x, z, y0, y1| rc.class(x, z, y0, y1), visible);
                } else {
                    self.mesh.cull(self.view_chunks.keys().flat_map(|&(x, z)| (smin..smin + scount).map(move |sy| (x, sy, z))), visible)
                }
            }
        }
        frustum
    }

    /// The F3 counts of this frame: `WorldRenderer.renderChunks` over the window (after the culling) and the entity
    /// counts of `renderEntities`, which `render_entities` draws in the same frame.
    fn count_render(&mut self, cam: (f64, f64, f64), frustum: &Frustum) {
        let mut c = self.renderer.chunk_counts(|key| self.mesh.is_visible(key));
        let camera = 1; // the camera's own player is in the entity list (`LocalClientPlayerEntity`), not drawn
        let (total, rendered) = if let Some(r) = self.remote.as_ref() {
            let rendered = self.with_culler(cam, frustum, true, |cull| r.net.entities.iter().filter(|e| cull.is_drawn(e)).count());
            (r.net.entities.iter().count() as i32 + camera, rendered as i32)
        } else {
            // a viewed scene: its frozen entities (the camera's own player is in the scene, not drawn)
            let rendered = self.with_culler(cam, frustum, true, |cull| self.scene_entities.iter().filter(|e| cull.is_drawn(e)).count());
            (self.scene_entities.len() as i32 + camera, rendered as i32)
        };
        c.entities = total;
        c.rendered_entities = rendered;
        self.render_counts = c;
    }

    /// `WorldRenderer.renderEntities`' test for one entity of a list (`entity_cull`): `shouldRender(cameraPos)` and
    /// `culler.isVisible(shape)` (or `ignoreCameraFrustum`, or ridden by the camera), in a loaded chunk; a leashed mob
    /// also counts when its holder is in the frustum. `remote`: the list is a server's, whose other players are
    /// `RemoteClientPlayerEntity`s with `viewDistanceScaling` 10.
    fn with_culler<R>(&self, cam: (f64, f64, f64), frustum: &Frustum, remote: bool, f: impl FnOnce(&crate::entity_cull::Culler) -> R) -> R {
        let loaded = |x: i32, z: i32| self.chunk_at(x, z).is_some();
        let own_id = match self.remote.as_ref() {
            Some(r) => r.net.entities.own_id.map(|id| id as u64),
            None => self.body.as_ref().map(|b| b.base.id),
        };
        let shape_of = |id: u64| -> Option<mc_core::entity::Aabb> {
            if let Some(r) = self.remote.as_ref() {
                if Some(id as i32) == r.net.entities.own_id {
                    return self.body.as_ref().map(|b| b.base.shape);
                }
                return r.net.entities.map.get(&(id as i32)).map(|r| r.entity.base().shape);
            }
            match self.world.as_ref() {
                Some(w) => w.entity_map.get(&id).map(|e| e.base().shape),
                None => self.scene_entities.iter().find(|e| e.base().id == id).map(|e| e.base().shape),
            }
        };
        f(&crate::entity_cull::Culler { cam, frustum, factor: crate::entity_cull::factor(), remote, own_id, loaded: &loaded, shape_of: &shape_of })
    }

    /// The world's change logs into the render chunk queue.
    fn collect_dirty(&mut self) {
        let Some(w) = self.world.as_mut() else { return };
        let dirty = std::mem::take(&mut w.dirty);
        let light = std::mem::take(&mut w.light_dirty);
        let chunks = w.chunk_map();
        let (smin, scount) = self.mesh.span();
        let lod_now = std::time::Instant::now();
        if crate::cp3_switch::off("notify") {
            // (the notices one by one, as before NOTIFY-DEDUP; P-1 counts what the dedup would have skipped)
            let loaded = |x: i32, z: i32| render_world::column_air_mask(chunks, x, z, smin, scount);
            if crate::frame_log::enabled() && !(dirty.is_empty() && light.is_empty()) {
                let mut boxes = std::collections::HashSet::new();
                for &(x, y, z) in &dirty {
                    boxes.insert((0u8, mesh_queue::MeshQueue::notice_key(x, y, z)));
                }
                for &(x, y, z) in &light {
                    boxes.insert((1u8, mesh_queue::MeshQueue::notice_key(x, y, z)));
                }
                crate::frame_log::count("#block_cells", dirty.len() as u64);
                crate::frame_log::count("#light_cells", light.len() as u64);
                crate::frame_log::count("#mark_boxes", boxes.len() as u64);
            }
            for (x, y, z) in dirty {
                if let Some(l) = self.lod.as_mut() {
                    l.block_changed(x, z, lod_now);
                }
                crate::mesh_order_log::changed(1, x, y, z);
                self.mesh.notify_position_as(x, y, z, crate::mesh_queue::Cause::Block, &loaded);
            }
            for (x, y, z) in light {
                if let Some(l) = self.lod.as_mut() {
                    l.light_changed(x, z, lod_now);
                }
                crate::mesh_order_log::changed(2, x, y, z);
                self.mesh.notify_position_as(x, y, z, crate::mesh_queue::Cause::Light, &loaded);
            }
            return;
        }
        // NOTIFY-DEDUP: the world does not change in this call, so a column's air mask is asked once; a notice whose box (and column) an earlier one of
        // the same cause made is skipped (`NoticeSet`); the distant terrain hears of a column once (its debounce takes the same instant either way)
        let masks: std::cell::RefCell<mc_core::pos_hash::ChunkMap<Option<u64>>> = Default::default();
        let loaded = |x: i32, z: i32| *masks.borrow_mut().entry((x, z)).or_insert_with(|| render_world::column_air_mask(chunks, x, z, smin, scount));
        let mut lod_cols: mc_core::pos_hash::PosSet<(i32, i32)> = Default::default();
        let (n_block, n_light) = (dirty.len() as u64, light.len() as u64);
        let mut boxes = 0u64;
        for (cause, cells) in [(crate::mesh_queue::Cause::Block, dirty), (crate::mesh_queue::Cause::Light, light)] {
            let block = cause == crate::mesh_queue::Cause::Block;
            let mut seen = mesh_queue::NoticeSet::default();
            for (x, y, z) in cells {
                if let Some(l) = self.lod.as_mut() {
                    if lod_cols.insert((x >> 4, z >> 4)) {
                        if block {
                            l.block_changed(x, z, lod_now);
                        } else {
                            l.light_changed(x, z, lod_now);
                        }
                    }
                }
                crate::mesh_order_log::changed(if block { 1 } else { 2 }, x, y, z);
                if seen.first(x, y, z) {
                    self.mesh.notify_position_as(x, y, z, cause, &loaded);
                }
            }
            boxes += seen.len() as u64;
        }
        if n_block + n_light > 0 {
            crate::frame_log::count("#block_cells", n_block);
            crate::frame_log::count("#light_cells", n_light);
            crate::frame_log::count("#mark_boxes", boxes);
        }
    }

    /// Compiles what `MeshQueue::take_next` picks; `all` goes on until the queue is empty (the scripts' screenshots must not
    /// wait for the time budget), otherwise one `compileChunks` call, then more while the queue is not done and
    /// `deadline` (`renderTimeLimit`) is less than a second ahead and not passed.
    fn compile_dirty(&mut self, all: bool, deadline: Option<std::time::Instant>) {
        if (self.mesh.is_empty() && self.deferred_len() == 0) || self.world.is_none() {
            return;
        }
        self.inline_spent = std::time::Duration::ZERO;
        // the performance layer (feature perf-layer): the picks of several `compileChunks` calls at once, compiled side
        // by side and uploaded in the calls' order (the picks do not depend on the compiles: `take_next` reads the dirty
        // list, the visibility and the distances). The time limit is checked after the group instead of after each call,
        // so a frame may get more sections ready than vanilla (documented in PERF.md, round 2).
        #[cfg(feature = "perf-layer")]
        let ahead = crate::frame_log::span("ahead_start", || self.start_mesh_ahead());
        #[cfg(not(feature = "perf-layer"))]
        let ahead = false;
        // (with meshes made ahead every `compileChunks` call is its own, as vanilla's: the time limit is checked after each)
        #[cfg(feature = "perf-layer")]
        let max_group = if client_layer_on() && !ahead { mc_core::perf::config().workers.max(2) } else { 1 };
        #[cfg(not(feature = "perf-layer"))]
        let max_group = 1;
        let _ = ahead;
        // PERF-STREAM: picks the workers have not meshed yet wait for them (`mesh_defer.rs`); the ones whose mesh is done since come
        // first, in pick order (`all`: every one now)
        #[cfg(feature = "perf-layer")]
        let defer = ahead && !all && crate::mesh_defer::enabled();
        #[cfg(feature = "perf-layer")]
        let max_waiting = crate::mesh_defer::max_pending(mc_core::perf::config().workers);
        // (the integration of what is done keeps to the frame's time limit; with none, one millisecond)
        #[cfg(feature = "perf-layer")]
        let deferred_limit = (!all).then(|| deadline.unwrap_or_else(|| std::time::Instant::now() + std::time::Duration::from_millis(1)));
        #[cfg(feature = "perf-layer")]
        self.integrate_deferred(all, deferred_limit);
        let remaining_ms = |d: Option<std::time::Instant>| match d {
            Some(d) => d.saturating_duration_since(std::time::Instant::now()).as_secs_f64() * 1000.0,
            None => MESH_GROUP_MS,
        };
        // (a running fill: the time out-of-view sections may use in this frame, and what the groups without a section in view have used so far)
        let invisible_ms = fill_budget::invisible_budget();
        let mut invisible_spent_ms = 0.0f64;
        let mut last_visible: bool;
        loop {
            // PERF-STREAM: enough picks wait for the workers; the rest stay in the queue, in order, for the next frames
            #[cfg(feature = "perf-layer")]
            if defer && self.deferred.len() >= max_waiting {
                break;
            }
            // the load-aware scheduler (perf-layer, PERF.md round 3): how many `compileChunks` calls to merge, from the
            // measured wall time of a call (including the other cores being busy), so that a group fits what is left
            // of the frame's time limit instead of always being `workers` calls long
            let group = if all { max_group } else { mesh_sched::group_for(remaining_ms(deadline), max_group) };
            let (mut take, mut done) = crate::frame_log::span("take_next", || self.mesh.take_next(self.pos, false));
            let mut calls = 1;
            for _ in 1..group {
                if done {
                    break;
                }
                let (more, d) = crate::frame_log::span("take_next", || self.mesh.take_next(self.pos, false));
                take.extend(more);
                done = d;
                calls += 1;
            }
            last_visible = take.iter().any(|&k| self.mesh.is_visible(k));
            let group_started = std::time::Instant::now();
            if !take.is_empty() {
                crate::mesh_order_log::camera(self.pos);
                crate::mesh_order_log::picked(&take, |k| self.mesh.is_visible(k));
                let started = std::time::Instant::now();
                #[cfg(feature = "perf-layer")]
                let meshed = self.compile_picked(&take, defer);
                #[cfg(not(feature = "perf-layer"))]
                let meshed = self.compile_picked(&take);
                crate::chunk_pace_client::compiled(take.len());
                crate::frame_log::count("#sections", take.len() as u64);
                self.integrate(meshed);
                mesh_sched::observe(calls, started.elapsed().as_secs_f64() * 1000.0);
            }
            if !last_visible {
                invisible_spent_ms += group_started.elapsed().as_secs_f64() * 1000.0;
            }
            if done {
                break;
            }
            if all {
                continue;
            }
            // `renderTimeLimit != 0`, then `var15 = renderTimeLimit - System.nanoTime(); if (var15 < 0 || var15 > 1e9) break`
            let Some(d) = deadline else { break };
            let now = std::time::Instant::now();
            if now >= d || d - now > std::time::Duration::from_secs(1) {
                break;
            }
            // the sections in view come first (`DirtyChunkSorter`); once a call took none, only the invisible budget is left
            if let Some(ms) = invisible_ms {
                if fill_budget::invisible_spent_out(last_visible, invisible_spent_ms, ms) {
                    break;
                }
            }
        }
        // PERF-STREAM: what the workers finished while this frame picked (the jobs made at the head of their queue are often done by now)
        #[cfg(feature = "perf-layer")]
        if defer {
            self.integrate_deferred(false, deferred_limit);
        }
        // the performance layer: the sections the next calls will likely pick, meshed ahead from copies
        #[cfg(feature = "perf-layer")]
        if let (Some(a), Some(w)) = (self.mesh_ahead.as_mut(), self.world.as_ref()) {
            let env = crate::mesh_ahead::MeshEnv { atlas: self.atlas.clone(), colors: self.colors.clone(), fancy: self.fancy, ao: self.ao, has_sky: w.has_sky_light, preparer: self.renderer.preparer(), opaque: self.renderer.opaque_map() };
            crate::frame_log::span("ahead_predict", || a.predict(&self.mesh, self.pos, w.chunk_map(), &env));
        }
        crate::frame_log::count("#dirty", self.mesh.len() as u64);
        self.mesh.clear_pick_kinds();
        self.count_mark_stats();
    }

    /// `MC_MESH_VERIFY=<age>` (a live world; tests of the mesh queue's lean marking): the sections' meshes are hashed as they are compiled, and at
    /// game tick `<age>` every section of the window's loaded columns is compiled again from the world and compared with the mesh the game has for it
    /// (none: empty). Prints `[mesh-verify] ...` with the number that differ. Nothing changes what is drawn.
    fn verify_meshes_at(&mut self) {
        static AT: std::sync::OnceLock<Option<i32>> = std::sync::OnceLock::new();
        let at = *AT.get_or_init(|| std::env::var("MC_MESH_VERIFY").ok().and_then(|v| v.trim().parse().ok()));
        let Some(at) = at else { return };
        if self.mesh_hashes.is_none() {
            self.mesh_hashes = Some((Default::default(), Default::default()));
        }
        if self.age != at {
            return;
        }
        let (Some(w), Some(hashes)) = (self.world.as_ref(), self.mesh_hashes.as_ref()) else { return };
        let (smin, scount) = self.mesh.span();
        let (mut checked, mut stale, mut missing, mut first) = (0, 0, 0, None);
        let mut cols: Vec<(i32, i32)> = w.chunk_map().keys().copied().filter(|&(x, z)| self.renderer.in_window(x, z)).collect();
        cols.sort_unstable();
        for (x, z) in cols {
            for sy in smin..smin + scount {
                let key = (x, sy, z);
                let fresh = render_world::compile_chunk(w.chunk_map(), &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, key);
                let fresh = mesh_hash(fresh.as_ref().filter(|m| m.layers.iter().any(|l| l.as_ref().is_some_and(|b| !b.is_empty()))));
                let stored = hashes.0.get(&key).copied().unwrap_or(0);
                checked += 1;
                if fresh != stored {
                    stale += 1;
                    missing += (stored == 0) as i32;
                    first.get_or_insert(key);
                    eprintln!("[mesh-verify] differs {key:?} ({}) stored {stored:x} fresh {fresh:x}", self.mesh.pending(key));
                }
            }
        }
        eprintln!(
            "[mesh-verify] age {at}: {checked} sections of the window compiled again, {stale} differ ({missing} have no mesh), first {first:?}; queue dirty {} held {} settling {} parked {}",
            self.mesh.len(),
            self.mesh.held_len(),
            self.mesh.settling_len(),
            self.mesh.parked_len()
        );
    }

    /// `MC_FRAME_LOG`: the queue's counters per cause (`#mq_mark_*` newly marked, `#mq_merged_*` found dirty already, `#mq_first_*` / `#mq_redo_*`
    /// picks of never-compiled / compiled sections), the sections dropped with their column and the empty compiles.
    fn count_mark_stats(&mut self) {
        let st = self.mesh.take_stats();
        for (kind, vals) in [&st.marks, &st.merged, &st.first, &st.redo].into_iter().enumerate() {
            for (i, &n) in vals.iter().enumerate() {
                if n != 0 {
                    crate::frame_log::count(crate::mesh_queue::MARK_NAMES[kind][i], n);
                }
            }
        }
        crate::frame_log::count("#mq_dropped_dirty", st.dropped_dirty);
        crate::frame_log::count("#mq_dropped_held", st.dropped_held);
        crate::frame_log::count("#mq_empty", st.empty);
        crate::frame_log::count("#mq_skipped", st.skipped);
        crate::frame_log::count("#mq_air", st.air);
        crate::frame_log::count("#mq_settled", st.settled);
        crate::frame_log::count("#mq_settle_merged", st.settle_merged);
        crate::frame_log::count("#mq_settle_released", st.settle_released);
        crate::frame_log::count("#mq_dropped_settled", st.dropped_settled);
        crate::frame_log::count("#mq_parked", st.parked);
        crate::frame_log::count("#mq_unparked", st.unparked);
        // (P-1: the mesh-ahead column snapshots of the frame)
        #[cfg(feature = "perf-layer")]
        if let Some(a) = self.mesh_ahead.as_mut() {
            let (cols, kb, reused) = a.take_snap_figures();
            crate::frame_log::count("#snap_copied", cols);
            crate::frame_log::count("#snap_copied_kb", kb);
            crate::frame_log::count("#snap_reused", reused);
        }
    }

    /// The performance layer's fill gate (`fill_gate.rs`): releases the held sections no column still to come sorts before.
    #[cfg(feature = "perf-layer")]
    fn release_held(&mut self, cam: (f64, f64, f64), frustum: &Frustum) {
        let now = std::time::Instant::now();
        if !self.mesh.gate_busy(now) {
            return;
        }
        let Some(w) = self.world.as_ref() else { return };
        // (RD80-1: the loaded bitmap answers, not the 46 MB table at RD 80)
        let loaded = |x: i32, z: i32| w.column_loaded(x, z);
        let confirmed = self.mesh.gate_confirmed();
        // (the window of the render distance, or the radius the server was seen to send, and a ring more)
        let radius = (confirmed.max(render_world::chunk_count(self.view_distance) / 2 + 1) + 2).min(84);
        let flow = self.mesh.gate_flow(now);
        // (WG-D6: the column's height is the world's: -6..262 for vanilla bounds)
        let b = w.bounds();
        let (lo_y, hi_y) = (f64::from(b.min_y) - 6.0, f64::from(b.max_y) + 6.0);
        let seen = |x: i32, z: i32| {
            let (x, z) = (x as f64 * 16.0, z as f64 * 16.0);
            frustum.is_visible(cam, [x - 6.0, lo_y, z - 6.0], [x + 22.0, hi_y, z + 22.0])
        };
        let scan = crate::fill_gate::scan(self.pos, radius, confirmed, flow, loaded, seen);
        if !flow && scan.extent > 0 {
            self.mesh.gate_confirm(scan.extent);
        }
        let limits = crate::fill_gate::Limits { slack: crate::fill_gate::SLACK, ..scan.limits };
        // (a column the ring of a section needs is there, or beyond the radius the server was seen to send: it will not come)
        let (ccx, ccz) = ((self.pos.0 / 16.0).floor() as i32, (self.pos.2 / 16.0).floor() as i32);
        let ring_ready = |x: i32, z: i32| loaded(x, z) || (confirmed > 0 && (x - ccx).abs().max((z - ccz).abs()) > confirmed);
        self.mesh.set_ring_always(confirmed > 0);
        let beyond = |x: i32, z: i32| !loaded(x, z) && confirmed > 0 && (x - ccx).abs().max((z - ccz).abs()) > confirmed;
        self.mesh.release_held(now, self.pos, &limits, crate::fill_gate::MAX_HOLD, &ring_ready, &beyond);
    }

    /// Lean marking: the far sections that a neighbour's arrival marked again are compiled once the columns round them are in (or will not
    /// come), the others after a quiet moment (`MeshQueue::release_settled`).
    #[cfg(feature = "perf-layer")]
    fn release_settled_sections(&mut self) {
        let now = std::time::Instant::now();
        if self.mesh.settling_len() == 0 {
            self.mesh.release_settled(now, self.pos, &|_, _| true);
            return;
        }
        let Some(w) = self.world.as_ref() else { return };
        let confirmed = self.mesh.gate_confirmed();
        let (ccx, ccz) = ((self.pos.0 / 16.0).floor() as i32, (self.pos.2 / 16.0).floor() as i32);
        let ring_ready = |x: i32, z: i32| w.column_loaded(x, z) || (confirmed > 0 && (x - ccx).abs().max((z - ccz).abs()) > confirmed);
        self.mesh.release_settled(now, self.pos, &ring_ready);
    }

    /// The performance layer: the vanilla-like fill order (the fill gate) is on unless `MC_FILL_ORDER=fast` (or the game's Extensions option
    /// "Chunk Fill: Fastest", read when the world is opened).
    #[cfg(feature = "perf-layer")]
    pub(crate) fn start_fill_gate(&mut self) {
        if client_layer_on() {
            // PT10-FOV-FIRST: a section waiting for its first compile is culled every frame (a fresh column is not "in view" by default)
            self.mesh.set_pending_cull(true);
        }
        if client_layer_on() && !crate::ext_options::current().fast_fill {
            self.mesh.set_gate(true);
            // (lean marking: no compiles of columns that are not there, far re-marks out of view settle; `MC_MESH_LEAN=0` turns it off)
            let spec = std::env::var("MC_MESH_LEAN").unwrap_or_default();
            self.mesh.set_lean(spec != "0");
            let bits = [("-skip", 1u8), ("-settle", 2), ("-partial", 4), ("-park", 8), ("-ring", 16), ("-air", 32), ("-edge", 64)].iter().filter(|(n, _)| spec.split(',').any(|t| t == *n)).fold(0, |a, (_, b)| a | b);
            self.mesh.set_lean_off(bits);
        }
    }

    /// Makes the meshes of one group drawable, in their order: `RenderChunk.compile`'s end (the counters, the queue's flags, the upload)
    /// and the block entities the compile asks the world for.
    fn integrate(&mut self, meshed: Vec<((i32, i32, i32), Option<render_world::CompiledChunk>)>) {
        if meshed.is_empty() {
            return;
        }
        crate::frame_log::count("#integrated", meshed.len() as u64);
        for (key, mesh) in &meshed {
            let key = *key;
            // `RenderChunk.updateCounter++` (a section compiled with blocks in it)
            if mesh.is_some() {
                crate::debug_info::chunk_update();
            }
            self.mesh.compiled(key, mesh.as_ref().is_none_or(|m| m.layers.iter().all(|l| l.as_ref().is_none_or(|b| b.is_empty()))));
            if let Some(hashes) = self.mesh_hashes.as_mut() {
                hashes.0.insert(key, mesh_hash(mesh.as_ref().filter(|m| m.layers.iter().any(|l| l.as_ref().is_some_and(|b| !b.is_empty())))));
            }
            // (RD80-MEM-1: a far column's section keeps no cull data)
            let far = self.remote.as_ref().is_some_and(|r| r.net.far.is_far((key.0, key.2)));
            crate::frame_log::span("mesh_upload", || self.renderer.replace_far(key, mesh.as_ref(), far));
            // `RenderChunk.compile` renders every block of the section through the shared block objects: a stair, a fence and a slab keep
            // the shape of the last one rendered (a server game's world only: the others' selection boxes are tested against the table)
            if self.remote.is_some() {
                if let Some(w) = self.world.as_mut() {
                    crate::frame_log::span("integ_scan", || {
                        if crate::cp3_switch::off("integ") {
                            w.render_section_bounds(key.0 * 16, key.1 * 16, key.2 * 16)
                        } else {
                            w.render_section_bounds_fast(key.0 * 16, key.1 * 16, key.2 * 16)
                        }
                    });
                }
            }
        }
        // `RenderChunk.compile` asks the world for the block entity of every block that has one: a client that never got one
        // (the server sends only some of them) makes it there, so a table, chest, skull or beacon of a server's world is drawn
        if self.remote.is_some() {
            if let Some(w) = self.world.as_mut() {
                crate::frame_log::span("integ_scan", || {
                    let old = crate::cp3_switch::off("integ");
                    for (k, _) in &meshed {
                        if old {
                            create_block_entities(w, *k);
                        } else {
                            w.touch_section_block_entities(k.0 * 16, k.1 * 16, k.2 * 16);
                        }
                    }
                });
            }
        }
    }

    /// PERF-STREAM: the sections waiting for their worker (`mesh_defer.rs`).
    #[cfg(feature = "perf-layer")]
    fn deferred_len(&self) -> usize {
        self.deferred.len()
    }

    #[cfg(not(feature = "perf-layer"))]
    fn deferred_len(&self) -> usize {
        0
    }

    /// PERF-STREAM: integrates the waiting sections whose job is done, in pick order, until `limit` (None: no limit); the rest wait on, unless
    /// they have waited too long or their job keeps coming back stale (meshed here then). `all`: every one now (a done job's mesh, else meshed here).
    #[cfg(feature = "perf-layer")]
    fn integrate_deferred(&mut self, all: bool, limit: Option<std::time::Instant>) {
        use crate::mesh_ahead::JobState;
        use crate::mesh_defer::{step, Deferred, Step};
        if self.deferred.is_empty() {
            return;
        }
        // `mesh_inline_cap`: the frame thread meshes about `INLINE_CAP` of waiting sections a frame (in pick order, the nearest first); past that a section
        // keeps waiting for a worker (a lost job is made again), and the next frame's budget starts again. `all` (the scripts' screenshots) has none.
        let cap = !all && crate::ext_options::mesh_inline_cap();
        let spent = std::cell::Cell::new(self.inline_spent);
        let mut capped = 0u64;
        // (a few at a time, then the clock: the uploads are what costs)
        const BATCH: usize = 4;
        let now = std::time::Instant::now();
        let mut list = self.deferred.take_all().into_iter();
        let (mut inline, mut waited) = (0u64, 0u64);
        loop {
            let mut out = Vec::with_capacity(BATCH);
            let mut exhausted = true;
            {
                let (Some(a), Some(w)) = (self.mesh_ahead.as_mut(), self.world.as_ref()) else {
                    self.deferred.clear();
                    self.inline_spent = spent.get();
                    return;
                };
                let env = crate::mesh_ahead::MeshEnv { atlas: self.atlas.clone(), colors: self.colors.clone(), fancy: self.fancy, ao: self.ao, has_sky: w.has_sky_light, preparer: self.renderer.preparer(), opaque: self.renderer.opaque_map() };
                let live = w.chunk_map();
                let mesh_inline = |key| {
                    let t = std::time::Instant::now();
                    let m = crate::frame_log::span("mesh_inline", || render_world::compile_chunk(live, &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, key));
                    spent.set(spent.get() + t.elapsed());
                    m
                };
                let over = || !crate::mesh_defer::inline_allowed(cap, spent.get());
                for mut e in list.by_ref() {
                    let key = e.key;
                    // (its column left while it waited: the queue dropped the column's sections, so does this)
                    if w.chunk(key.0, key.2).is_none() {
                        a.withdraw(key);
                        continue;
                    }
                    let mut st = step(a.state(key), &e, now);
                    if all && matches!(st, Step::Wait | Step::Rush) {
                        st = Step::Inline;
                    }
                    match st {
                        Step::Wait => {
                            waited += 1;
                            self.deferred.keep(e);
                        }
                        Step::Integrate => match crate::frame_log::span("defer_take", || a.take(key, live, &env)) {
                            Some(m) => out.push((key, m)),
                            // (the copy was stale: the world changed under it without marking the section)
                            None if !all && Deferred::retry(&mut e) && crate::frame_log::span("defer_rush", || a.rush(key, live, &env)) => self.deferred.keep(e),
                            None if over() => {
                                capped += 1;
                                if matches!(a.state(key), JobState::None) {
                                    let _ = a.rush(key, live, &env);
                                }
                                self.deferred.keep(e);
                            }
                            None => {
                                inline += 1;
                                out.push((key, mesh_inline(key)));
                            }
                        },
                        Step::Rush if Deferred::retry(&mut e) && crate::frame_log::span("defer_rush", || a.rush(key, live, &env)) => self.deferred.keep(e),
                        Step::Rush | Step::Inline if over() => {
                            capped += 1;
                            if matches!(a.state(key), JobState::None) {
                                let _ = a.rush(key, live, &env);
                            }
                            self.deferred.keep(e);
                        }
                        Step::Rush | Step::Inline => {
                            a.withdraw(key);
                            inline += 1;
                            out.push((key, mesh_inline(key)));
                        }
                    }
                    if out.len() == BATCH {
                        exhausted = false;
                        break;
                    }
                }
            }
            crate::frame_log::span("integrate", || self.integrate(out));
            if exhausted {
                break;
            }
            // (the frame's time is up: the rest wait, in their order)
            if limit.is_some_and(|l| std::time::Instant::now() >= l) {
                for e in list {
                    self.deferred.keep(e);
                }
                break;
            }
        }
        self.inline_spent = spent.get();
        crate::frame_log::count("#defer_inline", inline);
        crate::frame_log::count("#defer_capped", capped);
        crate::frame_log::count("#defer_waiting", waited);
    }

    /// The performance layer: makes the workers of `mesh_ahead` on first use (unless `MC_MESH_AHEAD=0` or the layer is
    /// off) and drops what they made for sections marked since. Whether they are on.
    #[cfg(feature = "perf-layer")]
    fn start_mesh_ahead(&mut self) -> bool {
        if self.mesh_ahead.is_none() {
            let cfg = mc_core::perf::config();
            if !client_layer_on() || std::env::var("MC_MESH_AHEAD").is_ok_and(|v| v == "0") {
                return false;
            }
            self.mesh_ahead = Some(crate::mesh_ahead::MeshAhead::new(cfg.workers, cfg.jitter));
            self.mesh.keep_touched();
        }
        let touched = self.mesh.take_touched();
        // (a waiting section marked again is dirty again: it is picked again, its old job goes)
        self.deferred.forget(&touched);
        self.mesh_ahead.as_mut().unwrap().forget(touched);
        true
    }

    /// The meshes of the sections one `compileChunks` call picked, in their order: a mesh made ahead where it is the
    /// one `compile_chunk` would make now (`mesh_ahead.rs`), the rest compiled now on this thread.
    /// PERF-STREAM (`defer`): a pick whose job is not done (or that has none) is left to a worker and waits in `deferred` instead of being
    /// meshed here; it is not in the result.
    #[cfg(feature = "perf-layer")]
    fn compile_picked(&mut self, take: &[(i32, i32, i32)], defer: bool) -> Vec<((i32, i32, i32), Option<render_world::CompiledChunk>)> {
        let w = self.world.as_ref().unwrap();
        if let Some(a) = self.mesh_ahead.as_mut() {
            let env = crate::mesh_ahead::MeshEnv { atlas: self.atlas.clone(), colors: self.colors.clone(), fancy: self.fancy, ao: self.ao, has_sky: w.has_sky_light, preparer: self.renderer.preparer(), opaque: self.renderer.opaque_map() };
            let (u0, r0, l0) = (a.used, a.refused, a.late);
            let rev0 = crate::mesh_rev::rev_counts();
            let mut kept: Vec<(i32, i32, i32)> = Vec::with_capacity(take.len());
            if defer {
                let now = std::time::Instant::now();
                let mut n = 0u64;
                for &k in take {
                    // (an edit's section is meshed in its frame, as vanilla does: only fill waits for a worker)
                    let wait = self.mesh.pick_is_fill(k)
                        && match a.state(k) {
                            crate::mesh_ahead::JobState::Done => false,
                            crate::mesh_ahead::JobState::Busy => {
                                a.note_waiting();
                                true
                            }
                            crate::mesh_ahead::JobState::None => crate::frame_log::span("defer_rush", || a.rush(k, w.chunk_map(), &env)),
                        };
                    if wait {
                        self.deferred.push(k, now);
                        n += 1;
                    } else {
                        kept.push(k);
                    }
                }
                crate::frame_log::count("#deferred", n);
            } else {
                kept.extend_from_slice(take);
            }
            let take = &kept[..];
            let ready: Vec<Option<Option<render_world::CompiledChunk>>> = crate::frame_log::span("ahead_take", || take.iter().map(|&k| a.take(k, w.chunk_map(), &env)).collect());
            crate::frame_log::count("#ahead_used", a.used - u0);
            crate::frame_log::count("#ahead_refused", a.refused - r0);
            crate::frame_log::count("#ahead_late", a.late - l0);
            let rev1 = crate::mesh_rev::rev_counts();
            crate::frame_log::count("#ahead_rev_cols", rev1.0 - rev0.0);
            crate::frame_log::count("#ahead_cmp_cols", rev1.1 - rev0.1);
            // (inline on this thread: it never waits for another)
            return take
                .iter()
                .zip(ready)
                .map(|(&k, r)| (k, r.unwrap_or_else(|| crate::frame_log::span("mesh_inline", || render_world::compile_chunk(w.chunk_map(), &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, k)))))
                .collect();
        }
        render_world::compile_chunks(w.chunk_map(), &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, take)
    }

    /// The meshes of the sections one `compileChunks` call picked, in their order (without the performance layer: all compiled now).
    #[cfg(not(feature = "perf-layer"))]
    fn compile_picked(&mut self, take: &[(i32, i32, i32)]) -> Vec<((i32, i32, i32), Option<render_world::CompiledChunk>)> {
        let w = self.world.as_ref().unwrap();
        render_world::compile_chunks(w.chunk_map(), &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, take)
    }

    // ---- aiming

    /// The bounds of a block for aiming (`getSelectedBoundingBox`, simplified to the table's shape).
    fn bounds_of(id: i32, meta: i32) -> [f64; 6] {
        match id {
            44 | 126 => {
                if meta & 8 != 0 {
                    [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                }
            }
            78 => [0.0, 0.0, 0.0, 1.0, ((meta & 7) + 1) as f64 / 8.0, 1.0],
            _ => block::by_id(id).map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |p| p.shape),
        }
    }

    /// `GameRenderer.pick` -> `LivingEntity.rayTrace` -> `World.rayTrace`: every block the ray passes updates its shape (`Block.rayTrace` starts with
    /// `updateShape`), and a stair, a fence or a slab keeps what the last trace left in its bounds - `getCollisionShape` reads them, so the next
    /// `canPlace` of that block against the player's box tests them (P7-2: a stair next to the feet was refused on a full cube where the original
    /// had the corner the crosshair's ray left). The client's own world runs the vanilla trace for that effect, from the eye `o` along the
    /// view; the hit the game uses is found by [`Game::raycast`]. Vanilla picks at the start of every tick and in every frame (`renderWorld`).
    fn pick_trace(&mut self, o: (f64, f64, f64)) {
        let _ = self.pick_ray(o);
    }

    /// `EntityRenderer.getMouseOver`'s block part: `renderViewEntity.rayTrace(reach, tickDelta)` = `World.rayTrace(eye, eye + look * reach)` with
    /// `getLook(1.0F)`'s float table sines. `None` when the trace panicked (a block's ray shape is not ported: the caller falls back to its own walk).
    fn pick_ray(&mut self, o: (f64, f64, f64)) -> Option<Option<mc_core::world::RayHit>> {
        let reach = reach(self.player.borrow().creative);
        let d = vanilla_look(self.yaw, self.pitch);
        let w = self.world.as_mut()?;
        let end = (o.0 + d.0 * reach, o.1 + d.1 * reach, o.2 + d.2 * reach);
        match catch_unwind(AssertUnwindSafe(|| w.ray_trace(o, end))) {
            Ok(hit) => Some(hit),
            Err(_) => {
                crate::flight::event("warn", format_args!("the pick's ray trace through the world panicked (a block's ray shape is not ported)"));
                None
            }
        }
    }

    /// Ray against the selectable blocks (not air, liquids, fire): voxel walk, then the block's box.
    fn raycast(&mut self) -> Option<Hit> {
        // SPECTATOR (modern): no block under the crosshair - no selection outline, no crack, nothing to mine, place or use
        if self.is_spectator() {
            return None;
        }
        let reach = reach(self.player.borrow().creative);
        // a server game's world has the vanilla trace: its hit is the pick (shapes with their arms, a ray that starts inside a block, the stairs' missing
        // steps, the float cursor `(float)hit.x - x`); the walk below is for the viewed scenes and for a block whose ray shape is not ported
        if self.server_world {
            if let Some(hit) = self.pick_ray(self.pos) {
                return hit.map(|h| Hit { x: h.x, y: h.y, z: h.z, face: h.face as usize, fx: h.point.0 as f32 - h.x as f32, fy: h.point.1 as f32 - h.y as f32, fz: h.point.2 as f32 - h.z as f32 });
            }
        }
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let view = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let bounds = self.bounds();
        let mut shapes = crate::block_renderer::BlockRenderer::new(&view, &self.atlas, &self.colors, self.fancy, self.ao);
        let o = self.pos;
        let d = {
            let (yaw, pitch) = ((self.yaw as f64).to_radians(), (self.pitch as f64).to_radians());
            (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos())
        };
        let (mut x, mut y, mut z) = (o.0.floor() as i32, o.1.floor() as i32, o.2.floor() as i32);
        let step = (if d.0 > 0.0 { 1 } else { -1 }, if d.1 > 0.0 { 1 } else { -1 }, if d.2 > 0.0 { 1 } else { -1 });
        let next = |p: f64, dd: f64, s: i32, c: i32| -> f64 {
            if dd == 0.0 {
                f64::INFINITY
            } else {
                ((if s > 0 { c as f64 + 1.0 } else { c as f64 }) - p) / dd
            }
        };
        let mut t_max = (next(o.0, d.0, step.0, x), next(o.1, d.1, step.1, y), next(o.2, d.2, step.2, z));
        let t_delta = (
            if d.0 == 0.0 { f64::INFINITY } else { (1.0 / d.0).abs() },
            if d.1 == 0.0 { f64::INFINITY } else { (1.0 / d.1).abs() },
            if d.2 == 0.0 { f64::INFINITY } else { (1.0 / d.2).abs() },
        );
        loop {
            if bounds.contains_y(y) && chunks.contains_key(&(x >> 4, z >> 4)) {
                use crate::block_renderer::BlockView;
                let id = view.get_block(x, y, z);
                if stairs_aim::is_stairs(id) {
                    // StairsBlock.rayTrace: the missing step lets the ray through (the outline stays the full cube)
                    if let Some(h) = stairs_aim::stairs_aim(view.get_metadata(x, y, z), x, y, z, o, d, reach) {
                        return Some(h);
                    }
                } else if id != 0 && !(8..=11).contains(&id) && id != 51 {
                    // (liquids and fire are not hit - `canRayTrace` - but a nether portal block is: its plane can be aimed at and mined)
                    // (the shape the outline draws: `Block.rayTrace`'s `updateShape` bounds, relative to the cell)
                    let sb = shapes.selection_box(id, x, y, z);
                    let b = [sb[0] - x as f64, sb[1] - y as f64, sb[2] - z as f64, sb[3] - x as f64, sb[4] - y as f64, sb[5] - z as f64];
                    // slab method on the block's box
                    let (mut t0, mut t1) = (0.0f64, reach);
                    let mut axis = 0;
                    let mut ok = true;
                    for (a, (oo, dd, lo, hi, c)) in
                        [(o.0, d.0, b[0], b[3], x), (o.1, d.1, b[1], b[4], y), (o.2, d.2, b[2], b[5], z)].into_iter().enumerate()
                    {
                        let (lo, hi) = (c as f64 + lo, c as f64 + hi);
                        if dd.abs() < 1e-12 {
                            if oo < lo || oo > hi {
                                ok = false;
                                break;
                            }
                        } else {
                            let (mut a0, mut a1) = ((lo - oo) / dd, (hi - oo) / dd);
                            if a0 > a1 {
                                std::mem::swap(&mut a0, &mut a1);
                            }
                            if a0 > t0 {
                                t0 = a0;
                                axis = a;
                            }
                            t1 = t1.min(a1);
                            if t0 > t1 {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok && t0 > 0.0 {
                        let face = match axis {
                            0 => {
                                if d.0 > 0.0 { 4 } else { 5 }
                            }
                            1 => {
                                if d.1 > 0.0 { 0 } else { 1 }
                            }
                            _ => {
                                if d.2 > 0.0 { 2 } else { 3 }
                            }
                        };
                        let p = (o.0 + d.0 * t0 - x as f64, o.1 + d.1 * t0 - y as f64, o.2 + d.2 * t0 - z as f64);
                        return Some(Hit { x, y, z, face, fx: p.0 as f32, fy: p.1 as f32, fz: p.2 as f32 });
                    }
                }
            }
            // next voxel
            let t = t_max.0.min(t_max.1).min(t_max.2);
            if t > reach {
                return None;
            }
            if t_max.0 <= t_max.1 && t_max.0 <= t_max.2 {
                x += step.0;
                t_max.0 += t_delta.0;
            } else if t_max.1 <= t_max.2 {
                y += step.1;
                t_max.1 += t_delta.1;
            } else {
                z += step.2;
                t_max.2 += t_delta.2;
            }
        }
    }

    // ---- breaking and placing

    /// The body with the player's inventory in it, for `f`: the sandbox's `PlayerInventory` (HUD, screens) and the
    /// body's are swapped for the call, so the tool wear, the pickup and the drops act on the one inventory the
    /// player sees. A panic of the port (not ported) is caught and shown.
    fn with_body<R>(&mut self, f: impl FnOnce(&mut World, &mut PlayerEntity) -> R) -> Option<R> {
        let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) else { return None };
        swap_inventory(&self.player, b);
        let r = catch_unwind(AssertUnwindSafe(|| f(w, b)));
        swap_inventory(&self.player, b);
        match r {
            Ok(v) => {
                self.flush_breaks();
                Some(v)
            }
            Err(e) => {
                let t = panic_text(e);
                self.report(&format!("Not ported: {t}"));
                None
            }
        }
    }

    /// The break effect (world event 2001, `handleBlockBreaking`) of the blocks the player's mining finished since the last call:
    /// the sandbox's mining and the remote interaction each keep a list.
    pub(crate) fn flush_breaks(&mut self) {
        let mut breaks = Vec::new();
        if let Some(r) = self.remote.as_mut() {
            breaks.append(&mut r.inter.broken);
        }
        if breaks.is_empty() {
            return;
        }
        let colors = self.colors.clone();
        let Some(w) = self.world.as_mut() else { return };
        self.particles.settings.camera = self.pos;
        for (x, y, z, id, meta) in breaks {
            self.particles.handle_block_breaking(w, &colors, x, y, z, id, meta);
        }
    }

    /// Left click: `startMiningBlock` on the targeted block (survival: the crack starts, an instant block goes at once;
    /// creative: the block goes, 5 ticks of cooldown). Holding the button goes on in the tick.
    pub fn break_block(&mut self) {
        // (a viewed scene has no one to click: only a server game's click does anything)
        // `Minecraft.runTick`: while `player.hasItemInUse()` the attack clicks are consumed and dropped (`handleMouseClick(0)` never
        // runs: no swing, no attack, no start of mining). The held button still ticks the mining (`handleMouseDown`), not gated here.
        let using = self.body.as_ref().is_some_and(|b| b.item_in_use.is_some());
        if self.remote.is_some() && attack_click_runs(using) && self.attack_cooldown <= 0 {
            self.remote_break_block();
        }
    }

    /// Right click (`Minecraft.handleMouseClick(1)`): an entity under the crosshair takes the click (`interactEntity`); a block gets
    /// `useBlock` (its `use`, else the held item's `useOn`: a swing when it took the click), and when nothing took it the held item's
    /// `startUsing` (`useItem`: eating, drinking, a bow drawn, a throw, a bucket, ...).
    pub fn use_item(&mut self) {
        if self.remote.is_some() {
            self.remote_use_item();
        }
    }

    /// Whether `Block.use` answers true for the block (the classes `World.block_use` handles), as the client's `useBlock` asks it with
    /// the clicked block's metadata and the held stack: primed TNT is lit only by flint and steel (`TntBlock.use`: otherwise `Block.use`,
    /// false, and the held block item is asked `onPlace`), a flower pot takes only a plant into an empty pot, a jukebox answers only
    /// with a record in it.
    fn block_has_use(id: i32, meta: i32, held: Option<&ItemStack>) -> bool {
        match id {
            // TntBlock.use
            46 => return held.is_some_and(|s| s.id == 259),
            // FlowerPotBlock.use: a stack in hand, an empty pot and a plant
            140 => return held.is_some_and(|s| meta == 0 && mc_core::world::World::flower_pot_metadata(s) > 0),
            // JukeboxBlock.use: false for an empty jukebox
            84 => return meta != 0,
            _ => {}
        }
        // (200 is the stonecutter, `bp_stonecutter`: its right-click opens the menu; 207 the VOX barrel: it opens like a chest, so a block in hand is
        // not placed on the client either)
        if matches!(id, 58 | 54 | 146 | 61 | 62 | 23 | 158 | 154 | 145 | 138 | 116 | 117 | 130 | 69 | 26 | 200 | 207) {
            return true;
        }
        // `bp_inverted_detector`: a right-click turns a daylight detector inside out (an inverted one, 205, turns back whatever the switch says)
        if mc_core::bp_ext::blocks::toggled(mc_core::bp_ext::render::current(), id).is_some() {
            return true;
        }
        // VOX-UI: a server that shows the workstation screen takes the click on a function-less station (no block placed on it)
        if mc_core::vox_ext::station::opens_screen(id) && crate::vox_ui::station_screens() {
            return true;
        }
        matches!(
            block::by_id(id).map(|b| b.class),
            Some(
                "FenceBlock" | "NoteBlock" | "RepeaterBlock" | "ComparatorBlock" | "CakeBlock" | "FlowerPotBlock" | "CauldronBlock" | "JukeboxBlock" | "DragonEggBlock" | "DoorBlock"
                    | "TrapdoorBlock" | "FenceGateBlock" | "LeverBlock" | "StoneButtonBlock" | "WoodenButtonBlock" | "CommandBlock"
            )
        )
    }

    // ---- container menus

    /// Whether the last click opened a container menu (the caller opens its screen); resets.
    pub fn take_screen_request(&mut self) -> bool {
        std::mem::take(&mut self.screen_request)
    }

    /// `openEditBookScreen`: the request taken by [`Self::take_screen_request`] is the held book's screen; resets.
    pub fn take_book_request(&mut self) -> bool {
        std::mem::take(&mut self.book_request)
    }

    /// `BookAndQuillItem.startUsing` / `WrittenBookItem.startUsing` on the client: `player.openEditBookScreen(stack)`.
    pub(crate) fn open_edit_book_screen(&mut self) {
        self.book_request = true;
        self.screen_request = true;
    }

    /// A server game forgets what the screens queued for a local world (trades, beacon choices, anvil wear, levels) and releases the
    /// container once its screen is closed.
    fn store_container(&mut self) {
        // (a server's container is not a block of this world: the menu's copy is all there is, until its screen is closed; a viewed
        // scene has no world to write to)
        if self.remote.is_none() {
            return;
        }
        let mut p = self.player.borrow_mut();
        p.trade_events.clear();
        p.beacon_choices.clear();
        p.anvil_used.clear();
        p.pending_levels = 0;
        if p.open.as_ref().is_some_and(|o| o.closing) {
            p.open = None;
        }
    }

    /// A scene's `enchgui=` (EN): the enchanting table's menu open with `costs`, `seed` and `item` (0: none) in its slot and the player at `level`; a
    /// table stands five blocks behind the camera (the menu closes when its block is gone).
    pub fn open_scene_enchant(&mut self, costs: [i32; 3], seed: i64, item: i32, level: i32, rework: Option<i32>) {
        let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32 - 1, self.pos.2.floor() as i32 - 5);
        let mut o = OpenContainer::new(MenuKind::Enchant(x, y, z), "container.enchant");
        // (a scene's viewed world has no `World` to hold the table: its menu then is never checked for validity)
        if let Some(w) = self.world.as_mut() {
            w.set_block_with_metadata(x, y, z, 116, 0, 3);
            w.enchant_prepare(&mut o.menu);
        }
        o.menu.enchant.costs = costs;
        o.menu.enchant.seed = seed;
        o.menu.grid = vec![if item == 0 { None } else { Some(ItemStack::new(item, 1, 0)) }];
        // (ENCH-6, Rust-only scenes: the extension's table of an ext-capable client, the lapis in its own slot)
        if let Some(lapis) = rework {
            o.menu.ench_ext = Some(mc_core::menu::EnchExt { cfg: std::sync::Arc::new(mc_core::ench_ext::EnchConfig::default()), capable: true });
            o.menu.lapis = (lapis > 0).then(|| ItemStack::new(351, lapis, 4));
            crate::item_render::set_rework_tooltips(true);
        }
        let mut p = self.player.borrow_mut();
        p.open = Some(o);
        p.xp_level = level;
        self.screen_request = true;
    }

    /// A scene's `chestgui=` (EXT-SORT-7, Rust-only): a chest's menu open with the scene's stacks in its cells.
    pub fn open_scene_chest(&mut self, c: crate::worlds::SceneChest) {
        let size = c.rows * 9;
        let kind = MenuKind::Chest(mc_core::world::chests::ChestInventory {
            parts: vec![(0, 0, 0); size.div_ceil(27)],
            name: if size == 27 { "container.chest" } else { "container.chestDouble" },
            size,
        });
        let mut o = OpenContainer::new(kind, if size == 27 { "container.chest" } else { "container.chestDouble" });
        for (slot, id, count, damage) in c.items {
            if let Some(cell) = o.menu.grid.get_mut(slot) {
                *cell = Some(ItemStack::new(id, count, damage));
            }
        }
        self.player.borrow_mut().open = Some(o);
        self.screen_request = true;
    }

    /// A scene's `anvilgui=` (ENCH-6, Rust-only): the anvil's menu open with the scene's inputs (and `anvilrework=1`: the extension's state,
    /// so the result, the quote panel and the tooltips are the rework's), the player at `level`.
    pub fn open_scene_anvil(&mut self, a: crate::worlds::SceneAnvil) {
        let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32 - 1, self.pos.2.floor() as i32 - 5);
        let mut o = OpenContainer::new(MenuKind::Anvil(x, y, z), "container.repair");
        let stack = |id: i32, count: i32, damage: i32, ench: &[(i32, i32)]| {
            let mut s = ItemStack::new(id, count, damage);
            for &(e, l) in ench {
                if id == mc_core::item::ENCHANTED_BOOK {
                    mc_core::enchant::add_stored_enchantment(&mut s, e, l);
                } else {
                    mc_core::enchant::add_enchantment(&mut s, e, l);
                }
            }
            s
        };
        o.menu.grid[0] = Some(stack(a.left.0, 1, a.left.1, &a.left.2));
        o.menu.grid[1] = a.right.as_ref().map(|r| stack(r.0, r.1, r.2, &r.3));
        if a.rework {
            o.menu.ench_ext = Some(mc_core::menu::EnchExt { cfg: std::sync::Arc::new(mc_core::ench_ext::EnchConfig::default()), capable: true });
            crate::item_render::set_rework_tooltips(true);
        }
        let mut p = self.player.borrow_mut();
        p.xp_level = a.level;
        p.open = Some(o);
        // (the screen's own rename calls: the menu works the result out from the inputs)
        p.anvil_item_name(a.name.as_deref().unwrap_or(""));
        self.screen_request = true;
    }

    // ---- drawing

    fn camera(&self, partial: f32) -> (f64, f64, f64) {
        lerp_camera(self.prev, self.pos, partial)
    }

    /// `GameRenderer.getFov(tickDelta, fovChanged)`: 70 degrees, with the options' FOV and the movement multiplier for the world
    /// (`fovChanged`), narrowed while the player dies (`deathTicks`) and under water (60 / 70).
    fn camera_fov(&self, ctx: &Ctx, cam: (f64, f64, f64), partial: f32, fov_changed: bool) -> f32 {
        let mut fov = 70.0f32;
        if fov_changed {
            fov += ctx.options.fov * 40.0;
            // `this.lastFov + (this.movementFovMultiplier - this.lastFov) * tickDelta`
            let (last, now) = ctx.movement_fov.get();
            fov *= self.fov_pin.unwrap_or(last + (now - last) * partial);
        }
        if let Some(b) = self.body.as_ref().filter(|b| b.living.health <= 0.0) {
            let t = b.living.death_ticks as f32 + partial;
            fov /= (1.0 - 500.0 / (t + 500.0)) * 2.0 + 1.0;
        }
        let liquid = self.liquid_inside(cam);
        if liquid != 0 && block::by_id(liquid).is_some_and(|b| b.material == mc_core::block::Material::Water) {
            fov = fov * 60.0 / 70.0;
        }
        // (EXT-ZOOM: the world's FOV is divided by the zoom's divisor (4 by default) while zoomed; the hand keeps its own)
        if fov_changed {
            fov = crate::zoom::fov(fov, self.zoom.divisor());
            // (ORBIT-CAM: the orbit view's narrower field of view, 1.0 and so no change when it is off or at 100 %)
            if let Some(m) = self.orbit_fov_multiplier() {
                fov *= m;
            }
        }
        fov
    }

    /// `GameRenderer.renderWorld(tickDelta)`: the clear colour and fog (`setupClearColor` / `setupFog`), the camera,
    /// the sky, the clouds, the terrain through the lightmap, the entities, the translucent pass (fancy: a depth-only
    /// pass first), the target's outline and the mining crack.
    pub fn render_world(&mut self, ctx: &mut Ctx, partial: f32) {
        self.sync_lazy_animation(ctx);
        // (the players' name tags read the scoreboard: their team's prefix and suffix, the score below the name)
        crate::entity_render::set_scoreboard(self.scoreboard().cloned());
        crate::frame_log::lap("l_pre");
        if let Some(anim) = self.pin_block_anim.filter(|_| crate::gfx_options::animated_textures()) {
            ctx.pin_block_sprites(&self.atlas, anim);
        }
        let far = ctx.options.render_distance_blocks() as f64;
        let cam = self.camera(partial);
        if trace_cam() {
            eprintln!("[cam] frame ms={} age={} partial={:.4} eye={:.5} prev={:.5} pos={:.5} off={:.5}", trace_ms(), self.age, partial, cam.1, self.prev.1, self.pos.1, self.body.as_ref().map_or(0.0, |b| b.base.eye_height_sneak_offset));
        }
        // ORBIT-CAM (not vanilla): the frame's step of the orbit view, before the FOV and the camera read it
        self.orbit_frame(cam);
        let fov = self.camera_fov(ctx, cam, partial, true);
        if trace_cam() {
            // the view bobbing's inputs and the FOV multiplier of this frame (P18d: what the sneak key changes besides the eye)
            let (last, now) = ctx.movement_fov.get();
            if let Some(b) = self.body.as_ref() {
                eprintln!(
                    "[bob] age={} partial={:.4} fovMult={:.6} fov={:.5} wd={:.6} lwd={:.6} bob={:.6} lbob={:.6} tilt={:.6} ltilt={:.6} sprint={}",
                    self.age,
                    partial,
                    last + (now - last) * partial,
                    fov,
                    b.base.walk_distance,
                    self.last_walk_distance,
                    b.bob,
                    b.last_bob,
                    b.living.tilt,
                    b.living.last_tilt,
                    b.base.sprinting
                );
            }
        }
        // (the hand has its own: 70 degrees, whatever the options and the speed)
        let hand_fov = self.camera_fov(ctx, cam, partial, false);
        // the lightmap: recomputed once per tick (`lightMapDirty`) with that frame's partial tick for the night vision pulse; a scene
        // pins the torch flicker to 0
        crate::frame_log::lap("l_pre2");
        let env = self.sky_env(partial);
        crate::frame_log::lap("l_env");
        // (a viewed scene does not tick: a wither seen in the last frame has darkened the sky for good - the original's 200 ticks of waiting)
        if self.world.is_none() && crate::entity_render::take_boss_sky() {
            self.sky_darkness = 1.0;
            self.last_sky_darkness = 1.0;
            self.lightmap_dirty = true;
        }
        let sky_darkness = if self.sky_darkness > 0.0 { self.last_sky_darkness + (self.sky_darkness - self.last_sky_darkness) * partial } else { 0.0 };
        let key = (ctx.options.gamma.to_bits(), env.dimension);
        if self.lightmap_dirty || self.lightmap_key != key {
            let night_vision = self.night_vision_scale(partial);
            self.lightmap_pixels = env.light_map(ctx.options.gamma, self.flicker[2], sky_darkness, night_vision);
            self.lightmap_key = key;
            self.lightmap_dirty = false;
        }
        crate::frame_log::lap("l_lmcalc");
        self.lightmap.upload(&self.lightmap_pixels);
        crate::frame_log::lap("l_lightmap");
        if self.world.is_none() {
            // a viewed world does not tick: the smoothed fog brightness sits at its limit
            let b = self.fog_brightness_target(ctx);
            self.fog_brightness = b;
            self.last_fog_brightness = b;
        }
        unsafe {
            gl::Enable(gl::CULL_FACE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Viewport(0, 0, ctx.display_width, ctx.display_height);
        }
        self.setup_clear_color(ctx, &env, cam, partial);
        crate::frame_log::lap("l_clear");
        static NORMAL_TEST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *NORMAL_TEST.get_or_init(|| std::env::var_os("MC_NORMAL_TEST").is_some()) { unsafe { gl::Normal3f(0.0, 0.0, 1.0) }; }
        unsafe {
            gl::Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            gl::Enable(gl::CULL_FACE);
            // setupCamera
            gl::MatrixMode(gl::PROJECTION);
            gl::LoadIdentity();
            // (TAAU, not vanilla: the projection moved by the frame's sub-pixel jitter, `T * P`; the CPU copy below stays without it)
            if let Some(j) = crate::taau::jitter_ndc() {
                gl::Translatef(j[0], j[1], 0.0);
            }
            // (CLOUDS-FAR, not vanilla: with the option on the far plane reaches the clouds' end; off, it is vanilla's)
            let far_plane = self.clouds_far_fade(ctx, env.dimension).map_or(far as f32 * 2.0, |f| (far as f32 * 2.0).max(f.far_plane()));
            // (LOD L3, not vanilla: while the distant terrain is drawn the far plane reaches past its end; the fog has taken everything by then)
            let far_plane = crate::lod_draw::fog_extent().map_or(far_plane, |e| far_plane.max(e * 1.2));
            let projection = glu_perspective(fov, ctx.display_width as f32 / ctx.display_height.max(1) as f32, 0.05, far_plane);
            gl::MatrixMode(gl::MODELVIEW);
            gl::LoadIdentity();
            crate::cam_matrix::begin(projection);
            // transformCamera (first person): view bobbing, the eye 0.1 in front of the player's position, then the rotations
        }
        // `GameRenderer.setupCamera`: the tilt of a hit, the bobbing, the swirl in a portal, then `transformCamera`
        self.apply_hurt_cam(partial);
        if ctx.options.view_bobbing {
            self.apply_view_bobbing(partial);
        }
        let portal = self.walk.last_portal_time + (self.walk.portal_time - self.walk.last_portal_time) * partial;
        if portal > 0.0 {
            let nausea = self.body.as_ref().is_some_and(|b| b.living.has_effect(mc_core::world::effects::NAUSEA));
            let (t, scale) = portal_wobble(portal, self.render_ticks as f32, partial, nausea);
            crate::cam_matrix::rotatef(t, 0.0, 1.0, 1.0);
            crate::cam_matrix::scalef(scale, 1.0, 1.0);
            crate::cam_matrix::rotatef(-t, 0.0, 1.0, 1.0);
        }
        let third = self.orbit_distance().or_else(|| (self.perspective > 0 && !self.sleeping()).then(|| self.third_person_distance(cam)));
        self.transform_camera(third, partial);
        crate::cam_matrix::end();
        // (LOD L5, not vanilla: the distant terrain's zoom detail plans its view cone from the frame's field of view, the one the zoom glides to, and the
        // camera's look direction; the GPU walk reads the projection itself)
        #[cfg(feature = "vulkan")]
        {
            if let Some((_, mv)) = crate::cam_matrix::current() {
                let (div, to) = (self.zoom.divisor(), self.zoom.target(&crate::gfx_options::zoom()));
                let fov_target = if div == to { fov } else { fov * div / to };
                let aspect = ctx.display_width as f32 / ctx.display_height.max(1) as f32;
                crate::lod_render::publish_view(crate::lod_render::ViewLook { fov_now: fov, fov_target, aspect, forward: [-mv[2], -mv[6], -mv[10]] });
            }
        }
        if crate::taau::active() {
            if let Some((proj, model_view)) = crate::cam_matrix::current() {
                crate::taau::camera(proj, model_view, cam, env.dimension, self.perspective, crate::render_scale::taau_sharpness());
            }
        }
        self.camera_offset.set(third.map_or((0.0, 0.0, 0.0), |d| self.third_person_offset(d)));
        crate::frame_log::lap("l_camera");
        // ATM-7 (not vanilla): the frame's light shafts go to the renderer here; with the option off this is one flag test
        self.shafts_frame(ctx, &env, cam, partial);
        // ATM-4 (not vanilla): the frame's Full-tier haze goes to the renderer here, before the first draw of the frame
        self.atmos_full_frame(cam, partial);
        self.sky_fog_end.set(None);
        // SOD-22 (`vk_sky_after_opaque`, not vanilla's order, the same picture): the sky is drawn after the opaque terrain, on the pixels it left clear.
        // The native terrain does not read the GL state the sky leaves.
        // SOD-22b: the clouds drawn before the terrain (camera below their layer) blend over the sky and write depth (`docs/decisions/pending/sod-22b.md`):
        // their depth goes first, the sky on the pixels they cover (`GL_NOTEQUAL` against the cleared depth) and their colour after it; the terrain then
        // finds the depth it found in the original, and the rest of the sky comes after it, on the pixels still clear.
        let late_sky = ctx.options.sky_preset() < 2
            && matches!(env.dimension, 0 | 1)
            && crate::vk_backend::sky_after_opaque()
            && crate::vk_backend::terrain_active();
        let sky_in_clouds = late_sky && cam.1 < 128.0 && ctx.options.render_clouds && crate::gfx_options::clouds() && env.dimension == 0;
        if ctx.options.sky_preset() < 2 {
            // (the fog end of the sky is read by the terrain's fog culling in both orders)
            self.setup_fog(ctx, -1, cam);
            if !late_sky {
                self.sky_renderer.render_sky(ctx, &env, self.pos.1, partial);
            }
        }
        crate::frame_log::lap("l_sky");
        unsafe { gl::Enable(gl::FOG) };
        self.setup_fog(ctx, 1, cam);
        if ctx.options.ambient_occlusion != 0 {
            unsafe { gl::ShadeModel(gl::SMOOTH) };
        }
        // "culling": `Frustum.getInstance()` and `WorldRenderer.cullChunks` (the compile order reads the flags)
        let frustum = crate::frame_log::span("cull", || self.cull_chunks(cam));
        crate::frame_log::lap("l_cull");
        // PERF-2: the counts feed only the F3 lines, the F6 overlay and the phase log, which read the numbers of this frame; the frames that show none skip them
        if !crate::render_world::draw_lists() || self.debug || ctx.perf.overlay || crate::phase_log::enabled() {
            self.count_render(cam, &frustum);
        }
        crate::frame_log::lap("l_count");
        // `renderWorld`: `pick(tickDelta)` ran first (its ray trace leaves the shapes of the blocks it crossed in their shared bounds) and then
        // `compileChunks`, whose section builds leave theirs; both before the frame's drawing, so what the next tick's click tests is what the
        // last frame left
        if self.remote.is_some() && self.body.is_some() && !self.is_dead() {
            self.pick_trace(cam);
        }
        self.update_chunks(crate::fps_slider::chunk_mode(crate::gfx_options::current().fps_limit), cam, &frustum);
        crate::frame_log::lap("l_update");
        if cam.1 < 128.0 {
            if sky_in_clouds {
                self.render_clouds_with_sky(ctx, &env, cam, partial);
            } else {
                self.render_clouds(ctx, cam, partial, CloudPhase::Both);
            }
        }
        crate::frame_log::lap("l_clouds");
        // prepareterrain
        self.setup_fog(ctx, 0, cam);
        unsafe {
            gl::Enable(gl::FOG);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
        }
        lighting::turn_off();
        // the terrain through the lightmap (WorldRenderer.renderLastChunks enables it around the chunk lists)
        self.lightmap.enable();
        self.set_terrain_view();
        // (a live world: the slots `sortChunks` recycles start over, as `RenderChunk.setOrigin` does)
        self.renderer.set_reset_recycled(self.remote.is_some());
        // (PERF-STREAM-2: the window's re-sort on a worker thread)
        #[cfg(feature = "perf-layer")]
        self.renderer.set_async_sort(client_layer_on() && crate::render_world::async_sort_enabled());
        // (SOD-8: block particles sample the terrain's atlas image too, and it takes its copies before the frame's first terrain pass)
        self.particle_sprites = if self.particles.layer_has(1) { self.particles.animated_block_sprites() } else { 0 };
        self.renderer.set_extra_sprites(self.particle_sprites);
        // SOD-6: the section graph's camera for the frame's terrain passes
        let graph_view = self.graph_view(ctx, cam, &frustum);
        self.renderer.set_graph_view(graph_view);
        // LOWEND-FOG: the native Vulkan terrain leaves out the sections wholly past the linear fog's end (the GL renderer keeps vanilla's lists)
        let fog_cull = if crate::vk_backend::terrain_active() {
            let f = self.fog_state.get();
            let facts = crate::fog_cull::FogFacts { linear: f.kind == crate::terrain_sink::FogKind::Linear, radial: f.radial, start: f.start, end: f.end };
            let sky = crate::fog_cull::sky_of(env.dimension, self.sky_fog_end.get());
            crate::fog_cull::Plan::new(crate::fog_cull::mode(), facts, sky)
        } else {
            None
        };
        self.renderer.set_fog_cull(fog_cull);
        self.update_dyn_lights(ctx, cam, partial, &frustum);
        crate::frame_log::lap("l_prep");
        crate::frame_log::span("terrain", || self.terrain_pass(ctx, cam, 0));
        crate::frame_log::lap("l_terrain0");
        self.reset_recycled_sections();
        if late_sky {
            // the state the sky found before the terrain: the lightmap off, the sky's fog; afterwards the terrain's again
            render_gl::LightMapTexture::disable();
            self.setup_fog(ctx, -1, cam);
            unsafe { gl::DepthFunc(gl::EQUAL) };
            // (the depth range [0, 0]: the sky's fragments have the cleared depth, so only the pixels no terrain wrote pass EQUAL)
            crate::vk_backend::sky_depth_flat(true);
            self.sky_renderer.render_sky(ctx, &env, self.pos.1, partial);
            crate::vk_backend::sky_depth_flat(false);
            unsafe {
                gl::DepthFunc(gl::LEQUAL);
                gl::Enable(gl::FOG);
            }
            self.setup_fog(ctx, 0, cam);
            unsafe { gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id()) };
            self.lightmap.enable();
            crate::frame_log::lap("l_sky_late");
        }
        if crate::mesh_order_log::enabled() {
            if let Some(w) = self.world.as_ref() {
                let r = &self.renderer;
                crate::mesh_order_log::map(self.age, self.pos, |x, z| r.column_meshed(x, z), |x, z| w.chunk(x, z).is_some(), |x, z| r.column_drawn(x, z, &|k| self.mesh.is_visible(k) && !self.mesh.section_is_empty(k)));
                if self.age % 100 == 0 {
                    let (cx, cz) = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
                    for z in cz - 12..=cz + 12 {
                        for x in cx - 12..=cx + 12 {
                            if w.chunk(x, z).is_some() && !r.column_meshed(x, z) && r.column_drawn(x, z, &|k| self.mesh.is_visible(k) && !self.mesh.section_is_empty(k)) {
                                crate::mesh_order_log::hole(x, z, self.mesh.column_flags(x, z), r.in_window(x, z));
                            }
                        }
                    }
                }
            }
        }
        render_gl::LightMapTexture::disable();
        unsafe { gl::ShadeModel(gl::FLAT) };
        self.lightmap.enable();
        crate::frame_log::lap("l_terrain");
        crate::frame_log::span("entities", || self.render_entities(ctx, cam, partial));
        crate::frame_log::lap("l_entities");
        {
            // WorldRenderer.renderEntities' tile entity loop (Lighting.turnOn, the lightmap still enabled)
            if let Some(w) = self.world.as_mut() {
                crate::frame_log::span("be_shapes", || crate::block_entity_render::update_chest_shapes(w, cam));
            }
            // `MobSpawner.getDisplayEntity()`: the mobs the spawners show (made at the first draw)
            let to_make = crate::frame_log::span("be_spawn", || crate::block_entity_render::spawners_to_display(self.world.as_ref().map_or(&self.view_chunks, |w| w.chunk_map()), self.world.as_ref().map(|w| w.chunk_set_generation())));
            if !to_make.is_empty() {
                crate::block_entity_render::make_spawner_displays(self.world.as_deref_mut(), to_make);
            }
            let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
            let chunks = match self.world.as_ref() {
                Some(w) => w.chunk_map(),
                None => &self.view_chunks,
            };
            crate::entity_render::begin();
            let occlusion = crate::frame_log::span("be_occ", || self.occlusion_query(ctx, cam, &frustum));
            // `Camera.setup`: `gluUnProject` of the middle of the near plane (0.05 in front of the eye, which sits 0.1 in front of the origin)
            let (view_yaw, view_pitch) = self.view_angles();
            let (rp, ry) = (view_pitch * std::f32::consts::PI / 180.0, (view_yaw + 180.0) * std::f32::consts::PI / 180.0);
            let unproject = (-0.05 * rp.cos() * ry.sin(), 0.05 * rp.sin(), 0.05 * rp.cos() * ry.cos());
            let time = self.world.as_ref().map_or(0, |w| w.time);
            // (`MC_SCENE_WORLD_TIME=<ticks>`: a viewed scene draws the beacon's beam at the world time of an old server, BEACON-LOOK / DEEP-BEACON-2)
            static SCENE_TIME: std::sync::OnceLock<Option<i64>> = std::sync::OnceLock::new();
            let time = SCENE_TIME.get_or_init(|| std::env::var("MC_SCENE_WORLD_TIME").ok().and_then(|v| v.trim().parse().ok())).unwrap_or(time);
            crate::frame_log::span("be_all", || crate::block_entity_render::render_all(
                ctx,
                &crate::block_entity_render::View {
                    chunks,
                    world_gen: self.world.as_ref().map(|w| w.chunk_set_generation()),
                    cam,
                    partial,
                    has_sky,
                    yaw: view_yaw,
                    pitch: view_pitch,
                    fancy: ctx.options.fancy_graphics,
                    time,
                    unproject,
                    occlusion: occlusion.as_ref(),
                    blocks: Some(crate::block_entity_render::BlockTextures {
                        atlas: &self.atlas,
                        colors: &self.colors,
                        atlas_id: self.renderer.atlas_id(),
                        ambient_occlusion: ctx.options.ambient_occlusion,
                    }),
                },
            ));
            crate::entity_render::end();
        }
        crate::frame_log::lap("l_blockent");
        // GameRenderer.renderWorld: `renderEntities` holds the tile entity loop (WorldRenderer.java:387-392), and only then the lit particles and the
        // rest (the lightmap still enabled; vanilla's `Lighting.turnOff` + `setupFog` between the two: the lights are off here already)
        crate::frame_log::span("particles", || self.render_particles(ctx, cam, partial));
        crate::frame_log::lap("l_particles");
        lighting::turn_off();
        self.setup_fog(ctx, 0, cam);
        render_gl::LightMapTexture::disable();
        // GameRenderer.java:873-882: under water the outline comes right after the particles, before the translucent pass (seen through the
        // surface, tinted by it); the other branch is after the water, below
        let outline_target = self.target.filter(|_| (!self.hide_gui || self.scene_outline) && self.orbit.is_none());
        let submerged = outline_target.is_some() && self.submerged_in_water();
        if let Some(h) = outline_target.filter(|_| submerged) {
            if let Some(b) = self.selection_box_at(h.x, h.y, h.z) {
                render_world::draw_outline(b, cam);
            }
        }
        // (the outline drawn after the water and the cracks, read once here: the depth-only twin of the sorted water is cut down to what they need)
        let late_outline = outline_target.filter(|_| !submerged).and_then(|h| self.selection_box_at(h.x, h.y, h.z));
        // `renderMiningProgress`: every player's crack (this player's from its own mining, the others' from packet 55), or a scene's
        let cracks: Vec<((i32, i32, i32), i32)> = match self.remote.as_ref() {
            Some(r) => r.inter.marks.visible(cam),
            None => self.scene_crack.into_iter().filter(|(p, _)| {
                let d = (p.0 as f64 - cam.0, p.1 as f64 - cam.1, p.2 as f64 - cam.2);
                d.0 * d.0 + d.1 * d.1 + d.2 * d.2 <= 1024.0
            }).collect(),
        };
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::CULL_FACE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::DepthMask(gl::TRUE);
        }
        self.setup_fog(ctx, 0, cam);
        unsafe {
            gl::Enable(gl::BLEND);
            gl::Disable(gl::CULL_FACE);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
        }
        // the translucent sort (`translucent_sort`, not vanilla): read each frame; the meshing workers sort new layers for this eye
        let sorted = crate::gfx_options::translucent_sort();
        self.renderer.set_translucent_sorted(sorted);
        crate::translucent_sort::set_eye(sorted.then_some([cam.0, cam.1, cam.2]));
        if sorted {
            // the translucent layer back to front: the colour pass (far to near, no depth writes, back faces culled: the sink's), then its depth so
            // that the outline, the rain and the clouds drawn after are hidden behind it as with the depth-only pass of fancy graphics
            if ctx.options.fancy_graphics && ctx.options.ambient_occlusion != 0 {
                unsafe { gl::ShadeModel(gl::SMOOTH) };
            }
            self.lightmap.enable();
            self.set_terrain_view();
            let drawn = self.terrain_pass(ctx, cam, 1);
            render_gl::LightMapTexture::disable();
            // GPU-TWIN-SKIP (lossless, `MC_CP3_OFF=twinskip`): the twin only where a later draw tests depth against it (`twin_skip`)
            let need = if drawn > 0 { self.water_depth_need(ctx, cam, env.rain, late_outline, &cracks) } else { crate::twin_skip::TwinNeed::Skip };
            let kind = match need {
                crate::twin_skip::TwinNeed::Skip => 0,
                crate::twin_skip::TwinNeed::Boxes(_) => 1,
                crate::twin_skip::TwinNeed::Full => 2,
            };
            crate::frame_log::count("#twin_need", kind);
            if drawn > 0 {
                crate::twin_skip::ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            if drawn > 0 && kind < 2 {
                let n = if kind == 0 { &crate::twin_skip::SKIPPED } else { &crate::twin_skip::CUT };
                n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            if need != crate::twin_skip::TwinNeed::Skip {
                if let crate::twin_skip::TwinNeed::Boxes(b) = need {
                    self.renderer.set_twin_boxes(Some(b));
                }
                unsafe { gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE) };
                self.renderer.set_depth_only(true);
                self.terrain_pass(ctx, cam, 1);
                self.renderer.set_depth_only(false);
                self.renderer.set_twin_boxes(None);
                unsafe { gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE) };
            }
            unsafe { gl::ShadeModel(gl::FLAT) };
        } else if ctx.options.fancy_graphics {
            // water: a depth-only pass, then the colour
            if ctx.options.ambient_occlusion != 0 {
                unsafe { gl::ShadeModel(gl::SMOOTH) };
            }
            unsafe { gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE) };
            self.lightmap.enable();
            self.set_terrain_view();
            self.renderer.set_depth_only(true);
            let drawn = self.terrain_pass(ctx, cam, 1);
            self.renderer.set_depth_only(false);
            render_gl::LightMapTexture::disable();
            unsafe { gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE) };
            if drawn > 0 {
                self.lightmap.enable();
                self.terrain_pass(ctx, cam, 1);
                render_gl::LightMapTexture::disable();
            }
            unsafe { gl::ShadeModel(gl::FLAT) };
        } else {
            self.lightmap.enable();
            self.set_terrain_view();
            self.terrain_pass(ctx, cam, 1);
            render_gl::LightMapTexture::disable();
        }
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::CULL_FACE);
            gl::Disable(gl::BLEND);
        }
        crate::frame_log::lap("l_water");
        if let Some(b) = late_outline {
            // `renderBlockOutline`: the box of `updateShape` + `getOutlineShape`, grown by 0.002, minus the camera
            render_world::draw_outline(b, cam);
        }
        // the light level overlay (EXT-LIGHTOV, not vanilla; off by default: one options read)
        self.render_light_overlay(cam);
        // the chunk borders of the modern debug screen (F3 + G; `bp_modern_f3`): nothing unless it is on
        if self.chunk_borders && self.debug {
            self.render_chunk_borders(cam);
        }
        for (pos, stage) in cracks {
            self.render_mining_progress(cam, pos, stage);
        }
        crate::frame_log::lap("l_outline");
        {
            // GameRenderer.renderSnowAndRain (the fog is still on)
            let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
            let chunk = |cx: i32, cz: i32| self.chunk_at(cx, cz);
            let wx = crate::weather::Weather {
                chunk: &chunk,
                has_sky,
                rain: env.rain,
                pos: self.pos,
                prev: self.prev,
                partial,
                ticks: self.render_ticks,
                fancy: ctx.options.fancy_graphics,
            };
            crate::weather::render_snow_and_rain(ctx, &self.lightmap, &wx);
        }
        crate::frame_log::lap("l_weather");
        unsafe {
            gl::Disable(gl::FOG);
            gl::ClearColor(0.0, 0.0, 0.0, 1.0);
        }
        // the clouds come after the weather when the camera is above the cloud height
        if cam.1 >= 128.0 {
            self.render_clouds(ctx, cam, partial, CloudPhase::Both);
        }
        crate::frame_log::lap("l_clouds2");
        if crate::taau::active() {
            // (TAAU, not vanilla: the hand moves with the camera, so it is drawn after the world at the window's size, `render_deferred_hand`)
            self.deferred_hand = Some((hand_fov, far as f32, partial));
        } else {
            self.render_item_in_hand(ctx, partial, hand_fov, far as f32);
        }
        crate::frame_log::lap("l_hand");
        self.last_world_render = Some(std::time::Instant::now());
    }

    /// TAAU (not vanilla): the hand and the screen effects of the frame, drawn on the frame after the upscaled world (`render_world` kept their
    /// numbers); nothing when the frame had none.
    pub fn render_deferred_hand(&mut self, ctx: &mut Ctx) {
        if let Some((fov, far, partial)) = self.deferred_hand.take() {
            self.render_item_in_hand(ctx, partial, fov, far);
            crate::frame_log::lap("l_hand");
        }
    }

    /// `Minecraft.handleMouseDown`: the block being hit sends its chip particles (`ParticleManager.handleBlockMining`).
    fn hit_particles(&mut self, h: Hit) {
        let colors = self.colors.clone();
        let Some(w) = self.world.as_mut() else { return };
        // (the bounds the pick's `rayTrace` left in the block: its state's box, a stair's last octant)
        let bounds = w.hit_chip_bounds(h.x, h.y, h.z);
        self.particles.handle_block_mining(w, &colors, h.x, h.y, h.z, h.face as i32, bounds);
    }

    /// `GameRenderer`'s particle passes: the lit layer, then the others (`renderLit`, `render`), with the camera's
    /// billboard vectors and the light of each cell (a cell whose chunk is not loaded has none).
    fn render_particles(&mut self, ctx: &mut Ctx, cam: (f64, f64, f64), partial: f32) {
        let view = crate::particles::fx::ViewVectors::from_angles(self.view_angles().0, self.view_angles().1, self.perspective == 2);
        let dimension = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let table = crate::sky::brightness_table(dimension);
        let atlas = self.atlas.clone();
        let atlas_tex = self.renderer.atlas_id();
        // taken out while the light of the cells is read from the game
        let mut pm = std::mem::take(&mut self.particles);
        if pm.layer_has(1) {
            // SOD-8: the block particles sample the blocks atlas (the GL texture here; the terrain's image for the native pass was made current with the
            // frame's first terrain pass)
            crate::anim_lazy::use_gl_mask(self.particle_sprites);
        }
        pm.settings.camera = cam;
        // ATM-2 (not vanilla): the atmosphere's particles ride with the frame's (nothing at all while it is idle, the default)
        if self.atmos.active() {
            if let Some(w) = self.world.as_ref() {
                let this = &*self;
                let light = |x: i32, y: i32, z: i32| this.light_color(x, y, z);
                let frustum = crate::gfx_options::particle_culling().then(crate::frustum::Frustum::current);
                pm.content = this.atmos.draw_list(partial, cam, w, &this.colors, &light, frustum.as_ref());
                pm.content_atlas = this.atmos.atlas();
            }
        }
        if pm.sink.wants_view() {
            // the native Vulkan pass cannot read the GL state: it gets the world camera, the fog and the lightmap as the terrain does
            let (proj, model_view) = crate::cam_matrix::matrices();
            // (TAAU: the particles are drawn with the jitter of the rest of the world)
            let proj = crate::taau::project(proj);
            pm.sink.set_view(&crate::terrain_sink::ViewState { proj, model_view, fog: self.fog_state.get(), lightmap: self.lightmap_pixels });
        }
        {
            let this = &*self;
            let light = |x: i32, y: i32, z: i32| -> Option<(i32, f32)> {
                this.chunk_at(x >> 4, z >> 4)?;
                // (GFXFIX-3: the cell's centre, raised by the dynamic lights; the particles' cache keeps it for the tick)
                Some((crate::dyn_lights::raise(this.light_color(x, y, z), [f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5]), table[this.raw_brightness(x, y, z).clamp(0, 15) as usize]))
            };
            pm.render_lit(ctx, &atlas, partial, view, &light);
            pm.render(ctx, &atlas, atlas_tex, partial, view, &light);
        }
        self.particles = pm;
    }

    /// GFXFIX-3 (`dynamic_lights`, not vanilla): the frame's light sources (`dyn_lights.rs`), picked up and handed to the native terrain (the vertex shader's
    /// term) and to the CPU lightmap hooks (models, hand, particles). Nothing happens with the option off, under GL or with `terrain_path=emulated`.
    fn update_dyn_lights(&mut self, ctx: &Ctx, cam: (f64, f64, f64), partial: f32, frustum: &Frustum) {
        use crate::dyn_lights as dl;
        let vulkan = crate::vk_backend::terrain_active();
        let mode = if vulkan { dl::effective_mode() } else { dl::Mode::Off };
        // (LIGHT-HELMET: with `dynamic_lights` off the helmet cones are still gathered while the world runs Illumination: on a server that is the
        // SERVER's setting (announced in `MCRS|Ext`), in a single-player world the `illumination_enchant` switch the world was opened with)
        let cones = vulkan && mc_core::illum::active();
        if mode == dl::Mode::Off && !cones {
            if dl::active() {
                dl::set_frame(&[]);
            }
            dl::set_curve(dl::Curve::LINEAR);
            self.renderer.set_dyn_lights(&[]);
            return;
        }
        // (the strength below 100 % shapes the points' light as a curve, `dl::Curve`; a test's lights keep the lines they were placed with)
        dl::set_curve(if mode == dl::Mode::Off || dl::forced_probe().is_some() { dl::Curve::LINEAR } else { dl::Curve::for_strength(dl::strength()) });
        // (a test's lights are used as they are: they are placed to be, or not to be, near the camera)
        let picked = crate::frame_log::span("dynlight", || match dl::forced_probe() {
            Some(dl::Probe::Cone(level)) => {
                let (yaw, pitch) = self.view_angles();
                dl::cone_source(level, [cam.0, cam.1, cam.2], yaw, pitch).into_iter().collect()
            }
            Some(p) => dl::probe_sources(p, cam),
            None => {
                let mut all = if mode == dl::Mode::Off { Vec::new() } else { dl::scale_strength(self.dyn_light_sources(mode, cam, partial), dl::strength()) };
                if cones {
                    all.extend(self.helmet_cones(cam, partial));
                }
                let max = if mode == dl::Mode::Off { dl::CONE_ONLY_MAX } else { mode.max_lights() };
                dl::select(all, cam, f64::from(ctx.options.render_distance_blocks()), max, &|lo, hi| frustum.is_visible(cam, lo, hi))
            }
        });
        if !picked.is_empty() {
            dl::FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            dl::LIGHTS.fetch_add(picked.len() as u64, std::sync::atomic::Ordering::Relaxed);
        }
        dl::set_frame(&picked);
        crate::flight::stage_add(crate::flight::Stage::DynLights, picked.len() as u64);
        self.renderer.set_dyn_lights(&picked);
    }

    /// LIGHT-HELMET: the cones of the Illumination helmets in sight of the game, the other players' (from their armour and head) and the own (from the
    /// own armour and the camera). Interpolated with `partial` (a cone follows a turning head). A viewed scene has no wearers but the ones it lists.
    fn helmet_cones(&self, cam: (f64, f64, f64), partial: f32) -> Vec<crate::dyn_lights::Source> {
        use crate::dyn_lights as dl;
        let mut out = Vec::new();
        let mut take = |e: &mc_core::entity::Entity| out.extend(dl::entity_cone(e, Some(partial)));
        match (self.remote.as_ref(), self.world.as_ref()) {
            (Some(r), _) => r.net.entities.iter().for_each(&mut take),
            (None, None) => self.scene_entities.iter().for_each(&mut take),
            (None, Some(w)) => w.entity_map.values().for_each(&mut take),
        }
        let level = mc_core::illum::level_of(self.player.borrow().inv.armor[3].as_ref());
        if level > 0 {
            // (the first person camera is the eye and looks where the view looks; in the third person views the body's eye and its own look)
            let own = if self.perspective == 0 {
                let (yaw, pitch) = self.view_angles();
                dl::cone_source(level, [cam.0, cam.1, cam.2], yaw, pitch)
            } else {
                dl::cone_source(level, [self.pos.0, self.pos.1, self.pos.2], self.yaw, self.pitch)
            };
            out.extend(own);
        }
        out
    }

    /// Every light source the game holds: the entities of the live world, the server's table or the viewed scene (the dropped items, the players' held items,
    /// the burning and the fireballs), and the own player (the hand's stack, burning).
    fn dyn_light_sources(&self, mode: crate::dyn_lights::Mode, cam: (f64, f64, f64), partial: f32) -> Vec<crate::dyn_lights::Source> {
        use crate::dyn_lights as dl;
        let interp = (mode == dl::Mode::Fancy).then_some(partial);
        let mut out = Vec::new();
        let mut take = |e: &mc_core::entity::Entity| {
            let level = dl::entity_level(e);
            if level > 0 {
                out.push(dl::Source::point(dl::entity_position(e, interp), level as f32));
            }
        };
        match (self.remote.as_ref(), self.world.as_ref()) {
            (Some(r), _) => r.net.entities.iter().for_each(&mut take),
            (None, None) => self.scene_entities.iter().for_each(&mut take),
            (None, Some(w)) => w.entity_map.values().for_each(&mut take),
        }
        // the own player: the item in the hand, or a fire (the body, or a scene's `fire=1`)
        let burning = self.body.as_ref().is_some_and(|b| dl::base_on_fire(&b.base)) || self.scene_hand.is_some_and(|h| h.fire);
        let held = self.hand.item.as_ref().map_or(0, |s| dl::item_level(s.id));
        let own = if burning { dl::FIRE_LEVEL } else { held };
        if own > 0 {
            let eye = if interp.is_some() { cam } else { self.pos };
            // (the hand's light is at the eye; a third person view puts the body there)
            let at = if self.perspective == 0 { [eye.0, eye.1, eye.2] } else { [self.pos.0, self.pos.1, self.pos.2] };
            out.push(dl::Source::point(at, own as f32));
        }
        out
    }

    /// `GameRenderer.setupClearColor(tickDelta)`: the fog colour of this frame from the sky, the dimension's fog,
    /// the sunrise, the weather, the camera's liquid, the smoothed fog brightness and the depth below y 32.
    fn setup_clear_color(&mut self, ctx: &Ctx, env: &crate::sky::SkyEnv, cam: (f64, f64, f64), partial: f32) {
        let var4 = 1.0f32 / (4.0 - ctx.options.fog_preset_f());
        let var19 = 1.0 - (var4 as f64).powf(0.25) as f32;
        let [var6, var7, var8] = env.sky_color(partial);
        let [mut r, mut g, mut b] = env.fog_color(partial);
        if ctx.options.sky_preset() < 2 {
            let dir = if math_helper::sin(env.sun_angle(partial)) > 0.0 { -1.0f64 } else { 1.0 };
            // the look vector's x (LivingEntity.getLookVector) dotted with (+-1, 0, 0)
            let k = (std::f64::consts::PI / 180.0) as f32;
            let pi = std::f64::consts::PI as f32;
            let (view_yaw, view_pitch) = self.view_angles();
            let look_x = math_helper::sin(-view_yaw * k - pi) * -math_helper::cos(-view_pitch * k);
            let mut var11 = (look_x as f64 * dir) as f32;
            if var11 < 0.0 {
                var11 = 0.0;
            }
            if var11 > 0.0 {
                if let Some(var12) = env.sunrise_color(partial) {
                    var11 *= var12[3];
                    r = r * (1.0 - var11) + var12[0] * var11;
                    g = g * (1.0 - var11) + var12[1] * var11;
                    b = b * (1.0 - var11) + var12[2] * var11;
                }
            }
        }
        r += (var6 - r) * var19;
        g += (var7 - g) * var19;
        b += (var8 - b) * var19;
        let var20 = env.rain;
        if var20 > 0.0 {
            let var22 = 1.0 - var20 * 0.5;
            let var24 = 1.0 - var20 * 0.4;
            r *= var22;
            g *= var22;
            b *= var24;
        }
        let var23 = env.thunder;
        if var23 > 0.0 {
            let var25 = 1.0 - var23 * 0.5;
            r *= var25;
            g *= var25;
            b *= var25;
        }
        let liquid = self.liquid_inside(cam);
        if matches!(liquid, 8 | 9) {
            // (no respiration enchantment on the sandbox player)
            r = 0.02;
            g = 0.02;
            b = 0.2;
        } else if matches!(liquid, 10 | 11) {
            r = 0.6;
            g = 0.1;
            b = 0.0;
        }
        let var28 = self.last_fog_brightness + (self.fog_brightness - self.last_fog_brightness) * partial;
        r *= var28;
        g *= var28;
        b *= var28;
        let fog_size = if self.flat_world() { 1.0 } else { 0.03125 };
        // (WG-D6: the void darkening counts from the world's bottom, `min_y` = 0 in vanilla bounds: the deep band darkens towards its floor, not all of it black)
        let min_y = f64::from(self.bounds().min_y);
        // (EXT-DEPTHFOG: the option pulls the term towards 1; at 100 % it is vanilla's, untouched)
        let mut var14 = crate::depth_fog::scale((cam.1 - min_y) * fog_size, crate::gfx_options::depth_fog());
        // (Blindness: the fog colour fades with the time left, black while more than 20 ticks remain)
        if let Some(duration) = self.blindness_ticks() {
            if duration < 20 {
                var14 *= (1.0f32 - duration as f32 / 20.0f32) as f64;
            } else {
                var14 = 0.0;
            }
        }
        [r, g, b] = crate::depth_fog::darken([r, g, b], var14);
        if self.sky_darkness > 0.0 {
            let var30 = self.last_sky_darkness + (self.sky_darkness - self.last_sky_darkness) * partial;
            r = r * (1.0 - var30) + r * 0.7 * var30;
            g = g * (1.0 - var30) + g * 0.6 * var30;
            b = b * (1.0 - var30) + b * 0.6 * var30;
        }
        if let Some(scale) = self.night_vision_scale(partial) {
            let mut var17 = 1.0f32 / r;
            if var17 > 1.0f32 / g {
                var17 = 1.0f32 / g;
            }
            if var17 > 1.0f32 / b {
                var17 = 1.0f32 / b;
            }
            r = r * (1.0f32 - scale) + r * var17 * scale;
            g = g * (1.0f32 - scale) + g * var17 * scale;
            b = b * (1.0f32 - scale) + b * var17 * scale;
        }
        self.fog = [r, g, b];
        unsafe { gl::ClearColor(r, g, b, 0.0) };
    }

    /// `GameRenderer.setupFog(mode, tickDelta)`: linear fog over the render distance (mode -1: the sky's, from 0 to
    /// 0.8 of it), exp fog in liquids, radial (`GL_NV_fog_distance`) where the driver has it, shortened by darkness
    /// for a survival player; colour material on, as the original leaves it.
    /// The camera, fog and lightmap of the terrain passes for a sink that draws without a GL context (the native Vulkan terrain).
    fn set_terrain_view(&mut self) {
        if !self.renderer.wants_view() {
            return;
        }
        // (the pipeline's own matrices, not the CPU copy: the copy accumulates in `f64`, and the native pass replays the GL matrix stack's `f32` sums to
        // put every vertex where the display lists put it, VKDIFF. The read is the emulator's own state here, no wait for the GPU. The native
        // Vulkan terrain reads them on the emulator's side at this point of the command stream instead (EMU-RT2: no sync point with
        // `emu_thread`); its view's matrices are not used.)
        let (proj, model_view) = if crate::vk_backend::terrain_active() && crate::vk_backend::snapshot_camera() {
            ([0.0; 16], [0.0; 16])
        } else {
            crate::cam_matrix::read_gl()
        };
        self.renderer.set_view(crate::terrain_sink::ViewState { proj, model_view, fog: self.fog_state.get(), lightmap: self.lightmap_pixels });
    }

    /// DEEP-FOG-EDGE: `target` (the void clamp for this camera) as a share of `normal`, moved towards over `depth_fog::EASE_SECS` of real time since the
    /// last call (it snaps when the last call was long ago: a new world, a menu, a teleport that the depth ramp already covers).
    fn eased_void_far(&self, normal: f32, target: f32) -> f32 {
        if normal <= 0.0 {
            return target;
        }
        let want = (target / normal).clamp(0.0, 1.0);
        let now = std::time::Instant::now();
        let cur = match self.void_fog_ease.get() {
            Some((r, t)) if now.duration_since(t).as_secs_f32() < 0.5 => crate::depth_fog::ease_step(r, want, now.duration_since(t).as_secs_f32().min(0.1)),
            _ => want,
        };
        self.void_fog_ease.set(Some((cur, now)));
        normal * cur
    }

    fn setup_fog(&self, ctx: &Ctx, mode: i32, cam: (f64, f64, f64)) {
        let creative = self.player.borrow().creative;
        let [r, g, b] = self.fog;
        unsafe {
            gl::Fogfv(gl::FOG_COLOR, [r, g, b, 1.0].as_ptr());
            gl::Normal3f(0.0, -1.0, 0.0);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
        let liquid = self.liquid_inside(cam);
        // what the calls below set, kept for a sink that cannot read the GL state (`terrain_view`)
        let mut rec: (crate::terrain_sink::FogKind, f32, f32, f32);
        // (the GL context's `GL_NV_fog_distance`, asked where the original asks: no GL call of its own is added)
        let mut nv_radial = false;
        if let Some(duration) = self.blindness_ticks() {
            // Blindness: linear fog from a quarter of 5 blocks to 5 (opening up over the last second to the render distance)
            let mut var6 = 5.0f32;
            if duration < 20 {
                var6 = 5.0f32 + (self.fog_far_blocks(ctx) as f32 - 5.0f32) * (1.0f32 - duration as f32 / 20.0f32);
            }
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::LINEAR as i32);
                if mode < 0 {
                    gl::Fogf(gl::FOG_START, 0.0);
                    gl::Fogf(gl::FOG_END, var6 * 0.8);
                    rec = (crate::terrain_sink::FogKind::Linear, 0.0, var6 * 0.8, 0.0);
                } else {
                    gl::Fogf(gl::FOG_START, var6 * 0.25);
                    gl::Fogf(gl::FOG_END, var6);
                    rec = (crate::terrain_sink::FogKind::Linear, var6 * 0.25, var6, 0.0);
                }
                if render_gl::has_nv_fog_distance() {
                    gl::Fogi(render_gl::FOG_DISTANCE_MODE_NV, render_gl::EYE_RADIAL_NV as i32);
                    nv_radial = true;
                }
            }
        } else if matches!(liquid, 8 | 9) {
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::EXP as i32);
                gl::Fogf(gl::FOG_DENSITY, 0.1);
            }
            rec = (crate::terrain_sink::FogKind::Exp, 0.0, 0.0, 0.1);
        } else if matches!(liquid, 10 | 11) {
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::EXP as i32);
                gl::Fogf(gl::FOG_DENSITY, 2.0);
            }
            rec = (crate::terrain_sink::FogKind::Exp, 0.0, 0.0, 2.0);
        } else {
            // LOD L3 (not vanilla): while the distant terrain is drawn the fog of the real chunks moves out to where it ends, so the real chunks' edge is not
            // fogged (the sky's own fog, mode -1, stays on the render distance)
            // (it moves out over a second and a half when the distant terrain comes in or goes: `lod_draw::fog_ease`)
            let lod_fog = if mode >= 0 { crate::lod_draw::fog_extent() } else { None };
            let lod_ease = crate::lod_draw::fog_ease();
            let normal_far = lod_fog.map_or(self.fog_far_blocks(ctx) as f32, |e| {
                let vanilla = self.fog_far_blocks(ctx) as f32;
                vanilla + (vanilla.max(e) - vanilla) * lod_ease
            });
            let mut var10 = normal_far;
            let has_fog = !self.flat_world();
            if has_fog && !creative {
                let (x, z) = (cam.0.floor() as i32, cam.2.floor() as i32);
                let y = (cam.1 + (1.8f32 as f64 - 0.0) * 0.66 - 1.62f32 as f64).floor() as i32;
                let sky = (self.light_color(x, y, z) & 15728640) >> 20;
                // (WG-D6: counted from the world's bottom, as the clear colour's darkening is)
                let mut var11 = sky as f64 / 16.0 + (cam.1 - f64::from(self.bounds().min_y) + 4.0) / 32.0;
                if self.bounds().min_y < 0 && crate::depth_fog::deep_view() {
                    // (DEEP-FOG-EDGE, not vanilla; only a world with a Deep: the clamp of the bottom fog eases in over a few blocks of depth and a
                    // second or two instead of switching on at the line)
                    let target = crate::depth_fog::void_far_eased(normal_far, var11);
                    var10 = self.eased_void_far(normal_far, target);
                } else if var11 < 1.0 {
                    if var11 < 0.0 {
                        var11 = 0.0;
                    }
                    var11 *= var11;
                    let mut var9 = 100.0 * var11 as f32;
                    if var9 < 5.0 {
                        var9 = 5.0;
                    }
                    if var10 > var9 {
                        var10 = var9;
                    }
                }
            }
            // (EXT-DEPTHFOG: the option pulls the void clamp back towards the normal distance; 100 % keeps vanilla's value untouched)
            var10 = crate::depth_fog::fog_far(normal_far, var10, crate::gfx_options::depth_fog());
            // `fog_scale` (VK-D, not vanilla): the render-distance fog starts and ends at a multiple of its distance (1.0 changes nothing)
            var10 = crate::gfx_options::scaled_fog(var10, crate::gfx_options::fog_scale());
            // ATM-3 (not vanilla): a biome profile's haze brings the fog end closer, never beyond what the game's own fog (the Deep's void clamp
            // included) allows; with no profile at the camera (or the setting off) `var10` is untouched
            self.atmos_base_far.set(Some(var10));
            if let Some(s) = self.atmos.simple_fog(self.atmos_partial.get(), cam.1, var10) {
                var10 = s.far.min(var10);
            }
            // `Dimension.isFogThick`: the Nether and the End
            let thick = self.world.as_ref().is_some_and(|w| w.dimension != 0) || (self.world.is_none() && self.sky.dimension != 0);
            // `fog_mode` (VK-FOG, not vanilla): a preset start (OptiFine's "Fog Start"), no fog, or the custom curve (Vulkan only) for the overworld's
            // render-distance fog; the sky's fog (mode -1) and the thick fog stay the game's
            let plan = if mode < 0 || thick {
                crate::fog_options::FogPlan::Vanilla
            } else {
                crate::gfx_options::fog().plan(var10, crate::vk_backend::fog_curve_active())
            };
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::LINEAR as i32);
                if mode < 0 {
                    gl::Fogf(gl::FOG_START, 0.0);
                    gl::Fogf(gl::FOG_END, var10 * 0.8);
                    rec = (crate::terrain_sink::FogKind::Linear, 0.0, var10 * 0.8, 0.0);
                } else {
                    match plan {
                        crate::fog_options::FogPlan::Vanilla => {
                            // (the distant terrain: the fog starts at 75 % of its distance, PLAN section 5 `lod_fog` Far)
                            // (`lod_fog`: Far is that; Scaled keeps vanilla's start at a quarter of the distance, moved out with the end; Off moves the fog out of the world)
                            let (start, end) = if lod_fog.is_some() { crate::lod_cfg::fog_range(crate::lod_cfg::params().fog, var10, lod_ease) } else { (var10 * 0.25, var10) };
                            if end != var10 {
                                gl::Fogf(gl::FOG_START, start);
                                gl::Fogf(gl::FOG_END, end);
                                rec = (crate::terrain_sink::FogKind::Linear, start, end, 0.0);
                            } else if mode >= 0 && !thick && var10 > 0.0 && crate::vk_backend::fog_curve_active() && crate::smooth_sky::enabled() {
                                // (SMOOTH-SKIES, not vanilla: vanilla's ramp, eased into full fog over its last part: no corner at the world's far edge)
                                crate::smooth_sky::apply(start / var10);
                                gl::Fogi(gl::FOG_MODE, crate::fog_options::GL_FOG_MODE_CURVE as i32);
                                gl::Fogf(gl::FOG_START, 0.0);
                                gl::Fogf(gl::FOG_END, var10);
                                rec = (crate::terrain_sink::FogKind::Curve, 0.0, var10, 0.0);
                            } else {
                                gl::Fogf(gl::FOG_START, start);
                                gl::Fogf(gl::FOG_END, var10);
                                rec = (crate::terrain_sink::FogKind::Linear, start, var10, 0.0);
                            }
                        }
                        crate::fog_options::FogPlan::Linear { start, end } => {
                            gl::Fogf(gl::FOG_START, start);
                            gl::Fogf(gl::FOG_END, end);
                            rec = (crate::terrain_sink::FogKind::Linear, start, end, 0.0);
                        }
                        crate::fog_options::FogPlan::Off => {
                            // (linear fog over a range no world reaches: GL's factor is 1 everywhere)
                            let (start, end) = crate::fog_options::OFF_RANGE;
                            gl::Fogf(gl::FOG_START, start);
                            gl::Fogf(gl::FOG_END, end);
                            rec = (crate::terrain_sink::FogKind::Off, start, end, 0.0);
                        }
                        crate::fog_options::FogPlan::Curve => {
                            // (the Vulkan emulator's private fog mode; the curve itself is `render_vk::fog_curve`'s)
                            crate::smooth_sky::restore_user_curve();
                            gl::Fogi(gl::FOG_MODE, crate::fog_options::GL_FOG_MODE_CURVE as i32);
                            gl::Fogf(gl::FOG_START, 0.0);
                            gl::Fogf(gl::FOG_END, var10);
                            rec = (crate::terrain_sink::FogKind::Curve, 0.0, var10, 0.0);
                        }
                    }
                }
                if render_gl::has_nv_fog_distance() {
                    gl::Fogi(render_gl::FOG_DISTANCE_MODE_NV, render_gl::EYE_RADIAL_NV as i32);
                    nv_radial = true;
                }
                if thick {
                    gl::Fogf(gl::FOG_START, var10 * 0.05);
                    gl::Fogf(gl::FOG_END, var10.min(192.0) * 0.5);
                    rec = (crate::terrain_sink::FogKind::Linear, var10 * 0.05, var10.min(192.0) * 0.5, 0.0);
                }
            }
        }
        if mode < 0 {
            self.sky_fog_end.set(Some(rec.2));
        }
        self.fog_state.set(crate::terrain_sink::FogState {
            kind: rec.0,
            start: rec.1,
            end: rec.2,
            density: rec.3,
            color: [r, g, b],
            // `GL_FOG_DISTANCE_MODE_NV` is context state: once a call has set `GL_EYE_RADIAL_NV` it stays (the liquid branches above do not
            // set it, and a world that starts under water has never set it: the driver's default, the plain depth `|z|`, applies)
            radial: {
                if nv_radial {
                    NV_RADIAL_SET.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                NV_RADIAL_SET.load(std::sync::atomic::Ordering::Relaxed) && crate::vk_backend::radial_fog()
            },
        });
        unsafe {
            gl::Enable(gl::COLOR_MATERIAL);
            gl::ColorMaterial(gl::FRONT, gl::AMBIENT_AND_DIFFUSE);
        }
    }

    /// CLOUDS-FAR (not vanilla): the fade of the clouds when the option is on and the clouds are drawn at all (the overworld, `clouds` on).
    fn clouds_far_fade(&self, ctx: &Ctx, dimension: i32) -> Option<crate::clouds_far::Fade> {
        if !ctx.options.render_clouds || !crate::gfx_options::clouds() || dimension != 0 {
            return None;
        }
        crate::gfx_options::clouds_far().plan()
    }

    /// `GameRenderer.renderClouds`: fog on around the cloud layer.
    /// SOD-22b (`vk_sky_after_opaque`, clouds drawn before the terrain): the clouds' depth, the sky on the pixels it covers, the clouds' colour. The sky
    /// draws with the viewport's depth range `[0, 0]` under `GL_NOTEQUAL`: it reaches the pixels the clouds wrote (any depth but the cleared 0) and, as the
    /// original's sky does, writes no depth. The rest of the sky comes after the opaque terrain (`late_sky`).
    fn render_clouds_with_sky(&mut self, ctx: &mut Ctx, env: &crate::sky::SkyEnv, cam: (f64, f64, f64), partial: f32) {
        self.render_clouds(ctx, cam, partial, CloudPhase::Depth);
        self.setup_fog(ctx, -1, cam);
        unsafe { gl::DepthFunc(gl::NOTEQUAL) };
        crate::vk_backend::sky_depth_flat(true);
        self.sky_renderer.render_sky(ctx, env, self.pos.1, partial);
        crate::vk_backend::sky_depth_flat(false);
        unsafe { gl::DepthFunc(gl::LEQUAL) };
        if ctx.options.ambient_occlusion != 0 {
            // (as before the clouds in the original order, after the sky left it flat)
            unsafe { gl::ShadeModel(gl::SMOOTH) };
        }
        self.render_clouds(ctx, cam, partial, CloudPhase::Colour);
    }

    fn render_clouds(&mut self, ctx: &mut Ctx, cam: (f64, f64, f64), partial: f32, phase: CloudPhase) {
        // (`clouds`, VK-D: the Rust launcher's switch skips the whole layer, as the video option "Clouds: OFF" does)
        if !ctx.options.render_clouds || !crate::gfx_options::clouds() {
            return;
        }
        let env = self.sky_env(partial);
        // (CLOUDS-FAR: not under water, in lava or blind, where the fog hides the clouds as it did)
        let far = self.clouds_far_fade(ctx, env.dimension).filter(|_| self.blindness_ticks().is_none() && !matches!(self.liquid_inside(cam), 8..=11));
        unsafe { gl::PushMatrix() };
        self.setup_fog(ctx, 0, cam);
        unsafe { gl::Enable(gl::FOG) };
        if let Some(f) = far {
            // the clouds' own fog: it begins where the terrain's does and reaches the fog colour at the clouds' end, not at the render distance,
            // which would hide them (the fade's alpha takes them out from `f.start`)
            let was = self.fog_state.get();
            let start = if matches!(was.kind, crate::terrain_sink::FogKind::Linear) { was.start.min(f.start) } else { 0.0 };
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::LINEAR as i32);
                gl::Fogf(gl::FOG_START, start);
                gl::Fogf(gl::FOG_END, f.end);
            }
        }
        self.sky_renderer.render_clouds(ctx, &env, cam, self.render_ticks, partial, ctx.options.fancy_graphics, phase, far);
        unsafe { gl::Disable(gl::FOG) };
        self.setup_fog(ctx, 1, cam);
        unsafe { gl::PopMatrix() };
    }

    /// `Camera.getLiquidInside`: the block the camera is in, when a liquid (the block above it when the eye is over
    /// the liquid's surface).
    fn liquid_inside(&self, cam: (f64, f64, f64)) -> i32 {
        let o = self.camera_offset.get();
        let cam = (cam.0 + o.0, cam.1 + o.1, cam.2 + o.2);
        let (x, y, z) = (cam.0.floor() as i32, cam.1.floor() as i32, cam.2.floor() as i32);
        let at = |x: i32, y: i32, z: i32| -> (i32, i32) {
            if !self.y_in_world(y) {
                return (0, 0);
            }
            self.chunk_at(x >> 4, z >> 4).map_or((0, 0), |c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)))
        };
        let (mut id, meta) = at(x, y, z);
        if (8..=11).contains(&id) {
            let state = if meta >= 8 { 0 } else { meta };
            let var6 = (state + 1) as f32 / 9.0 - 0.11111111;
            let var7 = (y + 1) as f32 - var6;
            if cam.1 >= var7 as f64 {
                id = at(x, y + 1, z).0;
            }
        }
        id
    }

    /// `World.getRawBrightness(x, y, z, true)`: the sky light less the ambient darkness or the block light, the
    /// brightest neighbour for slabs, farmland and the two old stairs.
    fn raw_brightness(&self, x: i32, y: i32, z: i32) -> i32 {
        let dark = self.world.as_ref().map_or(self.sky.ambient_darkness, |w| w.ambient_darkness);
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        // (GP-3 C8: one function for this thread and the entity pool's workers)
        crate::entity_par::raw_brightness_in(|cx, cz| self.chunk_at(cx, cz), self.bounds(), dark, has_sky, x, y, z)
    }

    /// The smoothed fog brightness's target (`GameRenderer.tick`): the brightness of the camera's cell weighted by
    /// the render distance.
    fn fog_brightness_target(&self, ctx: &Ctx) -> f32 {
        let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
        let dim = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let cell = crate::sky::brightness_table(dim)[self.raw_brightness(x, y, z).clamp(0, 15) as usize];
        let far = (3.0 - ctx.options.fog_preset_f()) / 3.0;
        cell * (1.0 - far) + far
    }

    /// `WorldRenderer.renderMiningProgress` for one block: `BlockRenderer.renderMiningProgress` = the block's own `tesselateInWorld`
    /// (its `updateShape` bounds and shapes: a cake, a slab, stairs, a fence) with the `destroy_stage_N` sprite forced onto every face,
    /// uncolored, offset by the camera; a missing block is stone. Blended `(DST_COLOR, SRC_COLOR)` at alpha 0.5 with polygon offset.
    fn render_mining_progress(&self, cam: (f64, f64, f64), pos: (i32, i32, i32), stage: i32) {
        use crate::block_renderer::BlockView;
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let view = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let id = view.get_block(pos.0, pos.1, pos.2);
        let sprite = self.atlas.sprite(&format!("destroy_stage_{stage}"));
        let mut r = crate::block_renderer::BlockRenderer::new(&view, &self.atlas, &self.colors, self.fancy, self.ao);
        // (SOD-8: the block's own special renderer may sample any sprite)
        crate::anim_lazy::use_gl_all();
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::DST_COLOR, gl::SRC_COLOR);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
            gl::Color4f(1.0, 1.0, 1.0, 0.5);
            gl::PushMatrix();
            gl::Enable(gl::ALPHA_TEST);
            gl::PolygonOffset(-3.0, -3.0);
            gl::Enable(gl::POLYGON_OFFSET_FILL);
        }
        r.tess.begin();
        r.tess.offset(-cam.0, -cam.1, -cam.2);
        r.tess.uncolored();
        r.set_forced_sprite(Some(sprite));
        r.tesselate_in_world(if id > 0 { id } else { 1 }, pos.0, pos.1, pos.2);
        r.set_forced_sprite(None);
        r.tess.end();
        unsafe {
            gl::PolygonOffset(0.0, 0.0);
            gl::Disable(gl::POLYGON_OFFSET_FILL);
            gl::PopMatrix();
            gl::Disable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// GPU-TWIN-SKIP: how much of the sorted water's depth-only twin the frame needs: what `render_world` draws after the water with a depth test
    /// (`twin_skip`'s list; each condition is the draw's own early-out or wider). `rain` is the sky's `env.rain`, `outline` the box drawn after the
    /// water, `cracks` the cracks drawn.
    fn water_depth_need(&self, ctx: &Ctx, cam: (f64, f64, f64), rain: f32, outline: Option<[f64; 6]>, cracks: &[((i32, i32, i32), i32)]) -> crate::twin_skip::TwinNeed {
        let fancy = ctx.options.fancy_graphics;
        let consumers = crate::twin_skip::Consumers {
            // (TAAU reads every pixel's depth; the light overlay and the chunk borders are opt-in and not bounded here; the A/B switch)
            everywhere: crate::cp3_switch::off("twinskip")
                || crate::taau::active()
                || crate::gfx_options::current().light_overlay.on
                || (self.chunk_borders && self.debug),
            outline,
            cracks: cracks.iter().map(|&(p, _)| p).collect(),
            rain: (crate::weather::rain_alpha(rain, crate::gfx_options::weather_opacity()) > 0.0)
                .then(|| (self.pos, crate::weather::column_radius(fancy, crate::gfx_options::fast_rain()))),
            // (`render_clouds`' own switches; its dimension test is left to it: a sky without clouds only widens the twin)
            clouds: (cam.1 >= 128.0 && ctx.options.render_clouds && crate::gfx_options::clouds()).then(|| f64::from(crate::gfx_options::cloud_height())),
        };
        crate::twin_skip::plan(cam, self.camera_offset.get(), &consumers)
    }

    /// The box `renderBlockOutline` draws for the block at a cell (see `BlockRenderer::selection_box`); None for air.
    fn selection_box_at(&self, x: i32, y: i32, z: i32) -> Option<[f64; 6]> {
        use crate::block_renderer::BlockView;
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        // the world is borrowed immutably while drawing: read the blocks from the chunk map
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let view = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let id = view.get_block(x, y, z);
        if id <= 0 {
            return None;
        }
        Some(crate::block_renderer::BlockRenderer::new(&view, &self.atlas, &self.colors, self.fancy, self.ao).selection_box(id, x, y, z))
    }

    /// `Minecraft.targetEntity` of this frame (`GameRenderer.pick`): the living entity under the crosshair, by entity id. The ray
    /// starts at the camera entity's eyes (`cam`) and looks along its angles between the last tick's and the current ones.
    fn name_target(&self, cam: (f64, f64, f64), partial: f32) -> Option<u64> {
        let pick = crate::name_target::Pick {
            origin: cam,
            yaw: self.last_yaw + (self.yaw - self.last_yaw) * partial,
            pitch: self.last_pitch + (self.pitch - self.last_pitch) * partial,
            extended_reach: self.player.borrow().creative,
            block_distance: self.target.map(|h| {
                let p = (h.x as f64 + h.fx as f64, h.y as f64 + h.fy as f64, h.z as f64 + h.fz as f64);
                ((p.0 - cam.0).powi(2) + (p.1 - cam.1).powi(2) + (p.2 - cam.2).powi(2)).sqrt()
            }),
            vehicle: self.remote.as_ref().and_then(|r| r.vehicle).map(|v| v as u64),
        };
        match self.remote.as_ref() {
            Some(r) => crate::name_target::targeted(r.net.entities.map.iter().filter(|(_, e)| !e.hidden).map(|(id, e)| (*id as u64, &e.entity)), &pick),
            None if self.world.is_none() => crate::name_target::targeted(self.scene_entities.iter().map(|e| (e.base().id, e)), &pick),
            None => None,
        }
    }

    /// The entities: falling blocks as cubes, everything else through `entity_render` (the vanilla renderers and models).
    fn render_entities(&self, ctx: &mut Ctx, cam: (f64, f64, f64), partial: f32) {
        use mc_core::entity::Entity;
        // Entity.getLightLevel: floor(y - eyeHeight + (maxY - minY) * 0.66) (eyeHeight is vanilla's yOffset)
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let cells = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let light = |b: &mc_core::entity::EntityBase| -> i32 {
            use crate::block_renderer::BlockView;
            let (x, y, z) = crate::entity_render::light_cell(b);
            // (GFXFIX-3: the dynamic lights raise the block part at the box's centre; the identity while there are none)
            crate::dyn_lights::raise(cells.light_color(x, y, z, 0), [b.x, (b.shape.min_y + b.shape.max_y) * 0.5, b.z])
        };
        // `World.getLightColor(x, y, z, 0)` (a painting's tiles)
        let light_at = |x: i32, y: i32, z: i32| -> i32 {
            use crate::block_renderer::BlockView;
            crate::dyn_lights::raise(cells.light_color(x, y, z, 0), [x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5])
        };
        let block = |x: i32, y: i32, z: i32| -> i32 {
            use crate::block_renderer::BlockView;
            cells.get_block(x, y, z)
        };
        let vehicle = |id: u64| -> Option<(f32, f32)> {
            use mc_core::entity::Entity;
            match self.entity_by_id(id)? {
                Entity::PathMob(m) => Some((m.living.last_body_yaw, m.living.body_yaw)),
                Entity::Bat(m) => Some((m.living.last_body_yaw, m.living.body_yaw)),
                Entity::Player(p) => Some((p.living.last_body_yaw, p.living.body_yaw)),
                _ => None,
            }
        };
        let raw = |x: i32, y: i32, z: i32| -> i32 { self.raw_brightness(x, y, z) };
        let dimension = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let table = crate::sky::brightness_table(dimension);
        let brightness = |x: i32, y: i32, z: i32| -> f32 { table[self.raw_brightness(x, y, z).clamp(0, 15) as usize] };
        // the block (id, metadata) at a cell: the rails a minecart snaps to
        let block_meta = |x: i32, y: i32, z: i32| -> (i32, i32) {
            if !self.y_in_world(y) {
                return (0, 0);
            }
            self.chunk_at(x >> 4, z >> 4).map_or((0, 0), |c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)))
        };
        // `Entity.getBrightness`: the dimension's brightness table at the entity's cell
        let entity_brightness = |b: &mc_core::entity::EntityBase| -> f32 {
            let (x, y, z) = crate::entity_render::light_cell(b);
            if self.chunk_at(x >> 4, z >> 4).is_none() {
                return 0.0;
            }
            table[self.raw_brightness(x, y, z).clamp(0, 15) as usize]
        };
        let crystal = |id: u64| -> Option<(f64, f64, f64, i32)> {
            // (a server game: the crystals the server told about)
            let e = match self.remote.as_ref() {
                Some(r) => r.net.entities.map.get(&(id as i32)).map(|r| &r.entity),
                None => self.world.as_ref()?.entity_map.get(&id),
            };
            match e {
                Some(Entity::Crystal(c)) => Some((c.base.x, c.base.y, c.base.z, c.render_ticks)),
                _ => None,
            }
        };
        // `MobEntity.getLeashHolder()`: a knot, another player, or the local player
        let holder = |id: u64| -> Option<crate::entity_render::LeashHolder> {
            use crate::entity_render::LeashHolder;
            // (`PlayerEntity.getEyeHeight()` is 0.12, `RemoteClientPlayerEntity.getEyeHeight()` 1.82)
            let of_player = |p: &mc_core::entity::PlayerEntity, eye_height: f32| -> LeashHolder {
                let b = &p.base;
                LeashHolder { last: (p.living.last_x, p.living.last_y, p.living.last_z), pos: (b.x, b.y, b.z), angles: (p.living.last_yaw, b.yaw, p.living.last_pitch, p.living.pitch), eye_height, decoration: false }
            };
            let of = |e: &Entity, remote: bool| -> LeashHolder {
                let b = e.base();
                match e {
                    Entity::PathMob(m) => LeashHolder { last: (m.living.last_x, m.living.last_y, m.living.last_z), pos: (b.x, b.y, b.z), angles: (m.living.last_yaw, b.yaw, m.living.last_pitch, m.living.pitch), eye_height: m.living.eye_height(b), decoration: false },
                    Entity::Bat(m) => LeashHolder { last: (m.living.last_x, m.living.last_y, m.living.last_z), pos: (b.x, b.y, b.z), angles: (m.living.last_yaw, b.yaw, m.living.last_pitch, m.living.pitch), eye_height: m.living.eye_height(b), decoration: false },
                    Entity::Player(p) => of_player(p, if remote { 1.82 } else { 0.12 }),
                    Entity::Hanging(_) => LeashHolder { last: (b.prev_x, b.prev_y, b.prev_z), pos: (b.x, b.y, b.z), angles: (0.0, b.yaw, 0.0, 0.0), eye_height: 0.0, decoration: true },
                    _ => LeashHolder { last: (b.prev_x, b.prev_y, b.prev_z), pos: (b.x, b.y, b.z), angles: (0.0, b.yaw, 0.0, 0.0), eye_height: 0.0, decoration: false },
                }
            };
            // (a viewed scene: its frozen entities)
            if self.remote.is_none() && self.world.is_none() {
                return self.scene_entities.iter().find(|e| e.base().id == id).map(|e| of(e, true));
            }
            match self.remote.as_ref() {
                Some(r) => {
                    if Some(id as i32) == r.net.entities.own_id {
                        // the local player: the body, interpolated by the camera's own angles
                        return self.body.as_ref().map(|b| of_player(b, 0.12));
                    }
                    r.net.entities.map.get(&(id as i32)).map(|e| of(&e.entity, true))
                }
                None => self.world.as_ref()?.entity_map.get(&id).map(|e| of(e, false)),
            }
        };
        // `FishingBobberEntity.thrower`: a player of the table, the local player, or (a viewed scene) one of its entities / the camera's
        // own player (id 0)
        let thrower = |id: u64| -> Option<crate::entity_render::BobberThrower> {
            use crate::entity_render::BobberThrower;
            let of_player = |p: &mc_core::entity::PlayerEntity, local: bool| BobberThrower {
                local,
                last: (p.living.last_x, p.living.last_y, p.living.last_z),
                pos: (p.base.x, p.base.y, p.base.z),
                angles: (p.living.last_yaw, p.base.yaw, p.living.last_pitch, p.living.pitch),
                body: (p.living.last_body_yaw, p.living.body_yaw),
                attack: (p.living.last_attack_animation_progress, p.living.attack_animation_progress),
                // (`RemoteClientPlayerEntity.getEyeHeight()`; the local player's is not read)
                eye_height: 1.82,
            };
            if self.remote.is_none() && self.world.is_none() {
                if id == 0 {
                    // (the oracle's pin: `lastYaw` and `lastX / Y / Z` as the scene gave them, after the range checks of its ticks)
                    let Entity::Player(mut p) = crate::scene_entities::own_player_at((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch), (self.last_yaw, self.last_pitch), self.prev) else { return None };
                    if let Some(h) = self.scene_hand {
                        (p.living.last_attack_animation_progress, p.living.attack_animation_progress) = (h.swing, h.swing);
                    }
                    return Some(of_player(&p, true));
                }
                return match self.scene_entities.iter().find(|e| e.base().id == id)? {
                    Entity::Player(p) => Some(of_player(p, false)),
                    _ => None,
                };
            }
            match self.remote.as_ref() {
                Some(r) => {
                    if Some(id as i32) == r.net.entities.own_id {
                        return self.body.as_ref().map(|b| of_player(b, true));
                    }
                    match &r.net.entities.map.get(&(id as i32))?.entity {
                        Entity::Player(p) => Some(of_player(p, false)),
                        _ => None,
                    }
                }
                None => None,
            }
        };
        // `bp_rod_pull`: the hook point of the entity a bobber is hooked to (80 % of its height, as the server places the bobber), interpolated by the
        // same partial tick as the entity itself is drawn with
        let hooked = |id: u64| -> Option<(f64, f64, f64)> {
            let at = |e: &Entity| {
                let b = e.base();
                let last = match e {
                    Entity::PathMob(m) => (m.living.last_x, m.living.last_y, m.living.last_z),
                    Entity::Bat(m) => (m.living.last_x, m.living.last_y, m.living.last_z),
                    Entity::Player(p) => (p.living.last_x, p.living.last_y, p.living.last_z),
                    _ => (b.prev_x, b.prev_y, b.prev_z),
                };
                let t = partial as f64;
                Some((last.0 + (b.x - last.0) * t, last.1 + (b.y - last.1) * t + b.height as f64 * 0.8, last.2 + (b.z - last.2) * t))
            };
            if self.remote.is_none() && self.world.is_none() {
                return self.scene_entities.iter().find(|e| e.base().id == id).and_then(at);
            }
            match self.remote.as_ref() {
                Some(r) => r.net.entities.map.get(&(id as i32)).and_then(|e| at(&e.entity)),
                None => self.world.as_ref()?.entity_map.get(&id).and_then(at),
            }
        };
        let map = |id: i32| self.world.as_ref().and_then(|w| w.maps.get(&id));
        // `FallingBlockRenderer`'s tesselation over the world around the entity
        let falling = |id: i32, meta: i32, x: i32, y: i32, z: i32| {
            crate::block_renderer::BlockRenderer::new(&cells, &self.atlas, &self.colors, self.fancy, self.ao).render_falling_block(id, meta, x, y, z);
        };
        // `rod_fix` (not vanilla): the first person line leaves the tip of the rod in the hand (the models report their own)
        if crate::rod_fix::enabled() {
            let local = if self.remote.is_none() && self.world.is_none() { Some(0u64) } else { self.remote.as_ref().and_then(|r| r.net.entities.own_id).map(|id| id as u64) };
            if let Some(id) = local {
                let (fov, hand_fov) = (self.camera_fov(ctx, cam, partial, true), self.camera_fov(ctx, cam, partial, false));
                if let Some(eye) = self.first_person_rod_tip(ctx, partial, fov, hand_fov) {
                    crate::rod_fix::set_tip(id, eye);
                }
            }
        }
        let billboard = self.billboard_angles(partial);
        let target = self.name_target(cam, partial);
        let view = crate::entity_render::View {
            cam,
            partial,
            yaw: billboard.0,
            pitch: billboard.1,
            fancy: ctx.options.fancy_graphics,
            light: &light,
            light_at: &light_at,
            shadow_block: &block,
            raw_brightness: &raw,
            shadow_brightness: &brightness,
            block: &block_meta,
            brightness: &entity_brightness,
            crystal: &crystal,
            holder: &holder,
            atlas: Some(&self.atlas),
            atlas_id: self.renderer.atlas_id(),
            display_gui: !self.hide_gui || self.scene_name_tags,
            camera: self.pos,
            target,
            vehicle: &vehicle,
            map: &map,
            falling: &falling,
            perspective: self.perspective,
            thrower: &thrower,
            hooked: &hooked,
        };
        // `culler`: the planes of the camera's matrices as they stand (the CPU copy of the world camera: no read-back)
        let frustum = Frustum::current();
        // the occlusion culling (not vanilla, invisible: `occlusion`): what the terrain pass drew in front of an entity hides it
        let occlusion = self.occlusion_query(ctx, cam, &frustum);
        // (C4: the frame's item frames and paintings, drawn and skipped: the flight recorder's `hang_drawn` / `hang_skipped`)
        let (hang_drawn, hang_skipped) = (std::cell::Cell::new(0u32), std::cell::Cell::new(0u32));
        // (CULL-FARM: the drawn entities no culling judges: not a mob, not hanging)
        let ent_other = std::cell::Cell::new(0u32);
        // (GP-3 C8, `entity_parallel`: the commands of the plain mobs are made by worker threads and queued here, in the order the entities are drawn)
        let par = {
            crate::entity_par::Frame::new(crate::entity_par::FrameSetup {
                chunks,
                has_sky,
                dark: self.world.as_ref().map_or(self.sky.ambient_darkness, |w| w.ambient_darkness),
                bounds: self.bounds(),
                dimension,
                cam,
                partial,
                yaw: billboard.0,
                pitch: billboard.1,
                fancy: ctx.options.fancy_graphics,
                display_gui: view.display_gui,
                camera: self.pos,
                target,
                perspective: self.perspective,
                tess_offset: ctx.tess.current_offset(),
            })
        };
        let flush = |ctx: &mut Ctx| {
            if let Some(p) = par.as_ref() {
                p.flush(ctx, &view);
            }
        };
        let draw = |ctx: &mut Ctx, e: &Entity| {
            // (TAAU, not vanilla: the entity's screen rectangle, where the history is not used)
            crate::taau::note_entity(e, partial);
            // (PERF-ENT-FARM: hidden with its shadow, and a renderer that leaves nothing behind: not drawn at all, not even dry)
            let verdict = occlusion.as_ref().map_or(crate::occlusion::Verdict::Draw, |q| q.verdict(e, partial, view.target));
            let hanging = matches!(e, Entity::Hanging(h) if !matches!(h.kind, mc_core::entity::HangingKind::LeashKnot));
            if hanging {
                let n = if verdict == crate::occlusion::Verdict::Skip { &hang_skipped } else { &hang_drawn };
                n.set(n.get() + 1);
            }
            if verdict == crate::occlusion::Verdict::Skip {
                crate::flight::stage_add(crate::flight::Stage::EntSkip, 1);
                return;
            }
            if verdict == crate::occlusion::Verdict::Dry {
                // (hidden: drawn without its model parts; everything else the renderer does it still does)
                crate::flight::stage_add(crate::flight::Stage::EntDry, 1);
                flush(ctx);
                crate::entity_model::with_dry(|| crate::entity_render::render_entity(ctx, e, &view));
            } else if crate::occlusion_audit::enabled() && crate::occlusion::entity_bounds(e, partial).is_some() {
                // (the audit: does the dry draw of this entity leave the GL state as the real one?)
                flush(ctx);
                crate::entity_render::audit_reset();
                crate::entity_model::with_dry(|| crate::entity_render::render_entity(ctx, e, &view));
                let dry = crate::occlusion_audit::snapshot();
                crate::entity_render::audit_reset();
                crate::entity_render::render_entity(ctx, e, &view);
                crate::occlusion_audit::report(&crate::occlusion::describe(e), &dry, &crate::occlusion_audit::snapshot());
            } else {
                crate::flight::stage_add(crate::flight::Stage::EntWet, 1);
                if !matches!(e, Entity::PathMob(_) | Entity::Bat(_) | Entity::Hanging(_)) {
                    ent_other.set(ent_other.get() + 1);
                }
                if let Some(p) = par.as_ref() {
                    if p.offer(ctx, &view, e, (view.light)(e.base())) {
                        return;
                    }
                    p.flush(ctx, &view);
                }
                crate::entity_render::render_entity(ctx, e, &view);
            }
        };
        let Some(w) = self.world.as_ref() else {
            // a viewed scene: its frozen entities
            crate::entity_render::begin();
            // a `view=` scene: the camera's own player (the first entity of the world's list), drawn from the third person views
            if self.perspective != 0 && self.scene_hand.is_none_or(|h| h.sleep.is_none()) {
                let mut e = match self.scene_body.as_ref() {
                    Some(b) => Entity::Player(b.clone()),
                    None => crate::scene_entities::own_player_at((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch), (self.last_yaw, self.last_pitch), self.prev),
                };
                // a scene bobber thrown by the camera's player (`thrower=me`): its `fishingBobber` (the model holds a stick)
                if let Entity::Player(p) = &mut e {
                    // (`rideme=<N>`: it sits on that entity)
                    p.base.vehicle = self.scene_ride;
                    // (`fire=1`: `setOnFireFor(100)`, the player burns: the flames of `Render.doRenderShadowAndFire`)
                    if self.scene_hand.is_some_and(|h| h.fire) {
                        p.base.on_fire_timer = 2000;
                    }
                    // (`swing=<progress>`: the arm's swing, pinned as the last and the current value)
                    if let Some(h) = self.scene_hand {
                        (p.living.last_attack_animation_progress, p.living.attack_animation_progress) = (h.swing, h.swing);
                    }
                    // (`hand=<id>` gave the item: the first hotbar slot, which is selected)
                    if let Some((id, dmg)) = self.scene_hand.and_then(|h| h.item).filter(|i| i.0 > 0) {
                        p.selected_slot = 0;
                        p.inventory.items[0] = Some(mc_core::item::ItemStack::new(id, 1, dmg));
                    }
                    p.fish_hook =self.scene_entities.iter().find(|e| matches!(e, Entity::Bobber(b) if b.thrower == 0)).map(|e| e.base().id);
                }
                crate::entity_render::set_camera_entity(true);
                crate::entity_render::render_entity(ctx, &e, &view);
                crate::entity_render::set_camera_entity(false);
            }
            static DUMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            let dump = std::env::var_os("MC_SCENE_DUMP").is_some() && !DUMPED.swap(true, std::sync::atomic::Ordering::Relaxed);
            // (a scene's players are the original's `RemoteClientPlayerEntity`s: `viewDistanceScaling` 10)
            self.with_culler(cam, &frustum, true, |cull| {
                if let Some(q) = occlusion.as_ref() {
                    q.group_entities(self.scene_entities.iter().filter(|e| cull.is_drawn(e)), partial, view.target);
                }
                for e in &self.scene_entities {
                    if dump {
                        let b = e.base();
                        eprintln!("e{} light {} pos {} {} {} ticks {}", b.id, light(b), b.x, b.y, b.z, b.ticks);
                    }
                    if cull.is_drawn(e) {
                        draw(ctx, e);
                    }
                }
                flush(ctx);
            });
            // a `sleep=` scene: the camera's own player in its bed (drawn when the camera sleeps)
            if let Some(bed) = self.scene_hand.and_then(|h| h.sleep) {
                let e = crate::scene_entities::sleeping_player((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch), bed);
                if camera_entity_in_frustum(e.base(), cam) {
                    crate::entity_render::set_camera_entity(true);
                    crate::entity_render::render_entity(ctx, &e, &view);
                    crate::entity_render::set_camera_entity(false);
                }
            }
            crate::entity_render::render_translucent_skins(ctx, &view);
            crate::entity_render::end();
            if let Some(q) = occlusion.as_ref() {
                crate::frame_log::count("#occ_tested", q.tested.get() as u64);
                crate::frame_log::count("#occ_culled", q.culled.get() as u64);
            }
            return;
        };
        // Face culling is on here: `render_world` enables it before the sky, and the only code between that and this
        // call that switches it (the clouds, both paths) enables it again at its end; `render_pass` and the fog and
        // lighting calls never touch it. `glIsEnabled` is a driver sync point (it waited for the terrain's draw calls:
        // about 17 % of a flying frame, PERF.md round 3), so the state is no longer queried. Debug builds still check.
        let culling = true;
        #[cfg(debug_assertions)]
        debug_assert!(unsafe { gl::IsEnabled(gl::CULL_FACE) } != 0, "render_entities: face culling should be on");
        // `WorldRenderer.renderEntities`: the camera's own entity is drawn in the third person views and when it sleeps (the body, with
        // the sandbox's inventory) (through the same `culler.isVisible(shape)` as every entity: the 0.2 box under the pillow camera is
        // out of the view, so the body is never seen from inside)
        let draw_body = |ctx: &mut Ctx| {
            flush(ctx);
            if let Some(b) = self.body.as_ref().filter(|b| self.body_visible_of(b) && camera_entity_in_frustum(&b.base, cam)) {
                let mut copy = b.clone();
                copy.inventory = self.player.borrow().inv.clone();
                let e = Entity::Player(copy);
                crate::entity_render::set_camera_entity(true);
                crate::entity_render::render_entity(ctx, &e, &view);
                crate::entity_render::set_camera_entity(false);
            }
        };
        // (RAGDOLL, not vanilla: the frames of the limp bodies for this frame's draw)
        self.ragdoll.publish(view.partial);
        crate::entity_render::begin();
        // `WorldRenderer.renderEntities`: the global entities first (a lightning bolt, while it strikes: `shouldRender` is `stage >= 0`)
        for bolt in w.global_entities.iter().filter(|b| b.stage >= 0) {
            crate::entity_render::render_lightning_bolt(bolt, &view);
        }
        // a server game: the entities the server told about (interpolated between its packets), in `World.entities` order: the
        // order of their spawn packets, the local player where `setWorld` / `respawnPlayer` put it (first, unless it respawned).
        // The order is seen: a renderer's GL state reaches the entities after it (`renderStuckArrows` sets the lights again in its
        // player's model space; P7-12: the own body was drawn last and so took every arrow-stuck player's lights).
        let mut body_drawn = false;
        if let Some(r) = self.remote.as_ref() {
            let own_seq = r.net.entities.own_seq;
            self.with_culler(cam, &frustum, true, |cull| {
                let order = r.net.entities.draw_order();
                if let Some(q) = occlusion.as_ref() {
                    q.group_entities(order.iter().map(|re| &re.entity).filter(|e| cull.is_drawn(e)), partial, view.target);
                }
                for re in order {
                    if !body_drawn && re.seq > own_seq {
                        draw_body(ctx);
                        body_drawn = true;
                    }
                    if cull.is_drawn(&re.entity) {
                        draw(ctx, &re.entity);
                    }
                }
                flush(ctx);
            });
            if !body_drawn {
                draw_body(ctx);
                body_drawn = true;
            }
        }
        self.with_culler(cam, &frustum, false, |cull| {
            if let Some(q) = occlusion.as_ref().filter(|_| self.remote.is_none()) {
                q.group_entities(w.entities().filter(|e| !e.base().removed && cull.is_drawn(e)), partial, view.target);
            }
            for e in w.entities() {
                let b = e.base();
                if b.removed {
                    continue;
                }
                if cull.is_drawn(e) {
                    draw(ctx, e);
                }
            }
            flush(ctx);
        });
        // (the sandbox: its own body after its entities)
        if !body_drawn {
            draw_body(ctx);
        }
        flush(ctx);
        // the particles of picked-up entities (`EntityPickupParticle`: `ParticleManager.renderLit`, after `renderEntities`)
        self.render_pickups(ctx, &view, cam, partial);
        // (EXT-SKINA: the players' semi-transparent skin pixels, over everything the batch drew)
        crate::entity_render::render_translucent_skins(ctx, &view);
        crate::entity_render::end();
        if let Some(q) = occlusion.as_ref() {
            crate::frame_log::count("#occ_tested", q.tested.get() as u64);
            crate::frame_log::count("#occ_culled", q.culled.get() as u64);
            crate::frame_log::count("#entgraph_tested", q.graph_tested.get() as u64);
            crate::frame_log::count("#entgraph_culled", q.graph_culled.get() as u64);
            crate::frame_log::count("#ent_skip_tested", q.skip_tested.get() as u64);
            crate::frame_log::count("#ent_skipped", q.skipped.get() as u64);
            crate::frame_log::count("#ent_proofs", q.proofs.get() as u64);
            crate::frame_log::count("#ent_pending", q.asy_pending.get() as u64);
            crate::frame_log::count("#ent_ready", q.asy_ready.get() as u64);
            for (name, ns) in crate::cull_async::PARTS.iter().zip(crate::cull_async::take_main_ns()) {
                crate::frame_log::count(name, ns / 1000);
            }
            // (the proofs the worker made since the last frame: they cost this thread nothing)
            static ASYNC_SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let made = crate::cull_async::ASYNC_PROOFS.load(std::sync::atomic::Ordering::Relaxed);
            crate::frame_log::count("#cull_worker_proofs", made.saturating_sub(ASYNC_SEEN.swap(made, std::sync::atomic::Ordering::Relaxed)));
            crate::flight::stage_add(crate::flight::Stage::EntProofs, q.proofs.get() as u64);
        }
        crate::frame_log::count("#ent_other", ent_other.get() as u64);
        crate::flight::stage_add(crate::flight::Stage::EntOther, ent_other.get() as u64);
        crate::frame_log::count("#hang_drawn", hang_drawn.get() as u64);
        crate::frame_log::count("#hang_skipped", hang_skipped.get() as u64);
        crate::flight::stage_add(crate::flight::Stage::HangDrawn, hang_drawn.get() as u64);
        crate::flight::stage_add(crate::flight::Stage::HangSkipped, hang_skipped.get() as u64);
        unsafe {
            if culling {
                gl::Enable(gl::CULL_FACE);
            }
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// SOD-6: the camera of the frame's terrain passes for the section graph (`section_graph`): None when the graph is off, in anaglyph
    /// (two cameras draw the frame) or for matrices the graph cannot use (no inverse, not a perspective projection).
    fn graph_view(&mut self, ctx: &Ctx, cam: (f64, f64, f64), frustum: &Frustum) -> Option<render_world::GraphView> {
        if !crate::section_graph::wanted() {
            return None;
        }
        // (switched on while the game runs: the sections meshed from now on have their faces)
        self.renderer.ensure_faces(&self.atlas);
        if !crate::section_graph::active() || ctx.options.anaglyph {
            return None;
        }
        let eye = crate::occlusion::eye_from_matrix(frustum.model(), cam)?;
        let radius = crate::section_graph::near_radius(frustum.projection(), frustum.model())?;
        Some(render_world::GraphView { eye, radius, frustum: *frustum })
    }

    /// The occlusion query for the camera matrices as they stand (`occlusion`): None when the culling is off, the render window is not
    /// known yet (nothing is proven drawn) or the matrix has no inverse.
    fn occlusion_query(&self, ctx: &Ctx, cam: (f64, f64, f64), frustum: &Frustum) -> Option<crate::occlusion::Query<'_>> {
        // (SOD-9: the section graph's rule needs no C1 line of sight: either of the two makes a query)
        let (ray, graph) = (crate::occlusion::active(), crate::occlusion::graph_active());
        if !(ray || graph) || ctx.options.anaglyph || !self.renderer.window_known() {
            return None;
        }
        // (the matrix the frame's frustum was made from: no second read of the GL state, which can wait for the driver)
        let eye = crate::occlusion::eye_from_matrix(frustum.model(), cam)?;
        // (`be_cheap_culling`: the Vulkan renderer's; the GL renderer proves every block entity every frame as before)
        let vulkan = crate::gfx_options::vulkan_running();
        let (memo, ent_memo) = (crate::occlusion::be_cheap_enabled() && vulkan, crate::occlusion::ent_cheap_enabled() && vulkan);
        // (CULL-FARM: with the kept verdicts the proofs hold for the eye's whole cell of 1 block, so a moving or turning eye keeps them)
        // (CULL-ASYNC: the proofs are made on a worker thread; this frame only reads the verdicts that are ready, `MC_CULL_ASYNC=0` keeps them on this thread)
        let async_cull = (memo || ent_memo) && crate::occlusion::kept_on() && crate::cull_async::enabled();
        Some(
            crate::occlusion::Query::new(self.renderer.occlusion_source_for(async_cull), eye)
                .with_eye_cell((memo || ent_memo) && crate::occlusion::kept_on())
                .with_rules(ray, graph)
                .with_be_cheap(memo)
                .with_ent_cheap(ent_memo)
                .with_async(),
        )
    }

    /// A chunk of the live world, or of the viewed one.
    fn chunk_at(&self, cx: i32, cz: i32) -> Option<&mc_core::chunk::Chunk> {
        match self.world.as_ref() {
            Some(w) => w.chunk(cx, cz),
            None => self.view_chunks.get(&(cx, cz)),
        }
    }

    /// `World.getLightColor(x, y, z, 0)` (`Entity.getLightLevel`): `skyLight << 20 | blockLight << 4` at a cell; an
    /// unloaded chunk or a missing section with sky access gives full sky light.
    fn light_color(&self, x: i32, y: i32, z: i32) -> i32 {
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let Some(c) = self.chunk_at(x >> 4, z >> 4) else { return 15 << 20 };
        let b = c.bounds();
        let y = y.clamp(b.min_y, b.max_y - 1);
        if let Some((sky, blk)) = crate::client_light::read().and_then(|o| o.cell(x, y, z)) {
            return (if has_sky { sky } else { 0 }) << 20 | blk << 4;
        }
        match c.section_at(y) {
            None => {
                if c.has_sky_access_at(x & 15, y, z & 15) {
                    15 << 20
                } else {
                    0
                }
            }
            Some(sec) => {
                let sky = if has_sky { sec.get_sky_light(x & 15, y & 15, z & 15) } else { 0 };
                sky << 20 | sec.get_block_light(x & 15, y & 15, z & 15) << 4
            }
        }
    }

    /// `world.getData().getGeneratorType() == FLAT`: a live world's (the integrated server's and the login packet's), else the viewed
    /// save's.
    fn flat_world(&self) -> bool {
        self.world.as_ref().map_or(self.sky.flat, |w| w.generator_flat)
    }

    /// The sky state this frame: a live world's time, weather and darkness, or the viewed world's saved ones; the
    /// biome temperature at the camera (`World.getSkyColor` reads the biome under the camera entity).
    fn sky_env(&self, partial: f32) -> crate::sky::SkyEnv {
        let mut env = match self.world.as_ref() {
            Some(w) => crate::sky::SkyEnv {
                day_time: w.day_time,
                rain: w.weather.prev_rain + (w.weather.rain - w.weather.prev_rain) * partial,
                thunder: (w.weather.prev_thunder + (w.weather.thunder - w.weather.prev_thunder) * partial)
                    * (w.weather.prev_rain + (w.weather.rain - w.weather.prev_rain) * partial),
                lightning_cooldown: w.lightning_cooldown,
                ambient_darkness: w.ambient_darkness,
                dimension: w.dimension,
                flat: w.generator_flat,
                temperature: 0.8,
                band: self.band_sky,
                // (DEEP-HOLE-VIEW: only a world with a Deep; the radius is the sky fog's reach of the last frame)
                deep_void: crate::depth_fog::hole_view(self.bounds().min_y, crate::gfx_options::deep_view()).then(|| self.sky_fog_end.get().map_or(160.0, |e| e / 0.8)),
                sky_far: None,
                atmos: None,
            },
            None => self.sky,
        };
        let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        // World.getBiome: the chunk's biome byte (255: not decided yet -> the biome source; here: plains)
        let id = self.chunk_at(x >> 4, z >> 4).map_or(1, |c| c.biomes.get(((z & 15) << 4 | (x & 15)) as usize).copied().unwrap_or(1));
        env.temperature = mc_core::client_bands::biome_of(id).temperature;
        // (SMOOTH-SKIES, not vanilla: the sky's fog end of the last frame widens the sky planes; Vulkan only)
        if crate::vk_backend::fog_curve_active() && crate::smooth_sky::enabled() {
            env.sky_far = self.sky_fog_end.get();
        }
        // (ATM-3, not vanilla: the biome profile's haze tints the fog and the sky; None without one)
        self.atmos_partial.set(partial);
        env.atmos = self.atmos.simple_fog(partial, self.camera(partial).1, self.atmos_base_far.get().unwrap_or(128.0)).map(|s| crate::sky::AtmosSky { color: s.color, fog_mix: s.mix, sky_tint: s.sky_tint });
        env
    }

    /// `Entity.getBrightness(tickDelta)` of a player whose eyes are at the camera: `world.getBrightness` at
    /// `floor(y - 1.62 + 1.8 * 0.66)` (`getRawBrightness(x, y, z, true)` through the dimension's brightness table).
    fn camera_brightness(&self) -> f32 {
        let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        if self.chunk_at(x >> 4, z >> 4).is_none() {
            return 0.0;
        }
        let h = (1.8f32 as f64 - 0.0) * 0.66;
        let y = (self.pos.1 - 1.62f32 as f64 + h).floor() as i32;
        let dim = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        crate::sky::brightness_table(dim)[self.raw_brightness(x, y, z).clamp(0, 15) as usize]
    }

    /// `GameGui.renderVignette(brightnessAtEyes, width, height)`.
    fn render_vignette(&self, ctx: &mut Ctx, brightness: f32, width: i32, height: i32) {
        let v = (1.0 - brightness).clamp(0.0, 1.0);
        let b = self.vignette_brightness.get();
        let b = (b as f64 + (v - b) as f64 * 0.01) as f32;
        self.vignette_brightness.set(b);
        // GPU-COST-1 (same picture): the quad blends `dst * (1 - texel * b)`; with `b` this small no 8-bit channel changes (the shift is under half a step, so the
        // rounding gives `dst` back) and the full-screen pass (a read and a write of the whole frame: 4 % of a 4K frame, more on a shared-memory GPU) draws nothing.
        // Outdoors by day the brightness eases to 0 within about ten seconds. `MC_CP3_OFF=vigskip` puts the old draw back.
        if b < VIGNETTE_NOOP_BELOW && !crate::cp3_switch::off("vigskip") {
            unsafe {
                gl::DepthMask(gl::TRUE);
                gl::Enable(gl::DEPTH_TEST);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
                gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            }
            return;
        }
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::ZERO, gl::ONE_MINUS_SRC_COLOR);
            gl::Color4f(b, b, b, 1.0);
        }
        ctx.bind("textures/misc/vignette.png");
        let (w, h) = (width as f64, height as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(0.0, h, -90.0, 0.0, 1.0);
        t.vertex_uv(w, h, -90.0, 1.0, 1.0);
        t.vertex_uv(w, 0.0, -90.0, 1.0, 0.0);
        t.vertex_uv(0.0, 0.0, -90.0, 0.0, 0.0);
        t.end();
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
    }

    /// `GameGui.renderPumpkinOverlay(width, height)`.
    /// `GameGui.renderPortalOverlay`: the nether portal's sprite over the whole screen, more opaque the longer the body has stood in
    /// a portal.
    fn render_portal_overlay(&self, ctx: &mut Ctx, mut portal_time: f32, width: i32, height: i32) {
        portal_time = portal_overlay_alpha(portal_time);
        crate::anim_lazy::use_gl_name("portal");
        unsafe {
            gl::Disable(gl::ALPHA_TEST);
            gl::Disable(gl::DEPTH_TEST);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, portal_time);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
        }
        let s = self.atlas.sprite("portal");
        let (u0, v0, u1, v1) = (s.u_min() as f64, s.v_min() as f64, s.u_max() as f64, s.v_max() as f64);
        let (w, h) = (width as f64, height as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(0.0, h, -90.0, u0, v1);
        t.vertex_uv(w, h, -90.0, u1, v1);
        t.vertex_uv(w, 0.0, -90.0, u1, v0);
        t.vertex_uv(0.0, 0.0, -90.0, u0, v0);
        t.end();
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::ALPHA_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    fn render_pumpkin_overlay(&self, ctx: &mut Ctx, width: i32, height: i32) {
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::ALPHA_TEST);
        }
        ctx.bind("textures/misc/pumpkinblur.png");
        let (w, h) = (width as f64, height as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(0.0, h, -90.0, 0.0, 1.0);
        t.vertex_uv(w, h, -90.0, 1.0, 1.0);
        t.vertex_uv(w, 0.0, -90.0, 1.0, 0.0);
        t.vertex_uv(0.0, 0.0, -90.0, 0.0, 0.0);
        t.end();
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::ALPHA_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// `GameGui.renderStatusBars(width, height)` for the sandbox's player (no status effects, no vehicle): the hearts from
    /// the body's health with the blink after a hit, the food with its saturation jitter, the armour of the inventory, the
    /// air bar under water.
    #[allow(clippy::too_many_arguments)]
    fn render_status_bars(&self, ctx: &mut Ctx, width: i32, height: i32, offset: f32, armor: i32, ticks: i32, bars: Bars) {
        let draw = |ctx: &mut Ctx, x: i32, y: i32, u: i32, v: i32| gui::draw_texture(&mut ctx.tess, offset, x, y, u, v, 9, 9);
        let Bars { health, prev_health, blink, food, saturation, .. } = bars;
        let random = mc_jvm::JavaRandom::new(0);
        random.set_seed((ticks.wrapping_mul(312871)) as i64);
        let left = width / 2 - 91;
        let right = width / 2 + 91;
        let base = height - 39;
        let max_health = bars.max_health;
        let absorption = bars.absorption;
        let rows = ((max_health + absorption) / 2.0 / 10.0).ceil() as i32;
        let row_step = (10 - (rows - 2)).max(3);
        let armor_y = base - (rows - 1) * row_step - 10;
        let mut absorb_left = absorption;
        // `hasStatusEffect(REGENERATION)`: the heart at `ticks % ceil(maxHealth + 5)` jumps
        let regen = if bars.regeneration { ticks % (max_health + 5.0).ceil() as i32 } else { -1 };
        for i in 0..10 {
            if armor > 0 {
                let x = left + i * 8;
                if i * 2 + 1 < armor {
                    draw(ctx, x, armor_y, 34, 9);
                }
                if i * 2 + 1 == armor {
                    draw(ctx, x, armor_y, 25, 9);
                }
                if i * 2 + 1 > armor {
                    draw(ctx, x, armor_y, 16, 9);
                }
            }
        }
        let mut i = ((max_health + absorption) / 2.0).ceil() as i32 - 1;
        while i >= 0 {
            // (poison and wither colour the hearts)
            let u = if bars.poison {
                16 + 36
            } else if bars.wither {
                16 + 72
            } else {
                16
            };
            let bg = if blink { 1 } else { 0 };
            let row = ((i + 1) as f32 / 10.0).ceil() as i32 - 1;
            let x = left + i % 10 * 8;
            let mut y = base - row * row_step;
            if health <= 4 {
                y += random.next_int_bounded(2);
            }
            if i == regen {
                y -= 2;
            }
            let hardcore = if ctx.world_hardcore { 5 } else { 0 };
            draw(ctx, x, y, 16 + bg * 9, 9 * hardcore);
            if blink {
                if i * 2 + 1 < prev_health {
                    draw(ctx, x, y, u + 54, 9 * hardcore);
                }
                if i * 2 + 1 == prev_health {
                    draw(ctx, x, y, u + 63, 9 * hardcore);
                }
            }
            if absorb_left > 0.0 {
                if absorb_left == absorption && absorption % 2.0 == 1.0 {
                    draw(ctx, x, y, u + 153, 9 * hardcore);
                } else {
                    draw(ctx, x, y, u + 144, 9 * hardcore);
                }
                absorb_left -= 2.0;
            } else {
                if i * 2 + 1 < health {
                    draw(ctx, x, y, u + 36, 9 * hardcore);
                }
                if i * 2 + 1 == health {
                    draw(ctx, x, y, u + 45, 9 * hardcore);
                }
            }
            i -= 1;
        }
        // a living vehicle: its health in hearts instead of the food row (`mountHealth`); another vehicle shows neither
        let vehicle = self.own_vehicle();
        if let Some(v) = vehicle {
            if let Some((health, max_health)) = self.entity_by_id(v).and_then(living_health) {
                let shown = health.ceil() as i32;
                let mut left_rows = ((max_health + 0.5) as i32 / 2).min(30);
                let mut y = base;
                let mut done = 0;
                while left_rows > 0 {
                    let n = left_rows.min(10);
                    left_rows -= n;
                    for i in 0..n {
                        let x = right - i * 8 - 9;
                        draw(ctx, x, y, 52, 9);
                        if i * 2 + 1 + done < shown {
                            draw(ctx, x, y, 52 + 36, 9);
                        }
                        if i * 2 + 1 + done == shown {
                            draw(ctx, x, y, 52 + 45, 9);
                        }
                    }
                    y -= 10;
                    done += 20;
                }
            }
        }
        // no vehicle: the food row
        for i in 0..if vehicle.is_none() { 10 } else { 0 } {
            let mut y = base;
            // (the hunger effect: the dark-green food and its background)
            let (u, bg) = if bars.hunger { (16 + 36, 13) } else { (16, 0) };
            if saturation <= 0.0 && ticks % (food * 3 + 1) == 0 {
                y += random.next_int_bounded(3) - 1;
            }
            let x = right - i * 8 - 9;
            draw(ctx, x, y, 16 + bg * 9, 27);
            if i * 2 + 1 < food {
                draw(ctx, x, y, u + 36, 27);
            }
            if i * 2 + 1 == food {
                draw(ctx, x, y, u + 45, 27);
            }
        }
        // air: the camera's eye block is water (isSubmergedIn(WATER)), or with `bp_air_refill` the air is still refilling out of it
        if self.air_bubbles_shown(bars.breath) {
            let air = bars.breath;
            let full = ((air - 2) as f64 * 10.0 / 300.0).ceil() as i32;
            let popping = (air as f64 * 10.0 / 300.0).ceil() as i32 - full;
            for i in 0..full + popping {
                if i < full {
                    draw(ctx, right - i * 8 - 9, armor_y, 16, 18);
                } else {
                    draw(ctx, right - i * 8 - 9, armor_y, 25, 18);
                }
            }
        }
    }

    /// `bp_air_refill` for the HUD: the server's announced backports on a server game, the world's otherwise (a scene).
    fn air_refill_on(&self) -> bool {
        let f = mc_backports::Feature::AirRefill;
        match self.remote.as_ref() {
            Some(r) => r.net.backports.is(f),
            None => self.world.as_ref().is_some_and(|w| w.backports.is(f)),
        }
    }

    /// The air bubbles of the status row now (`survival::air_bubbles_shown`): under the water, or out of it while the air refills.
    fn air_bubbles_shown(&self, breath: i32) -> bool {
        survival::air_bubbles_shown(self.submerged_in_water(), self.air_refill_on(), breath)
    }

    /// `Entity.vehicle` of the camera's player: the body's, or a scene's `ride=`.
    fn own_vehicle(&self) -> Option<u64> {
        self.body.as_ref().and_then(|b| b.base.vehicle).or(self.scene_ride)
    }

    /// An entity of the game by id: a server game's table, the client world's entities, or a scene's.
    fn entity_by_id(&self, id: u64) -> Option<&Entity> {
        match (self.remote.as_ref(), self.world.as_ref()) {
            (Some(r), _) => r.net.entities.map.get(&(id as i32)).map(|r| &r.entity),
            (None, Some(w)) => w.entity_map.get(&id),
            (None, None) => self.scene_entities.iter().find(|e| e.base().id == id),
        }
    }

    /// `getRidingJumpProgress()` while `isRidingRideableMob()` (the vehicle is a horse): the charge of the jump bar.
    fn riding_jump_progress(&self) -> Option<f32> {
        let v = self.own_vehicle()?;
        matches!(self.entity_by_id(v), Some(Entity::PathMob(m)) if m.living.horse.is_some())
            .then(|| self.remote.as_ref().map_or(self.scene_jump, |r| r.horse_jump.size()))
    }

    /// HUD-FADE: what the hotbar, the status bars and the crosshair show now (see `hud_fade.rs`), as fingerprints for the idle timers.
    fn hud_fingerprints(&self, p: &SandboxPlayer, bars: &Bars, selected: i32, survival: bool, armor: i32) -> crate::hud_fade::Fingerprints {
        use crate::hud_fade::Fp;
        let mut hotbar = Fp::default().mix(selected as i64);
        for slot in &p.inv.items[..9] {
            hotbar = match slot {
                Some(st) => hotbar.mix(st.id as i64).mix(st.size as i64).mix(st.metadata as i64),
                None => hotbar.mix(-1),
            };
        }
        let mut status = Fp::default().mix(survival as i64).mix(armor as i64);
        status = status.mix(bars.health as i64).mix(bars.prev_health as i64).mix(bars.blink as i64).mix_f32(bars.max_health).mix_f32(bars.absorption);
        status = status.mix(bars.food as i64).mix((bars.xp_progress * 183.0) as i64).mix(bars.xp_level as i64);
        status = status.mix(bars.regeneration as i64 | (bars.poison as i64) << 1 | (bars.wither as i64) << 2 | (bars.hunger as i64) << 3);
        // (the air bar shows under water, and out of it while `bp_air_refill` refills it; a mount's hearts and a horse's jump bar replace the food row and the experience bar)
        status = status.mix(if self.air_bubbles_shown(bars.breath) { bars.breath as i64 } else { -1 });
        if let Some(v) = self.own_vehicle() {
            status = status.mix(self.entity_by_id(v).and_then(living_health).map_or(-1, |(h, _)| h.ceil() as i64));
        }
        status = status.mix(self.riding_jump_progress().map_or(-1, |size| (size * 183.0) as i64));
        // the crosshair: the block it is on, and the arm's swing (an attack, a placement, mining)
        let mut crosshair = Fp::default();
        crosshair = match self.target {
            Some(h) => crosshair.mix(h.x as i64).mix(h.y as i64).mix(h.z as i64).mix(h.face as i64),
            None => crosshair.mix(-1),
        };
        crosshair = crosshair.mix_f32(self.body.as_ref().map_or(0.0, |b| b.living.attack_animation_progress));
        crate::hud_fade::Fingerprints { hotbar: hotbar.get(), status: status.get(), crosshair: crosshair.get() }
    }

    /// C10: the keys of the HUD's cached segments (`hud_cache.rs`): every input the segment's commands are made from. `None` for a segment that
    /// animates every frame (the hotbar of a glinting stack).
    fn hud_keys(&self, h: &HudInputs) -> [Option<crate::hud_cache::Key>; 3] {
        use crate::hud_cache::Key;
        let b = &h.bars;
        // 0: the hotbar, crosshair, boss bar and status bars
        let mut k1 = Key::new();
        k1.i(h.width).i(h.height).i(h.selected).b(h.survival).i(h.armor).f(h.alphas[0]).f(h.alphas[1]).f(h.alphas[2]).b(h.no_bars).b(h.no_crosshair).b(h.hardcore);
        k1.i(b.health).i(b.prev_health).b(b.blink).f(b.max_health).f(b.absorption).i(b.food).f(b.saturation).i(b.breath);
        k1.b(b.regeneration).b(b.poison).b(b.wither).b(b.hunger);
        // (the tick counter seeds the low-health and hunger shakes and picks the regeneration heart: nothing else in the bars reads it)
        let ticks_read = b.health <= 4 || b.regeneration || b.saturation <= 0.0;
        k1.i(if ticks_read { h.ticks } else { 0 });
        k1.b(self.air_bubbles_shown(b.breath));
        match self.own_vehicle() {
            None => k1.u(0),
            Some(v) => match self.entity_by_id(v).and_then(living_health) {
                Some((hp, max)) => k1.u(1).i(hp.ceil() as i32).f(max),
                None => k1.u(2),
            },
        };
        match h.boss {
            Some(x) => k1.u(1).f(x).s(&crate::entity_render::boss_bar_text(|k| k.to_string())),
            None => k1.u(0),
        };
        // 1: the items (the glint reads the clock every frame: no key)
        let glint = h.hotbar.iter().flatten().any(crate::item_render::has_enchantment_glint);
        let k2 = (!glint).then(|| {
            let mut k = Key::new();
            k.i(h.width).i(h.height).f(h.alphas[0]);
            for (slot, pop) in h.hotbar.iter().zip(h.pops) {
                k.stack(slot).i(pop);
                if pop > 0 {
                    k.f(h.partial);
                }
            }
            k
        });
        // 2: the experience bar and level, or the horse's jump bar
        let mut k3 = Key::new();
        k3.i(h.width).i(h.height).f(h.alphas[1]).b(h.no_bars).b(h.survival);
        match self.riding_jump_progress() {
            Some(size) => k3.u(1).i((size * 183.0) as i32),
            None => k3.u(0),
        };
        k3.i((b.xp_progress * 183.0) as i32).i(b.xp_level);
        [Some(k1), k2, Some(k3)]
    }

    /// `GameGui.render`'s overlay message: faded over its last 20 ticks (`(cooldown - tickDelta) * 255 / 20`), white or, when tinted,
    /// `Color.HSBtoRGB(cooldown / 50, 0.7, 0.6)`, drawn without a shadow 68 above the bottom, centred.
    fn render_overlay_message(&self, ctx: &mut Ctx, width: i32, height: i32, partial: f32) {
        let (text, cooldown, tinted) = {
            let p = self.player.borrow();
            (p.overlay_message.clone(), p.overlay_cooldown, p.overlay_tinted)
        };
        if cooldown <= 0 {
            return;
        }
        let left = cooldown as f32 - partial;
        let alpha = ((left * 255.0f32 / 20.0f32) as i32).min(255);
        if alpha <= 8 {
            return;
        }
        unsafe {
            gl::PushMatrix();
            gl::Translatef((width / 2) as f32, (height - 68) as f32, 0.0);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let color = if tinted { hsb_to_rgb(left / 50.0f32, 0.7f32, 0.6f32) & 0xFFFFFF } else { 0xFFFFFF };
        let x = -ctx.font.width(&text) / 2;
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x, -4, color + (alpha << 24 & 0xFF000000u32 as i32), false);
        unsafe {
            gl::Disable(gl::BLEND);
            gl::PopMatrix();
        }
    }

    /// The HUD: `GameGui.render(tickDelta, screenOpen, mouseX, mouseY)` for the sandbox's player (the vignette, the
    /// pumpkin overlay, the hotbar and its items, the crosshair, the status bars and the experience bar in survival,
    /// the held item's name), then the F3 lines and the sandbox's messages (not vanilla).
    pub fn render_hud(&self, ctx: &mut Ctx, width: i32, height: i32, partial: f32) {
        let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Hud);
        crate::frame_log::lap("h_start");
        if self.scene_vignette_pin {
            self.vignette_brightness.set(0.0);
        }
        if let Some(h) = self.scene_hud_state.as_ref() {
            // (a `hudstate=` scene: the overlay message and the ticks the jitters seed from are pinned, as SceneShot's HudState does after every tick)
            let mut p = self.player.borrow_mut();
            p.gui_ticks = 100;
            if let Some((text, tinted, cooldown)) = h.overlay.as_ref() {
                p.overlay_message = text.clone();
                p.overlay_tinted = *tinted;
                p.overlay_cooldown = *cooldown;
            }
        }
        // (EXT-ZOOM2 `zoom_hide`: while the zoom key is held the crosshair and/or the hotbar, the status bars, the experience bar and the held
        // item's name are left out; nothing else changes, so with `nothing` every call below is the same as before)
        let zoom_hide = if self.zoom.is_held() { crate::gfx_options::zoom().hide } else { crate::zoom::Hide::Nothing };
        // (ORBIT-CAM: the crosshair would point where the player looks, not where the camera does)
        // (SPECTATOR: no hotbar, no status bars, no experience: the crosshair stays)
        let (no_crosshair, no_bars) = (zoom_hide.crosshair() || self.orbit.is_some(), zoom_hide.hud() || self.is_spectator());
        let p = self.player.borrow();
        let (selected, survival, ticks, armor) = (p.selected as i32, !p.creative, p.gui_ticks, p.armor_protection());
        let bars = self
            .scene_hud_state
            .as_ref()
            .map(|h| h.bars)
            .unwrap_or_else(|| self.body.as_ref().map_or(Bars::FULL, |b| Bars::of(b)));
        // a viewed scene's hotbar is the scene's: `hand=<id>` in the first slot (SceneShot), nothing else (its player
        // holds nothing; the sandbox's kit is not in a scene)
        // (a `hotbar=` scene, D209, draws its own stacks)
        // (arrays: the HUD copied these into two vectors every frame)
        let hotbar: [Option<ItemStack>; 9] = if self.world.is_none() && !self.scene_hud {
            let mut v: [Option<ItemStack>; 9] = std::array::from_fn(|_| None);
            if self.scene_hand.is_some() {
                v[0] = self.hand.item.clone();
            }
            v
        } else {
            std::array::from_fn(|i| p.inv.items[i].clone())
        };
        let hotbar: [Option<ItemStack>; 9] = if no_bars { std::array::from_fn(|_| None) } else { hotbar };
        let pops: [i32; 9] = std::array::from_fn(|i| p.inv.pop[i]);
        // (C10: `MC_HUD_CACHE_CHECK=script` drives the inputs through a fixed script, a debugging aid)
        let (mut selected, mut ticks, mut bars, mut hotbar, mut pops) = (selected, ticks, bars, hotbar, pops);
        if crate::hud_cache::script() {
            crate::hud_cache::script_frame(&mut selected, &mut bars, &mut hotbar, &mut pops, &mut ticks);
        }
        let pumpkin = p.inv.armor[3].as_ref().is_some_and(|s| s.id == 86);
        // (a viewed scene never changes its selection: no held item's name)
        let tool = if let Some(h) = self.scene_hud_state.as_ref() {
            (h.tool > 0).then(|| p.selected_name(&ctx.lang).map(|n| (n, h.tool))).flatten()
        } else if p.item_selected_timer > 0 && self.world.is_some() && !self.scene_hud {
            p.selected_name(&ctx.lang).map(|n| (n, p.item_selected_timer))
        } else {
            None
        };
        // (HUD-FADE: with the vanilla options - every opacity 100 %, no idle fade - the alphas are 1.0 and no call below differs from vanilla's)
        let hud = crate::gfx_options::hud();
        let alphas = if hud.is_vanilla() {
            [1.0; 3]
        } else {
            let mut fade = self.hud_fade.borrow_mut();
            if hud.fade {
                let now = self.hud_fingerprints(&p, &bars, selected, survival, armor);
                fade.observe(now, ticks);
                if let Some(idle) = self.scene_hud_state.as_ref().and_then(|h| h.idle) {
                    fade.pin_idle(ticks, idle);
                }
            }
            fade.alphas(ticks, partial, &hud)
        };
        let [hotbar_alpha, bars_alpha, cross_alpha] = alphas;
        drop(p);
        crate::frame_log::lap("h_prep");
        unsafe { gl::Enable(gl::BLEND) };
        if ctx.options.fancy_graphics {
            let b = self.camera_brightness();
            self.render_vignette(ctx, b, width, height);
        } else {
            unsafe { gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA) };
        }
        if pumpkin {
            self.render_pumpkin_overlay(ctx, width, height);
        }
        // (`GameGui.render`: not while the nausea of a potion is on - its own swirl is the picture then)
        let portal = self.walk.last_portal_time + (self.walk.portal_time - self.walk.last_portal_time) * partial;
        let nauseous = self.body.as_ref().is_some_and(|b| b.living.has_effect(mc_core::world::effects::NAUSEA));
        if portal_overlay_shown(portal, nauseous) {
            self.render_portal_overlay(ctx, portal, width, height);
        }
        crate::frame_log::lap("h_vig");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let offset = -90.0;
        // C10 (`hud_cache.rs`): the hotbar, crosshair, boss bar and status bars are one cached segment, the items another, the experience bar a third
        // (`boss_bar_tick` counts its timer down on every call: made here, once a frame, and its result is part of the key)
        let boss = crate::entity_render::boss_bar_tick().filter(|_| !no_bars);
        let hotbar_fades = hotbar_alpha < 1.0;
        let items_hidden = hud_fade::is_invisible(hotbar_alpha);
        let keys = if crate::ext_options::hud_cache() {
            self.hud_keys(&HudInputs { width, height, ticks, selected, survival, armor, bars, alphas, no_bars, no_crosshair, hotbar: &hotbar, pops, partial, boss, hardcore: ctx.world_hardcore })
        } else {
            [None, None, None]
        };
        let [key1, key2, key3] = keys;
        crate::frame_log::lap("h_keys");
        crate::hud_cache::run(&self.hud_cache, 0, key1, || {
            ctx.bind("textures/gui/widgets.png");
            if !no_bars && !hud_fade::is_invisible(hotbar_alpha) {
                if hotbar_alpha < 1.0 {
                    unsafe { gl::Color4f(1.0, 1.0, 1.0, hotbar_alpha) };
                }
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, height - 22, 0, 0, 182, 22);
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91 - 1 + selected * 20, height - 22 - 1, 0, 22, 24, 22);
                if hotbar_alpha < 1.0 {
                    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                }
            }
            ctx.bind("textures/gui/icons.png");
            unsafe {
                gl::Enable(gl::BLEND);
                gl::BlendFunc(gl::ONE_MINUS_DST_COLOR, gl::ONE_MINUS_SRC_COLOR);
            }
            if !no_crosshair && !hud_fade::is_invisible(cross_alpha) {
                // (HUD-FADE: the crosshair inverts the picture under it; its colour scaled by the alpha blends it in, the alpha test keeps its shape)
                if cross_alpha < 1.0 {
                    unsafe { gl::Color4f(cross_alpha, cross_alpha, cross_alpha, 1.0) };
                }
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 7, height / 2 - 7, 0, 0, 16, 16);
                if cross_alpha < 1.0 {
                    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                }
            }
            unsafe { gl::Disable(gl::BLEND) };
            // `renderBossBars`: the health bar of the dragon seen in the last 100 frames
            if let Some(health) = boss {
                ctx.bind("textures/gui/icons.png");
                let (bw, bx, by) = (182, width / 2 - 91, 12);
                let filled = (health * (bw + 1) as f32) as i32;
                gui::draw_texture(&mut ctx.tess, offset, bx, by, 0, 74, bw, 5);
                gui::draw_texture(&mut ctx.tess, offset, bx, by, 0, 74, bw, 5);
                if filled > 0 {
                    gui::draw_texture(&mut ctx.tess, offset, bx, by, 0, 79, filled, 5);
                }
                let name = crate::entity_render::boss_bar_text(|k| ctx.lang.translate(k));
                let x = width / 2 - ctx.font.width(&name) / 2;
                ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &name, x, by - 10, 16777215);
                unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                ctx.bind("textures/gui/icons.png");
            }
            if survival && !no_bars && !hud_fade::is_invisible(bars_alpha) {
                if bars_alpha < 1.0 {
                    translucent_gui(bars_alpha);
                }
                self.render_status_bars(ctx, width, height, offset, armor, ticks, bars);
                if bars_alpha < 1.0 {
                    opaque_gui();
                }
            }
        });
        crate::frame_log::lap("h_seg0");
        crate::hud_cache::run(&self.hud_cache, 1, key2, || {
            unsafe {
                gl::Disable(gl::BLEND);
                gl::Enable(RESCALE_NORMAL);
            }
            lighting::turn_on_gui();
            let mut items = ItemRenderer::default();
            // (HUD-FADE: a hotbar drawn with an alpha: the items take it through `item_render::set_gui_alpha`)
            if hotbar_fades {
                item_render::set_gui_alpha(hotbar_alpha);
            }
            for (i, slot) in hotbar.iter().enumerate() {
                if items_hidden {
                    break;
                }
                let x = width / 2 - 90 + i as i32 * 20 + 2;
                let y = height - 16 - 3;
                // renderInventorySlot(slot, x, y, tickDelta)
                if let Some(stack) = slot {
                    let pop = pops[i] as f32 - partial;
                    if pop > 0.0 {
                        let f = 1.0 + pop / 5.0;
                        unsafe {
                            gl::PushMatrix();
                            gl::Translatef((x + 8) as f32, (y + 12) as f32, 0.0);
                            gl::Scalef(1.0 / f, (f + 1.0) / 2.0, 1.0);
                            gl::Translatef(-(x + 8) as f32, -(y + 12) as f32, 0.0);
                        }
                    }
                    if hotbar_fades {
                        translucent_state();
                    }
                    items.render_gui_item_with_glint(ctx, Some(stack), x, y);
                    if pop > 0.0 {
                        unsafe { gl::PopMatrix() };
                    }
                    if hotbar_fades {
                        // (the enchantment glint leaves the blending off)
                        translucent_state();
                    }
                    items.render_gui_item_decoration(ctx, Some(stack), x, y, None);
                }
            }
            if hotbar_fades {
                item_render::set_gui_alpha(1.0);
                unsafe {
                    gl::Enable(gl::ALPHA_TEST);
                    gl::Disable(gl::BLEND);
                }
            }
            lighting::turn_off();
            unsafe {
                gl::Disable(RESCALE_NORMAL);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
        });
        crate::frame_log::lap("h_items");
        self.render_sleep_fade(ctx, width, height);
        // `GameGui.render` (P7-9): `glColor4f(1, 1, 1, 1)` after the sleep fade's `fill`, which leaves its black-blue colour current;
        // the experience bar's textured quads take the current colour (they were black for a moment after waking)
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        crate::hud_cache::run(&self.hud_cache, 2, key3, || {
            // (HUD-FADE: the experience bar and its level, or the jump bar, with the status bars' alpha)
            let xp_fades = bars_alpha < 1.0 && !no_bars && !hud_fade::is_invisible(bars_alpha);
            if xp_fades {
                translucent_gui(bars_alpha);
            }
            if no_bars || hud_fade::is_invisible(bars_alpha) {
                // (EXT-ZOOM2: no experience or jump bar)
            } else if let Some(size) = self.riding_jump_progress() {
                // `isRidingRideableMob()`: the jump bar instead of the experience bar (any game mode)
                ctx.bind("textures/gui/icons.png");
                let y = height - 32 + 3;
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 84, 182, 5);
                let charge = (size * 183.0) as i32;
                if charge > 0 {
                    gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 89, charge, 5);
                }
            } else if survival {
                // the experience bar (getNextLevelExperience() is always > 0) and the level
                ctx.bind("textures/gui/icons.png");
                let y = height - 32 + 3;
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 64, 182, 5);
                let progress = (bars.xp_progress * 183.0) as i32;
                if progress > 0 {
                    gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 69, progress, 5);
                }
                if bars.xp_level > 0 {
                    let text = bars.xp_level.to_string();
                    let x = (width - ctx.font.width(&text)) / 2;
                    let y = height - 31 - 4;
                    let tint = if xp_fades { hud_fade::alpha_byte(bars_alpha) << 24 } else { 0 };
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x + dx, y + dy, tint, false);
                    }
                    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x, y, 8453920 | tint, false);
                }
            }
            if xp_fades {
                opaque_gui();
            }
        });
        crate::frame_log::lap("h_seg2");
        if ctx.options.held_item_tooltips && !no_bars {
            if let Some((name, timer)) = tool {
                let x = (width - ctx.font.width(&name)) / 2;
                let mut y = height - 59;
                if !survival {
                    y += 14;
                }
                let alpha = ((timer as f32 * 256.0 / 10.0) as i32).min(255);
                // (HUD-FADE: the name belongs to the hotbar)
                let alpha = if hotbar_fades { (alpha as f32 * hotbar_alpha) as i32 } else { alpha };
                if alpha > 0 {
                    unsafe {
                        gl::PushMatrix();
                        gl::Enable(gl::BLEND);
                        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                    }
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &name, x, y, 16777215 + (alpha << 24));
                    unsafe {
                        gl::Disable(gl::BLEND);
                        gl::PopMatrix();
                    }
                }
            }
        }
        crate::frame_log::lap("h_tip");
        self.render_overlay_message(ctx, width, height, partial);
        crate::frame_log::lap("h_msg");
        self.render_sidebar(ctx, width, height);
        crate::frame_log::lap("h_side");
        self.render_chat(ctx, height);
        crate::frame_log::lap("h_chat");
        self.render_player_list(ctx, width);
        if !self.debug {
            crate::voice::draw_indicator(ctx, width, height);
        }
        crate::frame_log::lap("h_list");
        if self.debug {
            self.render_f3(ctx, width);
        } else if crate::gfx_options::fps_overlay() {
            // `fps_overlay` (VK-D, Rust-only): the frames of the last second at the top left, in the GUI's own font (F3 has them already)
            let text = ctx.perf.counter_text();
            crate::gui::draw_string(ctx, &text, 2, 2, 16777215);
        }
        if ctx.perf.overlay {
            let lines = self.overlay_lines(ctx);
            let history: Vec<f32> = ctx.perf.history.iter().copied().collect();
            crate::debug_info::draw_overlay(ctx, width, &lines, &history);
        }
        crate::frame_log::lap("h_f3");
    }

    /// Whether the dimension has sky light (`!dimension.noSky`): the world's, or the viewed scene's dimension.
    fn has_sky_light(&self) -> bool {
        self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light)
    }

    /// The HUD's F3 lines (`GameGui.render`: vanilla's text, positions and colours; the chunk and entity counts are the
    /// last frame's). `render_hud` draws them when `debug` is on.
    fn render_f3(&self, ctx: &mut Ctx, width: i32) {
        // `bp_modern_f3` (live): the modern layout; off is the text below
        if crate::backport::modern_f3() {
            return self.render_f3_modern(ctx, width);
        }
        use crate::debug_info::{java_fixed, memory};
        let white = 16777215;
        let grey = 14737632;
        let counts = self.render_counts;
        let particles: usize = self.particles.counts()[..3].iter().sum();
        let chunks_loaded = match self.world.as_ref() {
            Some(w) => w.chunk_map().len(),
            None => self.view_chunks.len(),
        };
        let (px, py, pz) = self.pos;
        let body = self.body.as_ref();
        // `player.x` / `player.y` (the eyes) / `player.z` and `player.shape.minY` (the feet), the tick's values
        let feet = body.map_or(py - 1.62, |b| b.base.shape.min_y);
        let (fx, fy, fz) = (px.floor() as i32, py.floor() as i32, pz.floor() as i32);
        let facing = ((self.yaw * 4.0 / 360.0) as f64 + 0.5).floor() as i32 & 3;
        let names = ["SOUTH", "WEST", "NORTH", "EAST"];
        let m = memory();
        let pct = |a: u64| a * 100 / m.max;
        let mb = |a: u64| a / 1024 / 1024;
        let right = [
            format!("Used memory: {}% ({}MB) of {}MB", pct(m.used), mb(m.used), mb(m.max)),
            format!("Allocated memory: {}% ({}MB)", pct(m.allocated), mb(m.allocated)),
        ];
        for (i, l) in right.iter().enumerate() {
            let x = width - ctx.font.width(l) - 2;
            gui::draw_string(ctx, l, x, 2 + 10 * i as i32, grey);
        }
        let entities = counts.entities;
        let top = [
            format!("Minecraft 1.6.4 ({})", ctx.perf.fps_info),
            format!("C: {}/{}. F: {}, O: {}, E: {}", counts.compiled, counts.chunks, counts.invisible, counts.occluded, counts.empty),
            format!("E: {}/{}. B: 0, I: {}", counts.rendered_entities, entities, entities - counts.rendered_entities),
            format!("P: {}. T: All: {}", particles, entities),
            format!("MultiplayerChunkCache: {}", chunks_loaded),
        ];
        for (i, l) in top.iter().enumerate() {
            gui::draw_string(ctx, l, 2, 2 + 10 * i as i32, white);
        }
        let position = [
            format!("x: {} ({}) // c: {} ({})", java_fixed(px, 5), fx, fx >> 4, fx & 15),
            format!("y: {} (feet pos, {} eyes pos)", java_fixed(feet, 3), java_fixed(py, 3)),
            format!("z: {} ({}) // c: {} ({})", java_fixed(pz, 5), fz, fz >> 4, fz & 15),
            format!("f: {} ({}) / {}", facing, names[facing as usize], crate::options::java_float(mc_core::math_helper::wrap_degrees_f(self.yaw))),
        ];
        for (i, l) in position.iter().enumerate() {
            gui::draw_string(ctx, l, 2, 64 + 8 * i as i32, grey);
        }
        // `if (world.isChunkLoaded(x, y, z))`: the light and the biome at the feet's cell, and the walk and fly speeds
        if let Some(c) = self.chunk_at(fx >> 4, fz >> 4) {
            let (lx, lz) = (fx & 15, fz & 15);
            let b = c.bounds();
            let y = fy.clamp(b.min_y, b.max_y - 1);
            let has_sky = self.has_sky_light();
            let mut biome = mc_core::client_bands::biome_of(c.biomes[(lz << 4 | lx) as usize]).name;
            // (WG-E2: the band biome of the cell the feet are in, if the server defined one)
            if let Some(band) = mc_core::client_bands::of_cell(c, lx, y, lz) {
                biome = band.biome.name;
            }
            let lc = format!(
                "lc: {} b: {} bl: {} sl: {} rl: {}",
                c.highest_section_offset() + 15,
                biome,
                chunk_light(c, false, lx, y, lz, has_sky),
                chunk_light(c, true, lx, y, lz, has_sky),
                chunk_actual_light(c, lx, y, lz, has_sky)
            );
            let (walk, fly, on_ground) = match body {
                Some(b) => (b.abilities.walk_speed, b.abilities.fly_speed, b.base.on_ground),
                None => (0.1, 0.05, false),
            };
            let ws = format!("ws: {}, fs: {}, g: {}, fl: {}", java_fixed(walk as f64, 3), java_fixed(fly as f64, 3), on_ground, c.get_height(lx, lz));
            gui::draw_string(ctx, &lc, 2, 96, grey);
            gui::draw_string(ctx, &ws, 2, 104, grey);
        }
        // WG-D6 (not vanilla): a world with bands names the band the feet are in and the world's rows; vanilla bounds draw nothing here
        let b = self.bounds();
        let shift = if b.is_vanilla() {
            0
        } else {
            let band = if fy < 0 { "deep band" } else if fy >= 256 { "high band" } else { "core band" };
            gui::draw_string(ctx, &format!("band: {} (world y {} to {})", band, b.min_y, b.max_y - 1), 2, 112, grey);
            10
        };
        // the native Vulkan terrain's draw list (VK10; Rust-only, no lines while the GL renderer runs)
        let vk_lines = crate::vk_backend::terrain_f3_lines();
        for (i, l) in vk_lines.iter().enumerate() {
            gui::draw_string(ctx, l, 2, 116 + shift + 10 * i as i32, grey);
        }
        // ATM-2 (not vanilla): the atmosphere's line, only while it runs
        if let Some(l) = crate::atmos_client::f3_line() {
            gui::draw_string(ctx, &l, 2, 116 + shift + 10 * vk_lines.len() as i32, grey);
        }
    }

    /// The F6 overlay's lines (not vanilla): the frame times, the tick rate, the chunk updates, the mesh queue, the
    /// loaded chunks, the entities, the particles, the memory, and the sandbox's own state.
    fn overlay_lines(&self, ctx: &Ctx) -> Vec<String> {
        let (last, avg, p99) = ctx.perf.frame_times();
        let mb = |a: u64| a / 1024 / 1024;
        let m = crate::debug_info::memory();
        let chunks_loaded = match self.world.as_ref() {
            Some(w) => w.chunk_map().len(),
            None => self.view_chunks.len(),
        };
        let server = if self.remote.is_some() {
            "remote (not measured)".to_string()
        } else if self.world.is_some() {
            format!("integrated {} tps", ctx.perf.tps)
        } else {
            "none".to_string()
        };
        let mut v = vec![
            format!("frame {:.1} ms  avg {:.1} ms  p99 {:.1} ms  ({} fps)", last, avg, p99, ctx.perf.fps),
            format!("client {} tps  server {}", ctx.perf.tps, server),
            format!("chunk updates/s: {}  mesh queue: {}  loaded chunks: {}", ctx.perf.chunk_updates, self.mesh.len(), chunks_loaded),
            format!(
                "entities: {}  particles: {}  memory {}/{} MB",
                self.render_counts.entities,
                self.particles.counts()[..3].iter().sum::<usize>(),
                mb(m.used),
                mb(m.max)
            ),
        ];
        if let Some(w) = self.world.as_ref() {
            v.push(format!("time: {}  moving blocks: {}", w.time, w.moving_list.len()));
        }
        if let Some(h) = self.target {
            v.push(format!("looking at: {} {} {}  face {}", h.x, h.y, h.z, h.face));
        }
        v.extend(self.remote_debug_lines());
        v
    }
}

/// `WorldChunk.getLightAt(type, localX, y, localZ)`: a missing section gives the type's default (sky light 15 under the
/// sky, else 0; block light 0). `has_sky`: `!dimension.noSky`.
fn chunk_light(c: &mc_core::chunk::Chunk, sky: bool, lx: i32, y: i32, lz: i32, has_sky: bool) -> i32 {
    match c.section_at(y) {
        None => i32::from(sky && c.has_sky_access_at(lx, y, lz)) * 15,
        Some(s) if sky => {
            if has_sky {
                s.get_sky_light(lx, y & 15, lz)
            } else {
                0
            }
        }
        Some(s) => s.get_block_light(lx, y & 15, lz),
    }
}

/// `WorldChunk.getActualLightAt(localX, y, localZ, 0)`: the brighter of the sky light and the block light.
fn chunk_actual_light(c: &mc_core::chunk::Chunk, lx: i32, y: i32, lz: i32, has_sky: bool) -> i32 {
    match c.section_at(y) {
        None => i32::from(has_sky) * 15,
        Some(s) => {
            let sky = if has_sky { s.get_sky_light(lx, y & 15, lz) } else { 0 };
            sky.max(s.get_block_light(lx, y & 15, lz))
        }
    }
}

/// The screen shown while the world is generated or read (`ProgressScreen` layout: title, stage).
pub struct LoadingScreen {
    width: i32,
    height: i32,
    pub title: String,
    pub stage: String,
}

impl LoadingScreen {
    pub fn new(title: String) -> Self {
        Self { width: 0, height: 0, title, stage: String::new() }
    }
}

impl Screen for LoadingScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    fn render(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _delta: f32) {
        draw_background_texture(ctx, self.width, self.height, 0);
        gui::draw_centered_string(ctx, &self.title.clone(), self.width / 2, self.height / 2 - 4 - 16, 16777215);
        gui::draw_centered_string(ctx, &self.stage.clone(), self.width / 2, self.height / 2 - 4 + 8, 16777215);
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, _b: i32) -> Action {
        Action::None
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn set_status(&mut self, status: &str) {
        self.stage = status.to_string();
    }
}

/// `GameMenuScreen`.
pub struct GameMenuScreen {
    base: Base,
}

impl GameMenuScreen {
    pub fn new() -> Self {
        Self { base: Base::default() }
    }

    /// The "Open to LAN" button: `OpenToLanScreen` over the integrated server's game (the sandbox has no server to publish).
    fn open_to_lan(&self, ctx: &Ctx) -> Action {
        if ctx.integrated {
            Action::Open(Box::new(crate::lan_screen::OpenToLanScreen::new()))
        } else {
            Action::Open(Box::new(MessageScreen::not_ported(ctx, "lanServer.title", "Open to LAN")))
        }
    }
}

impl Screen for GameMenuScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        let o = -16;
        let (w2, h4) = (width / 2, height / 4);
        // (a server's world: the button disconnects, and "Open to LAN" is for the integrated server only)
        let label = if ctx.multiplayer { t("menu.disconnect") } else { t("menu.returnToMenu") };
        self.base.buttons.push(Button::new(1, w2 - 100, h4 + 120 + o, &label));
        self.base.buttons.push(Button::new(4, w2 - 100, h4 + 24 + o, &t("menu.returnToGame")));
        self.base.buttons.push(Button::sized(0, w2 - 100, h4 + 96 + o, 98, 20, &t("menu.options")));
        self.base.buttons.push(Button::sized(7, w2 + 2, h4 + 96 + o, 98, 20, &t("menu.shareToLan")));
        // (`isSingleplayer() && !server.isPublished()`)
        if ctx.multiplayer || ctx.lan_published {
            self.base.button(7).active = false;
        }
        self.base.buttons.push(Button::sized(5, w2 - 100, h4 + 48 + o, 98, 20, &t("gui.achievements")));
        self.base.buttons.push(Button::sized(6, w2 + 2, h4 + 48 + o, 98, 20, &t("gui.stats")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, "Game menu", self.base.width / 2, 40, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                0 => return Action::Open(Box::new(OptionsScreen::new())),
                1 => {
                    self.base.button(1).active = false;
                    // `stats.increment(Stats.GAMES_LEFT, 1)` before the world goes
                    ctx.stats.borrow_mut().increment(mc_core::stats::GAMES_LEFT, 1);
                    return Action::QuitWorld;
                }
                4 => return Action::ResumeGame,
                5 => return Action::Open(Box::new(crate::stats_screens::AchievementsScreen::new())),
                6 => return Action::Open(crate::stats_screens::open("general")),
                7 => return self.open_to_lan(ctx),
                _ => {}
            }
        }
        Action::None
    }

    /// `--do screen:lan` / `screen:resume`: the button's click.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        match what {
            "lan" if self.base.button(7).active => Some(self.open_to_lan(ctx)),
            "lan" => {
                eprintln!("[client] screen:lan: the button is not active");
                Some(Action::None)
            }
            "resume" => Some(Action::ResumeGame),
            _ => Some(Action::None),
        }
    }

    /// Escape: `openScreen(null)` and lock the mouse (back to the game).
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::ResumeGame
        } else {
            Action::None
        }
    }
}

/// `java.awt.Color.HSBtoRGB(hue, saturation, brightness)`: 0xFFRRGGBB (the float math and the rounding as in the JDK).
pub(crate) fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32) -> i32 {
    let q8 = |v: f32| (v * 255.0f32 + 0.5f32) as i32;
    let (r, g, b);
    if saturation == 0.0 {
        r = q8(brightness);
        g = r;
        b = r;
    } else {
        let h = (hue - hue.floor()) * 6.0f32;
        let f = h - h.floor();
        let p = brightness * (1.0f32 - saturation);
        let q = brightness * (1.0f32 - saturation * f);
        let t = brightness * (1.0f32 - saturation * (1.0f32 - f));
        let (fr, fg, fb) = match h as i32 {
            0 => (brightness, t, p),
            1 => (q, brightness, p),
            2 => (p, brightness, t),
            3 => (p, q, brightness),
            4 => (t, p, brightness),
            _ => (brightness, p, q),
        };
        r = q8(fr);
        g = q8(fg);
        b = q8(fb);
    }
    (0xff000000u32 as i32) | (r << 16) | (g << 8) | b
}

/// `GameRenderer.setupCamera`'s swirl of a body in a portal (`f` = the interpolated `portalTime`, above 0): the angle
/// `(ticks + partial) * 20` (7 with nausea) of the rotation about (0, 1, 1) and the scale `1 / f1` along x, with
/// `f1 = (5 / (f*f + 5) - f * 0.04)^2`.
pub fn portal_wobble(portal: f32, ticks: f32, partial: f32, nausea: bool) -> (f32, f32) {
    let speed = if nausea { 7.0f32 } else { 20.0f32 };
    let mut var6 = 5.0f32 / (portal * portal + 5.0f32) - portal * 0.04f32;
    var6 *= var6;
    ((ticks + partial) * speed, 1.0f32 / var6)
}

/// `GameGui.render`: the overlay is drawn when `!hasStatusEffect(NAUSEA)` and the interpolated `portalTime` is above 0.
pub fn portal_overlay_shown(portal: f32, nausea: bool) -> bool {
    !nausea && portal > 0.0f32
}

/// `GameGui.renderPortalOverlay`'s alpha: `f^4 * 0.8 + 0.2` below 1, else `f`.
pub fn portal_overlay_alpha(mut portal_time: f32) -> f32 {
    if portal_time < 1.0f32 {
        portal_time *= portal_time;
        portal_time *= portal_time;
        portal_time = portal_time * 0.8f32 + 0.2f32;
    }
    portal_time
}

#[cfg(test)]
mod overlay_tests {
    use super::hsb_to_rgb;

    /// GPU-COST-1: below `VIGNETTE_NOOP_BELOW` the vignette blend (`dst * (1 - texel * b)`, texel at most 1) gives every 8-bit value back after rounding to nearest.
    #[test]
    fn vignette_below_the_threshold_changes_no_8_bit_value() {
        let b = super::VIGNETTE_NOOP_BELOW;
        for k in 0..=255u32 {
            let dst = k as f64 / 255.0;
            for texel in [0.0f64, 0.25, 0.5, 1.0] {
                let out = dst * (1.0 - texel * f64::from(b));
                assert_eq!((out * 255.0).round() as u32, k, "dst {k} texel {texel}");
            }
        }
        // (the brightness starts at 1 and eases to the target by a hundredth a frame: a lit scene gets under the threshold, a dark one never does)
        let mut v = 1.0f32;
        let mut frames = 0;
        while v >= b {
            v = (f64::from(v) + (0.0 - f64::from(v)) * 0.01) as f32;
            frames += 1;
        }
        assert!(frames < 1000, "{frames} frames to the threshold");
    }

    #[test]
    fn hsb_matches_the_jdk() {
        // values of `Color.HSBtoRGB` (checked against the JDK 8 implementation)
        assert_eq!(hsb_to_rgb(0.0, 0.0, 1.0), 0xFFFFFFFFu32 as i32);
        assert_eq!(hsb_to_rgb(0.0, 1.0, 1.0), 0xFFFF0000u32 as i32);
        assert_eq!(hsb_to_rgb(1.0 / 3.0, 1.0, 1.0), 0xFF00FF00u32 as i32);
        assert_eq!(hsb_to_rgb(2.0 / 3.0, 1.0, 1.0), 0xFF0000FFu32 as i32);
        assert_eq!(hsb_to_rgb(0.5, 0.7, 0.6), 0xFF2E9999u32 as i32);
        assert_eq!(hsb_to_rgb(0.83, 0.7, 0.6), 0xFF972E99u32 as i32);
        assert_eq!(hsb_to_rgb(0.1, 0.7, 0.6), 0xFF996E2Eu32 as i32);
        assert_eq!(hsb_to_rgb(1.2, 0.7, 0.6), 0xFF84992Eu32 as i32);
        // the hue wraps (the overlay passes cooldown / 50, up to 1.2)
        assert_eq!(hsb_to_rgb(1.2, 0.7, 0.6), hsb_to_rgb(0.2, 0.7, 0.6));
    }
}
