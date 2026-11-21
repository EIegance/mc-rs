//! GP-6: the terrain arenas written in place (unified memory: the vertex arenas and the palette buffer are device-local host-visible memory and a
//! section's bytes go straight into its range, no staging copy). Validation layer on with synchronization validation, and the terrain's self-check
//! (every live range of every arena read back after the frame's uploads and compared with the mesh it was uploaded for): `check_violations() == 0` and
//! the validation counters at 0 / 0 are the verdict, as in `tests/terrain_churn.rs`, and the same scenes are run with the path forced off to show the two
//! agree. The in-place path is forced with `Terrain::with_in_place(.., Some(true))`, so the test runs on a discrete GPU with a mappable device-local type
//! (the RTX's resizable BAR) as well as on lavapipe (where the device is unified memory and the path is on by itself).
//! Needs a Vulkan device (on the GCP VM: Mesa lavapipe); skipping works as in `tests/frame.rs`.

use std::sync::{Arc, Once};

use render_vk::terrain::{compact_layer, CompactLayer, Fog, FogMode, PassParams, Terrain, TerrainFilter};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 64;
const H: u32 = 48;
const WHITE: u32 = 0xFFFF_FFFF;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

/// The renderer with the terrain (arenas in place or staged) and its self-check on for every frame; None when there is no device.
fn setup(in_place: bool, palette: bool) -> Option<(Renderer, Arc<Terrain>)> {
    static SYNC: Once = Once::new();
    SYNC.call_once(|| {
        if std::env::var_os("VK_LAYER_ENABLES").is_none() {
            std::env::set_var("VK_LAYER_ENABLES", "VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT");
        }
    });
    let options = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync };
    let mut r = match Renderer::new_offscreen(W, H, &options) {
        Ok(r) => r,
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return None;
        }
        Err(e) => panic!("renderer: {e}"),
    };
    let terrain = Arc::new(Terrain::with_in_place(r.device().clone(), TerrainFilter::default(), Some(in_place)).expect("terrain"));
    r.set_world_pass(terrain.clone());
    terrain.set_atlas(32, 32, vec![255u8; 32 * 32 * 4]);
    terrain.set_vertex_palette(palette);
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
            [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].into_iter().flat_map(move |c| vert([c[0], c[1], z], [0.25, 0.25])).collect::<Vec<u32>>()
        })
        .collect()
}

fn layer_of(index: usize, words: &[u32]) -> Option<Arc<CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(compact_layer(index, words, n as i32, 7, true, true, true)))
}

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

type Live = Vec<((i32, i32, i32), [u32; 2])>;

/// One step of a random churn over a few regions (sections made, replaced, removed), as `tests/terrain_churn.rs` does.
fn churn(rng: &mut Rng, t: &Terrain, live: &mut Live) {
    for _ in 0..rng.int(1, 5) {
        match rng.int(0, 9) {
            0..=5 => {
                let key = (rng.int(0, 17) as i32 - 4, rng.int(0, 3) as i32, rng.int(0, 17) as i32 - 4);
                let n = if rng.int(0, 9) == 0 { rng.int(2000, 9000) } else { rng.int(8, 700) } as usize;
                let wq = rng.int(2, 60) as usize;
                let translucent = if rng.int(0, 2) == 0 { layer_of(1, &quads(rng, wq, 140)) } else { None };
                let opaque = if rng.int(0, 9) != 0 { layer_of(0, &quads(rng, n, 255)) } else { None };
                let h = t.upload_section(key, 0, [opaque, translucent]);
                live.retain(|(k, _)| *k != key);
                if h != [0, 0] {
                    live.push((key, h));
                }
            }
            _ => {
                if !live.is_empty() {
                    let i = rng.int(0, live.len() as u64 - 1) as usize;
                    let (key, h) = live.swap_remove(i);
                    t.remove_section(key, h);
                }
            }
        }
    }
}

fn handles(live: &Live) -> (Vec<u32>, Vec<u32>) {
    (live.iter().map(|(_, h)| h[0]).filter(|&h| h != 0).collect(), live.iter().map(|(_, h)| h[1]).filter(|&h| h != 0).collect())
}

fn run_churn(in_place: bool, palette: bool, tag: &str) {
    let Some((mut r, t)) = setup(in_place, palette) else { return };
    let mut rng = Rng(0x06B6_0F5E_ED00);
    let mut live: Live = Vec::new();
    for _ in 0..240 {
        churn(&mut rng, &t, &mut live);
        let (opaque, water) = handles(&live);
        frame(&mut r, &t, &opaque, &water);
    }
    let s = t.stats();
    assert!(s.sections > 0 && s.regions >= 2, "{s:?}");
    if in_place && r.device().instance().caps().memory.device_local_host_coherent_bytes > 0 {
        assert!(s.total_direct_bytes > 0, "{tag}: nothing was written in place: {s:?}");
        assert!(s.total_direct_bytes <= s.total_uploaded_bytes, "{tag}: {s:?}");
    }
    if !in_place {
        assert_eq!(s.total_direct_bytes, 0, "{tag}: the staged path writes nothing in place: {s:?}");
    }
    finish(r, t, tag);
}

#[test]
fn random_churn_with_the_arenas_written_in_place_keeps_every_range_as_uploaded() {
    run_churn(true, false, "in place");
}

#[test]
fn random_churn_with_the_arenas_written_in_place_and_the_palette_vertex() {
    run_churn(true, true, "in place, palette");
}

#[test]
fn random_churn_with_the_staged_copies_writes_nothing_in_place() {
    run_churn(false, false, "staged");
    run_churn(false, true, "staged, palette");
}

#[test]
fn an_arena_that_grows_with_in_place_uploads_keeps_the_sections_of_that_frame_and_the_next() {
    for palette in [false, true] {
        let Some((mut r, t)) = setup(true, palette) else { return };
        let mut rng = Rng(0xA11C_E5ED);
        let a = t.upload_section((0, 0, 0), 0, [layer_of(0, &quads(&mut rng, 1000, 255)), None]);
        frame(&mut r, &t, &[a[0]], &[]);
        // a section in the old capacity and one that does not fit behind it: the arena grows by a copy of the old contents over the new buffer, and
        // the section lying inside the old range must not be overwritten by it (it is staged in this frame and the next one, written in place after)
        let b = t.upload_section((1, 0, 0), 0, [layer_of(0, &quads(&mut rng, 2000, 255)), None]);
        let c = t.upload_section((2, 0, 0), 0, [layer_of(0, &quads(&mut rng, 14_000, 255)), None]);
        frame(&mut r, &t, &[a[0], b[0], c[0]], &[]);
        assert!(t.stats().capacity_vertices > 2 * 65_536, "the arena grew: {:?}", t.stats());
        // frames after the growth: uploads into the grown arena go in place again
        let mut handles = vec![a[0], b[0], c[0]];
        for i in 0..6 {
            let d = t.upload_section((3 + i, 0, 0), 0, [layer_of(0, &quads(&mut rng, 300, 255)), None]);
            handles.push(d[0]);
            frame(&mut r, &t, &handles, &[]);
        }
        assert!(t.stats().total_direct_bytes > 0 || r.device().instance().caps().memory.device_local_host_coherent_bytes == 0,"{:?}", t.stats());
        finish(r, t, "growth in place");
    }
}

#[test]
fn a_layer_sorted_again_in_its_place_is_staged_and_the_arena_holds_the_new_order() {
    let Some((mut r, t)) = setup(true, false) else { return };
    let mut rng = Rng(0x0050_47ED);
    let words = quads(&mut rng, 40, 140);
    // the first section of an empty terrain takes table slot 0: its draw handle is 1
    let id = t.new_id();
    t.upload_section_id(id, (0, 0, 0), 0, [layer_of(0, &quads(&mut rng, 30, 255)), layer_of(1, &words)]);
    frame(&mut r, &t, &[1], &[1]);
    let direct_before = t.stats().total_direct_bytes;
    // the same quads, the last first: the same size, another order
    let mut sorted = Vec::with_capacity(words.len());
    for q in words.chunks(32).rev() {
        sorted.extend_from_slice(q);
    }
    for _ in 0..3 {
        t.resort_section_id(id, (0, 0, 0), layer_of(1, &sorted).expect("layer"));
        frame(&mut r, &t, &[1], &[1]);
        t.resort_section_id(id, (0, 0, 0), layer_of(1, &words).expect("layer"));
        frame(&mut r, &t, &[1], &[1]);
    }
    assert_eq!(t.stats().total_direct_bytes, direct_before, "a re-sorted layer is copied by the GPU after the frames in flight, never written in place");
    finish(r, t, "resort");
}

#[test]
fn an_empty_terrain_and_a_terrain_dropped_with_uploads_pending_are_fine_in_place() {
    let Some((mut r, t)) = setup(true, false) else { return };
    // frames with nothing
    for _ in 0..3 {
        frame(&mut r, &t, &[], &[]);
    }
    let mut rng = Rng(0xD0D0);
    // an upload that never gets a frame
    let _ = t.upload_section((0, 0, 0), 0, [layer_of(0, &quads(&mut rng, 10, 255)), None]);
    assert_eq!(t.pending_uploads(), 1);
    finish(r, t, "empty");
}

/// GP-6's A/B on a device whose memory is the CPU's (lavapipe on the VM: the GPU's copy is a CPU memcpy too, the stand-in for the shared bus of an
/// iGPU): the median wall time of a frame that uploads about 10 MB of sections (24 of 4000 quads, replaced in turn over 96 keys), staged against in
/// place, interleaved rounds, no validation. Prints the numbers (the job log); the assertions are only that both sides upload the same bytes and
/// that the staged side wrote nothing in place.
#[test]
fn streaming_frames_staged_against_in_place_on_a_unified_memory_stand_in() {
    fn run(in_place: bool) -> Option<(f64, u64, u64)> {
        let options = RendererOptions { validation: false, gpu_timer: false, want: PresentWant::Vsync };
        let mut r = match Renderer::new_offscreen(W, H, &options) {
            Ok(r) => r,
            Err(VkError::Load(_) | VkError::NoDevice | VkError::Unsupported(_)) => return None,
            Err(e) => panic!("renderer: {e}"),
        };
        let t = Arc::new(Terrain::with_in_place(r.device().clone(), TerrainFilter::default(), Some(in_place)).expect("terrain"));
        r.set_world_pass(t.clone());
        t.set_atlas(32, 32, vec![255u8; 32 * 32 * 4]);
        let mut rng = Rng(0x00BE_7C04);
        let pool: Vec<Arc<CompactLayer>> = (0..8).map(|_| layer_of(0, &quads(&mut rng, 4000, 255)).expect("layer")).collect();
        let mut handles: Vec<u32> = vec![0; 96];
        let mut times = Vec::new();
        for f in 0..48usize {
            for k in 0..24usize {
                let i = (f * 24 + k) % 96;
                let key = (i as i32 % 12, i as i32 / 12 % 4, i as i32 / 48);
                let h = t.upload_section(key, 0, [Some(pool[(f + k) % pool.len()].clone()), None]);
                handles[i] = h[0];
            }
            let draw: Vec<u32> = handles.iter().copied().filter(|&h| h != 0).collect();
            let t0 = std::time::Instant::now();
            frame(&mut r, &t, &draw, &[]);
            if f >= 8 {
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        times.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        let s = t.stats();
        Some((times[times.len() / 2], s.total_uploaded_bytes, s.total_direct_bytes))
    }
    let (mut staged, mut direct) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        let Some(a) = run(false) else { return };
        let Some(b) = run(true) else { return };
        assert_eq!(a.1, b.1, "the same bytes are uploaded either way");
        assert_eq!(a.2, 0);
        staged.push(a.0);
        direct.push(b.0);
        eprintln!("[gp6-ab] round: staged {:.3} ms, in place {:.3} ms, {} MB uploaded, {} MB of it in place", a.0, b.0, b.1 >> 20, b.2 >> 20);
    }
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        v[v.len() / 2]
    };
    eprintln!("[gp6-ab] median of the rounds: staged {:.3} ms, in place {:.3} ms", med(&mut staged), med(&mut direct));
}
