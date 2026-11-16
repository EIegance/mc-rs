//! The pure parts of the render distance's bookkeeping (VK-RD, `docs/decisions/pending/vk-rd-render-distance.md`): what the server is seen to
//! send, the fog's far distance, and when a moved render distance rebuilds the window. `game.rs` holds the state and calls these.

use crate::render_world::WINDOW_CUSTOM;

/// Ticks a moved window key must stay before the window and the mesh queue are made again.
pub const TICKS_TO_APPLY: u32 = 10;

/// The smallest of the four runs of loaded chunks (`has(x, z)`) that start next to the player's chunk (`px`, `pz`) and go out along the axes, each
/// counted up to `limit`: how far the server sends in every direction.
pub fn axis_runs_min(has: impl Fn(i32, i32) -> bool, px: i32, pz: i32, limit: i32) -> i32 {
    let run = |dx: i32, dz: i32| (1..=limit).take_while(|k| has(px + dx * k, pz + dz * k)).count() as i32;
    run(1, 0).min(run(-1, 0)).min(run(0, 1)).min(run(0, -1))
}

/// Measured on the bench world at render distance 32 / 48 / 64 / 80 (RD-80, `tools/scripts/rd_extreme_bench.py`): the client's system memory and video memory
/// peak grew with the number of columns of the window, `(2 * chunks + 1)^2`: about 0.28 MB and 0.36 MB per column on top of 0.4 GB and 0.65 GB.
const RAM_MB_PER_COLUMN: f64 = 0.28;
const RAM_MB_BASE: f64 = 400.0;
const VRAM_MB_PER_COLUMN: f64 = 0.36;
const VRAM_MB_BASE: f64 = 650.0;

/// The memory a render distance of `chunks` chunks needs, in MB: (system memory, video memory). An estimate from the bench world, not a promise.
pub fn memory_estimate_mb(chunks: i32) -> (u32, u32) {
    let columns = f64::from((2 * chunks.max(0) + 1).pow(2));
    ((RAM_MB_BASE + RAM_MB_PER_COLUMN * columns).round() as u32, (VRAM_MB_BASE + VRAM_MB_PER_COLUMN * columns).round() as u32)
}

/// The estimate next to the render distance slider above 32 chunks ("~18 GB": system and video memory together, which is what counts on a GPU that
/// shares the system's); none up to 32, where the game has always been.
pub fn memory_label(chunks: i32) -> Option<String> {
    if chunks <= crate::gfx_options::RENDER_DISTANCE_PLAIN_MAX {
        return None;
    }
    let (ram, vram) = memory_estimate_mb(chunks);
    Some(format!("~{} GB", ((ram + vram) as f64 / 1024.0).round() as u32))
}

/// The radius a server is seen to send on this connection (0 in single player and before anything arrived); `Game` keeps it up to date, the slider's label reads it.
static SERVED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn served_radius() -> i32 {
    SERVED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_served_radius(r: i32) {
    SERVED.store(r, std::sync::atomic::Ordering::Relaxed);
}

/// The slider's label when the game draws less than the slider says (the Vulkan renderer's `asked` chunks): the effective distance, and why. Extended View Distance
/// off limits the game to 32 chunks; a server (its radius `served` as seen, 0 unknown) sends only its view distance. None: the slider's number is what is drawn.
pub fn cap_label(asked: i32, extended: bool, served: i32) -> Option<String> {
    let eff = crate::gfx_options::limit_render_distance(asked, extended);
    if served > 0 && served < eff {
        Some(format!("{served} chunks (server max)"))
    } else if eff < asked {
        Some(format!("{eff} chunks (Extended View off)"))
    } else {
        None
    }
}

/// One sample of the served radius, the server's view distance as far as it has been seen: the highest radius any sample saw (P8-5). It never falls,
/// whatever is loaded at the moment (chunks arrive a ring at a time, a walk leaves the back ring behind): the fog must not move with the loaded set.
pub fn served_step(radius: i32, seen: i32) -> i32 {
    radius.max(seen)
}

/// The fog's far distance in blocks: the render distance's `blocks`, as vanilla (`GameRenderer.farPlaneDistance`): it never follows what the
/// server has sent (user 2026-10-20: a fog that crept outward while chunks arrived). The other arguments are kept for the callers and unused.
pub fn fog_far(blocks: i32, _custom: bool, _in_world: bool, _on_server: bool, _served: i32) -> i32 {
    blocks
}

/// `GameOptions::window_key`: the preset (`viewDistance`, 0..=3), or with a custom render distance of `custom` chunks the key [`WINDOW_CUSTOM`] + chunks.
pub fn window_key(preset: i32, custom: Option<i32>) -> i32 {
    custom.map_or(preset, |c| WINDOW_CUSTOM + c)
}

/// `GameOptions::view_preset`: the preset the preset-keyed code reads (a custom distance follows the preset nearest below it).
pub fn view_preset(preset: i32, custom: Option<i32>) -> i32 {
    custom.map_or(preset, crate::gfx_options::preset_of)
}

/// `GameOptions::render_distance_blocks`: `256 >> preset` blocks, or `16 *` the custom chunks.
pub fn distance_blocks(preset: i32, custom: Option<i32>) -> i32 {
    custom.map_or(256 >> preset, |c| c * 16)
}

/// Whether a window key involves a custom render distance (a key from [`WINDOW_CUSTOM`] on).
pub fn custom_involved(a: i32, b: i32) -> bool {
    a >= WINDOW_CUSTOM || b >= WINDOW_CUSTOM
}

/// One tick of a moved window key `key` (the window was made for another): the pending key and its ticks, and whether to make the window again now.
pub fn debounce(pending: (i32, u32), key: i32) -> ((i32, u32), bool) {
    let ticks = if pending.0 == key { pending.1 + 1 } else { 1 };
    if ticks >= TICKS_TO_APPLY {
        ((0, 0), true)
    } else {
        ((key, ticks), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_axis_runs_stop_at_the_first_missing_chunk_and_the_smallest_counts() {
        let square = |r: i32| move |x: i32, z: i32| x.abs() <= r && z.abs() <= r;
        assert_eq!(axis_runs_min(square(10), 0, 0, 32), 10);
        assert_eq!(axis_runs_min(square(10), 0, 0, 5), 5, "up to the limit");
        assert_eq!(axis_runs_min(|_, _| false, 3, 4, 32), 0, "nothing next to the player");
        // an old window elsewhere does not count: the runs start at the player
        let two = |x: i32, z: i32| (x.abs() <= 6 && z.abs() <= 6) || (x - 100).abs() <= 20 && (z - 100).abs() <= 20;
        assert_eq!(axis_runs_min(two, 0, 0, 32), 6);
        assert_eq!(axis_runs_min(two, 100, 100, 32), 20);
        // a window that is off-centre: the smallest side
        let off = |x: i32, z: i32| (-3..=9).contains(&x) && (-8..=8).contains(&z);
        assert_eq!(axis_runs_min(off, 0, 0, 32), 3);
        assert_eq!(axis_runs_min(off, 2, 0, 32), 5);
    }

    #[test]
    fn the_memory_estimate_follows_the_measurements_and_shows_only_above_32() {
        // the measured peaks at 32 / 48 / 64 / 80 (MB): RAM 1630 2861 4437 7568, VRAM 2166 4022 7094 9973; the estimate is within 15 % of each
        for (chunks, ram, vram) in [(32, 1630.0, 2166.0), (48, 2861.0, 4022.0), (64, 4437.0, 7094.0), (80, 7568.0, 9973.0)] {
            let (r, v) = memory_estimate_mb(chunks);
            assert!((f64::from(r) / ram - 1.0).abs() < 0.15, "{chunks} ram {r} vs {ram}");
            assert!((f64::from(v) / vram - 1.0).abs() < 0.15, "{chunks} vram {v} vs {vram}");
        }
        assert_eq!((memory_label(2), memory_label(16), memory_label(32)), (None, None, None));
        assert_eq!(memory_label(80).as_deref(), Some("~17 GB"));
        assert!(memory_label(33).is_some() && memory_estimate_mb(0).0 > 0);
    }

    #[test]
    fn the_cap_label_names_why_less_is_drawn() {
        assert_eq!(cap_label(80, false, 0).as_deref(), Some("32 chunks (Extended View off)"));
        assert_eq!(cap_label(33, false, 0).as_deref(), Some("32 chunks (Extended View off)"));
        assert_eq!(cap_label(80, true, 0), None);
        assert_eq!(cap_label(32, false, 0), None);
        assert_eq!(cap_label(80, true, 32).as_deref(), Some("32 chunks (server max)"));
        assert_eq!(cap_label(80, false, 20).as_deref(), Some("20 chunks (server max)"));
        assert_eq!(cap_label(12, true, 32), None, "a server that sends more than asked");
        assert_eq!(cap_label(32, false, 32), None);
    }

    #[test]
    fn the_served_radius_only_rises() {
        assert_eq!(served_step(5, 7), 7);
        assert_eq!(served_step(5, 5), 5);
        assert_eq!(served_step(5, 4), 5, "what is loaded now does not lower what the server has been seen to send");
        assert_eq!(served_step(0, 0), 0);
        // a join (the rings arrive one after another), then a long walk with the back ring gone and the front ring loading: the radius never moves back
        let mut r = 0;
        let mut seen_radii = Vec::new();
        for seen in [0, 1, 2, 4, 7, 10, 9, 9, 10, 8, 3, 0, 9] {
            r = served_step(r, seen);
            seen_radii.push(r);
        }
        assert_eq!(seen_radii, [0, 1, 2, 4, 7, 10, 10, 10, 10, 10, 10, 10, 10]);
    }

    #[test]
    fn the_fog_is_the_render_distance_whatever_the_server_has_sent() {
        for served in [0, 1, 3, 10, 40] {
            for (custom, in_world, on_server) in [(true, true, true), (true, true, false), (false, true, true), (true, false, true)] {
                assert_eq!(fog_far(512, custom, in_world, on_server, served), 512);
            }
        }
        assert_eq!(fog_far(128, true, true, true, 10), 128);
    }

    #[test]
    fn a_moved_key_is_applied_after_ten_ticks_and_a_further_move_starts_over() {
        let mut p = (0, 0);
        assert_eq!(TICKS_TO_APPLY, 10, "half a second");
        for tick in 1..10 {
            let (np, apply) = debounce(p, 112);
            p = np;
            assert!(!apply, "tick {tick}");
            assert_eq!(p, (112, tick));
        }
        let (p2, apply) = debounce(p, 112);
        assert!(apply);
        assert_eq!(p2, (0, 0));
        // another key before the end: the count starts over
        let (p3, _) = debounce((112, 9), 120);
        assert_eq!(p3, (120, 1));
    }

    #[test]
    fn the_options_read_the_preset_unless_a_custom_distance_is_set() {
        for p in 0..=3 {
            assert_eq!((window_key(p, None), view_preset(p, None), distance_blocks(p, None)), (p, p, 256 >> p));
        }
        assert_eq!(window_key(0, Some(24)), WINDOW_CUSTOM + 24);
        assert_eq!(window_key(3, Some(2)), WINDOW_CUSTOM + 2);
        assert_eq!([2, 4, 8, 16, 32].map(|c| view_preset(1, Some(c))), [3, 2, 1, 0, 0]);
        assert_eq!([2, 4, 8, 16, 32].map(|c| distance_blocks(1, Some(c))), [32, 64, 128, 256, 512]);
        // the presets' own distances give the presets' own blocks
        for p in 0..=3 {
            assert_eq!(distance_blocks(p, Some(crate::gfx_options::preset_chunks(p))), 256 >> p);
        }
        // and a custom key's window is the window of the same chunks
        assert_eq!(crate::render_world::chunk_count(window_key(0, Some(12))), 25);
    }

    #[test]
    fn only_a_key_of_a_custom_distance_involves_one() {
        assert!(!custom_involved(0, 3));
        assert!(custom_involved(WINDOW_CUSTOM + 2, 1));
        assert!(custom_involved(1, WINDOW_CUSTOM));
        assert!(!custom_involved(WINDOW_CUSTOM - 1, 0));
    }
}
