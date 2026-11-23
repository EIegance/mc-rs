//! P19-5 probe (LOD-FIX-B; headless): how many sections of the resident pyramid can need AO side data (`render_vk::lod::SIDE_WORDS` = 16 Mi words, 1 229 words a
//! section: about 13 650 sections) at the settings the user plays. A section with solid faces of level 0..=2 gets side data (`AO_MAX_LEVEL`); when the arena
//! is full the section uploads with none and the shader returns AO 1 (one patch with no ambient occlusion, nothing logged before LOD-FIX-B's counter).
//!
//! The pyramid (the plan's leaves and their ancestors, as `LodView` keeps it resident) is exact; the sections per node are an estimate (a column node of level L
//! is `32 << L` blocks wide and its sections are `32 << L` blocks tall: terrain 40..110 blocks high crosses 3 sections at level 0, 2 at level 1, 1 to 2 at level 2).
//! `cargo test -p mc-lod --test side_budget_probe -- --nocapture` prints the table.
use mc_lod::select::{pyramid, select, SelectParams};

/// The side arena: 16 Mi words, 1 229 words per section (a 32^3 occupancy bit set plus the border: `render_vk::lod`).
const SIDE_SECTIONS: usize = (16 << 20) / 1229;

/// (sections a node holds with solid faces for the levels 0, 1, 2): low and high estimate.
const SECTIONS_LOW: [usize; 3] = [2, 1, 1];
const SECTIONS_HIGH: [usize; 3] = [4, 3, 2];

struct Row {
    levels: [usize; 8],
    low: usize,
    high: usize,
}

fn row(render_chunks: i64, lod_chunks: f64, quality_px: f64, hold: bool) -> Row {
    // (the plan cover without the ring: the real window less the hold margin, or none for a window of 33 columns or fewer: `lod_ring::plan_hold_cover`)
    let cover = if hold && render_chunks * 2 + 1 > 33 { let r = (render_chunks - 2) * 16; Some((-r, -r, r + 16, r + 16)) } else { None };
    let leaves = select(&SelectParams::new(8.0, 8.0, cover, lod_chunks * 16.0, quality_px));
    let all = pyramid(&leaves, mc_lod::DEFAULT_TOP_LEVEL);
    let mut levels = [0usize; 8];
    for n in &all {
        levels[n.level as usize] += 1;
    }
    let (mut low, mut high) = (0, 0);
    for l in 0..3 {
        low += levels[l] * SECTIONS_LOW[l];
        high += levels[l] * SECTIONS_HIGH[l];
    }
    Row { levels, low, high }
}

#[test]
fn side_arena_budget_at_the_settings_the_user_plays() {
    println!("side arena holds {SIDE_SECTIONS} sections");
    println!("{:>4} {:>5} {:>4} {:>6} | nodes L0..L5 | side sections low..high", "RD", "LOD", "px", "cover");
    let mut worst = 0;
    let mut table = String::new();
    for &(rd, lod, px) in &[(12i64, 64.0, 2.0), (16, 128.0, 2.0), (32, 256.0, 2.0), (32, 256.0, 1.0), (24, 192.0, 1.0)] {
        for hold in [true, false] {
            let r = row(rd, lod, px, hold);
            let line = format!("{rd:>4} {lod:>5} {px:>4} {:>6} | {:?} | {}..{} ({:.0}..{:.0} % of the arena)", if hold { "hold" } else { "none" }, &r.levels[..6], r.low, r.high, r.low as f64 * 100.0 / SIDE_SECTIONS as f64, r.high as f64 * 100.0 / SIDE_SECTIONS as f64);
            println!("{line}");
            table += &format!("{line}
");
            worst = worst.max(r.high);
            assert!(r.levels[0] > 0 || lod < 8.0, "the plan has level 0 nodes");
        }
    }
    println!("worst case estimate {worst} sections");
    // (a job's summary shows the output of failing tests only: `LODFB_PROBE_PRINT=1` makes this one fail with the table in its message)
    assert!(std::env::var_os("LODFB_PROBE_PRINT").is_none(), "side arena {SIDE_SECTIONS} sections
{table}worst case estimate {worst}");
}
