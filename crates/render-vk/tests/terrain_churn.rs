//! P8-4: what the native terrain's arenas hold after growth, replacement, removal and reuse. Validation layer on, **with synchronization
//! validation** (`VK_LAYER_ENABLES` is set before the instance is made): two transfer writes to one range without a barrier between them are a
//! `SYNC-HAZARD-WRITE-AFTER-WRITE` error even where the driver happens to run them in order (lavapipe does; the PC's GPU overlaps them). The
//! terrain's self-check (`Terrain::set_self_check`, `terrain/check.rs`) copies every arena back after the frame's uploads and compares each live
//! range with the mesh it was uploaded for; `check_violations() == 0` is the verdict, with the validation counters at 0 / 0.
//! Needs a Vulkan device (on the GCP VM: Mesa lavapipe); skipping works as in `tests/frame.rs`.

use std::sync::{Arc, Once};

use render_vk::terrain::{compact_layer, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 64;
const H: u32 = 48;
const WHITE: u32 = 0xFFFF_FFFF;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

/// The renderer (validation and synchronization validation on) with the terrain installed and its self-check on for every frame.
fn setup() -> Option<(Renderer, Arc<Terrain>)> {
    static SYNC: Once = Once::new();
    SYNC.call_once(|| {
        if std::env::var_os("VK_LAYER_ENABLES").is_none() {
            std::env::set_var("VK_LAYER_ENABLES", "VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT");
        }
    });
    let options = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync, hdr: false };
    let mut r = match Renderer::new_offscreen(W, H, &options) {
        Ok(r) => r,
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return None;
        }
        Err(e) => panic!("renderer: {e}"),
    };
    let terrain = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
    r.set_world_pass(terrain.clone());
    terrain.set_atlas(32, 32, vec![255u8; 32 * 32 * 4]);
    terrain.set_self_check(1);
    Some((r, terrain))
}

fn perspective(fov_deg: f32, aspect: f32, n: f32, f: f32) -> [f32; 16] {
    let t = 1.0 / (fov_deg.to_radians() / 2.0).tan();
    let mut m = [0f32; 16];
    m[0] = t / aspect;
    m[5] = t;
    m[10] = (f + n) / (n - f);
    m[11] = -1.0;
    m[14] = 2.0 * f * n / (n - f);
    m
}

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

fn params(layer: usize) -> PassParams {
    PassParams {
        layer,
        depth_only: false,
        cam: (64.0, 8.0, 64.0),
        proj: perspective(70.0, W as f32 / H as f32, 0.05, 512.0),
        model_view: IDENTITY,
        fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
        alpha_ref: 0.1,
        lightmap: [WHITE; 256],
    }
}

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }

    fn int(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

/// `quads` quads with distinct positions (every vertex differs from the others', so a stale or zero vertex shows).
fn quads(rng: &mut Rng, quads: usize, alpha: u8) -> Vec<u32> {
    let vert = |p: [f32; 3], uv: [f32; 2]| -> [u32; 8] { [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes([255, 255, 255, alpha]), 0, 0] };
    (0..quads)
        .flat_map(|_| {
            let (x, y, z) = (rng.range(1.0, 10.0), rng.range(1.0, 10.0), rng.range(1.0, 15.0));
            let (w, h) = (rng.range(0.5, 5.0), rng.range(0.5, 5.0));
            // facing +Z, counter-clockwise: the bucket of the quad is the same for all, the vertices are not
            [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].into_iter().flat_map(move |c| vert([c[0], c[1], z], [0.25, 0.25])).collect::<Vec<u32>>()
        })
        .collect()
}

fn layer_of(index: usize, words: Vec<u32>) -> Option<Arc<render_vk::terrain::CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(compact_layer(index, &words, n as i32, 7, true, true, true)))
}

/// A frame that draws every handle in two passes (opaque, translucent), then the self-check's copies of the last frames are compared.
fn frame(r: &mut Renderer, t: &Terrain, opaque: &[u32], water: &[u32]) {
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    t.queue_pass(params(0), opaque);
    t.queue_pass(params(1), water);
    let _ = r.read_frame().expect("read_frame");
    r.end_frame().expect("end_frame");
}

fn finish(r: Renderer, t: Arc<Terrain>, tag: &str) {
    t.check_flush();
    let violations = (t.check_violations(), t.check_messages());
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    let messages = counters.messages();
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{tag}: {:?}", &messages[..messages.len().min(3)]);
    assert_eq!(violations.0, 0, "{tag}: {:?}", violations.1);
}

#[test]
fn an_arena_that_grows_in_a_frame_does_not_overwrite_the_sections_made_in_that_frame() {
    let Some((mut r, t)) = setup() else { return };
    let mut rng = Rng(0xA11C_E5ED);
    // frame 1: the first section; the region's arena of 65 536 vertices is made
    let a = t.upload_section((0, 0, 0), 0, [layer_of(0, quads(&mut rng, 1000, 255)), None]);
    frame(&mut r, &t, &[a[0]], &[]);
    // frame 2: a section in the old capacity (4000 + 8000 vertices) and one that does not fit behind it: the arena grows, by a copy of the old
    // 65 536 vertices over the new buffer, and the second section's upload lies inside that range
    let b = t.upload_section((1, 0, 0), 0, [layer_of(0, quads(&mut rng, 2000, 255)), None]);
    let c = t.upload_section((2, 0, 0), 0, [layer_of(0, quads(&mut rng, 14_000, 255)), None]);
    frame(&mut r, &t, &[a[0], b[0], c[0]], &[]);
    assert!(t.stats().capacity_vertices > 2 * 65_536, "the arena grew: {:?}", t.stats());
    frame(&mut r, &t, &[a[0], b[0], c[0]], &[]);
    finish(r, t, "growth");
}

/// One step of a random churn over a few regions: sections come, are replaced, go.
fn churn(rng: &mut Rng, t: &Terrain, live: &mut Live, step: usize) {
    for _ in 0..rng.int(1, 5) {
        match rng.int(0, 9) {
            // a new section (or a replacement of one that is there), sized like a real one: a few dozen quads to a few thousand
            0..=5 => {
                let key = (rng.int(0, 17) as i32 - 4, rng.int(0, 3) as i32, rng.int(0, 17) as i32 - 4);
                let n = if rng.int(0, 9) == 0 { rng.int(2000, 9000) } else { rng.int(8, 700) } as usize;
                let wq = rng.int(2, 60) as usize;
                let translucent = if rng.int(0, 2) == 0 { layer_of(1, quads(rng, wq, 140)) } else { None };
                let opaque = if rng.int(0, 9) != 0 { layer_of(0, quads(rng, n, 255)) } else { None };
                let h = t.upload_section(key, 0, [opaque, translucent]);
                live.retain(|(k, _)| *k != key);
                if h != [0, 0] {
                    live.push((key, h));
                }
            }
            // a removal
            6..=8 => {
                if !live.is_empty() {
                    let i = rng.int(0, live.len() as u64 - 1) as usize;
                    let (key, h) = live.swap_remove(i);
                    t.remove_section(key, h);
                }
            }
            // a section that becomes empty: removed by an upload without layers
            _ => {
                if !live.is_empty() {
                    let i = rng.int(0, live.len() as u64 - 1) as usize;
                    let (key, _) = live.swap_remove(i);
                    assert_eq!(t.upload_section(key, 0, [None, None]), [0, 0], "step {step}");
                }
            }
        }
    }
}

#[test]
fn random_churn_over_several_regions_keeps_every_range_as_uploaded() {
    let Some((mut r, t)) = setup() else { return };
    let mut rng = Rng(0x5EED_0FC4_A005);
    let mut live: Live = Vec::new();
    for step in 0..240 {
        churn(&mut rng, &t, &mut live, step);
        let opaque: Vec<u32> = live.iter().map(|(_, h)| h[0]).filter(|&h| h != 0).collect();
        let water: Vec<u32> = live.iter().map(|(_, h)| h[1]).filter(|&h| h != 0).collect();
        frame(&mut r, &t, &opaque, &water);
    }
    assert!(t.stats().sections > 0 && t.stats().regions >= 2, "{:?}", t.stats());
    finish(r, t, "churn");
}

type Live = Vec<((i32, i32, i32), [u32; 2])>;

/// The sections of column `x` (nine columns along z, four sections each, the lowest with a translucent layer too) are made.
fn load_column(t: &Terrain, rng: &mut Rng, live: &mut Live, x: i32) {
    for z in 0..9 {
        for y in 0..4 {
            let key = (x, y, z);
            let n = rng.int(10, 900) as usize;
            let opaque = layer_of(0, quads(rng, n, 255));
            let translucent = if y == 0 { layer_of(1, quads(rng, 20, 140)) } else { None };
            live.push((key, t.upload_section(key, 0, [opaque, translucent])));
        }
    }
}

fn unload_column(t: &Terrain, live: &mut Live, x: i32) {
    live.retain(|&(key, h)| {
        if key.0 == x {
            t.remove_section(key, h);
            false
        } else {
            true
        }
    });
}

#[test]
fn flying_out_and_back_loads_and_unloads_columns_and_the_regions_come_and_go() {
    let Some((mut r, t)) = setup() else { return };
    let mut rng = Rng(0x00F1_7007);
    let mut live: Live = Vec::new();
    // a window of 9 columns along x that moves 40 columns out and back: the columns ahead are made, the columns behind removed; regions of
    // 8 columns appear and, once empty and released, go
    let mut at = 0;
    for x in -4..=4 {
        load_column(&t, &mut rng, &mut live, x);
    }
    let path: Vec<i32> = (0..40).chain((0..40).rev()).collect();
    for &cx in &path {
        while at != cx {
            let dir = if cx > at { 1 } else { -1 };
            load_column(&t, &mut rng, &mut live, at + dir * 5);
            unload_column(&t, &mut live, at - dir * 4);
            at += dir;
        }
        let opaque: Vec<u32> = live.iter().map(|(_, h)| h[0]).filter(|&h| h != 0).collect();
        let water: Vec<u32> = live.iter().map(|(_, h)| h[1]).filter(|&h| h != 0).collect();
        frame(&mut r, &t, &opaque, &water);
    }
    // everything unloaded, a few frames for the frames in flight: the regions are gone
    for (key, h) in live.drain(..) {
        t.remove_section(key, h);
    }
    for _ in 0..6 {
        frame(&mut r, &t, &[], &[]);
    }
    assert_eq!((t.stats().sections, t.stats().regions), (0, 0), "{:?}", t.stats());
    finish(r, t, "fly");
}

#[test]
fn the_self_check_reports_a_range_that_is_not_the_mesh_it_expects() {
    let Some((mut r, t)) = setup() else { return };
    let mut rng = Rng(0x0BAD_5EC7);
    let a = t.upload_section((0, 0, 0), 0, [layer_of(0, quads(&mut rng, 100, 255)), None]);
    frame(&mut r, &t, &[a[0]], &[]);
    t.check_flush();
    assert_eq!(t.check_violations(), 0, "{:?}", t.check_messages());
    // another mesh of the same size is expected: what the arena holds differs from it, from its first vertex
    assert!(t.check_expect((0, 0, 0), 0, layer_of(0, quads(&mut rng, 100, 255)).unwrap()));
    frame(&mut r, &t, &[a[0]], &[]);
    t.check_flush();
    // (a frame read back mid-frame records its transfers twice and finds the range twice: it is one violation)
    assert_eq!(t.check_violations(), 1, "{:?}", t.check_messages());
    frame(&mut r, &t, &[a[0]], &[]);
    t.check_flush();
    assert_eq!(t.check_violations(), 1, "a range that is still wrong is not counted again: {:?}", t.check_messages());
    assert!(t.check_messages()[0].contains("vertex 0 of the range differs"), "{:?}", t.check_messages());
    // a mesh of another size: the range does not hold it
    assert!(t.check_expect((0, 0, 0), 0, layer_of(0, quads(&mut rng, 7, 255)).unwrap()));
    frame(&mut r, &t, &[a[0]], &[]);
    t.check_flush();
    assert_eq!(t.check_violations(), 2, "{:?}", t.check_messages());
    assert!(t.check_messages().iter().any(|m| m.contains("holds 400 vertices but the mesh has 28")), "{:?}", t.check_messages());
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn a_section_removed_while_a_frame_is_in_progress_keeps_its_slot_and_range_until_that_frame_is_done() {
    use render_vk::WorldPass;
    let Some((r, t)) = setup() else { return };
    let mut rng = Rng(0x7A6);
    // two frames in flight (a window; the frame loop passes this number): driven by hand, the bookkeeping needs no frame
    let layers = |rng: &mut Rng| [layer_of(0, quads(rng, 10, 255)), None];
    t.begin_frame(1, 2);
    let a = t.upload_section((0, 0, 0), 0, layers(&mut rng));
    // frame 2 is in progress; it may have drawn A already when A is removed
    t.remove_section((0, 0, 0), a);
    t.end_frame();
    // frame 3 begins: frame 1 is done, frame 2 may still run: A's slot must not be reused
    t.begin_frame(2, 2);
    let b = t.upload_section((1, 0, 0), 0, layers(&mut rng));
    assert_ne!(b[0], a[0], "the slot of a section removed in frame 2 is free when frame 2 is done, not before");
    t.end_frame();
    // frame 4 begins: frame 2 is done
    t.begin_frame(3, 2);
    let c = t.upload_section((2, 0, 0), 0, layers(&mut rng));
    assert_eq!(c[0], a[0], "now the slot is back");
    t.end_frame();
    // a removal between two frames has the tag of the last submitted frame: it is free once that one is done
    t.remove_section((2, 0, 0), c);
    t.begin_frame(4, 2);
    let d = t.upload_section((3, 0, 0), 0, layers(&mut rng));
    assert_ne!(d[0], c[0], "frame 4 (the last submitted when it was removed) may still run");
    t.end_frame();
    t.begin_frame(5, 2);
    let e = t.upload_section((4, 0, 0), 0, layers(&mut rng));
    assert_eq!(e[0], c[0]);
    t.end_frame();
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn an_upload_that_is_not_wanted_any_more_is_not_copied_into_a_slot_that_another_section_may_get() {
    let Some((r, t)) = setup() else { return };
    let mut rng = Rng(0x57A1E);
    let two = |rng: &mut Rng| [layer_of(0, quads(rng, 20, 255)), layer_of(1, quads(rng, 5, 140))];
    let a = t.upload_section((0, 0, 0), 0, two(&mut rng));
    assert_eq!(t.pending_uploads(), 2, "both layers wait for the next frame's copies");
    // replaced before any frame: the first upload's copies are dropped with it
    let a2 = t.upload_section((0, 0, 0), 0, two(&mut rng));
    assert_ne!(a2, a);
    assert_eq!(t.pending_uploads(), 2);
    // a handle of the replaced upload removes nothing
    t.remove_section((0, 0, 0), a);
    assert_eq!(t.pending_uploads(), 2);
    t.remove_section((0, 0, 0), a2);
    assert_eq!(t.pending_uploads(), 0, "a removed section copies nothing");
    let b = t.upload_section((1, 0, 0), 0, two(&mut rng));
    assert_eq!(t.pending_uploads(), 2);
    assert_eq!(t.upload_section((1, 0, 0), 0, [None, None]), [0, 0]);
    assert_eq!(t.pending_uploads(), 0, "a section made empty copies nothing");
    let _ = b;
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}
