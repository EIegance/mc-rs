//! The translucent sort (option `translucent_sort`, not vanilla, default on; `docs/decisions/pending/translucent-sort.md`): the translucent layer
//! (water, ice, portals, stained glass and panes) drawn the way modern Minecraft / Sodium draw it. 1.6.4 draws that layer near to far with fancy
//! water's depth-only pass first, so only the nearest translucent surface shows (water behind glass, glass behind water and the far faces of a glass
//! block are lost) and never culls a back face.
//!
//! With the option on:
//! - the quads of a section's translucent layer are sorted back to front from the eye (distance of the quad's centre), at the mesh on the meshing
//!   worker (from the eye of [`set_eye`]) and again on the sort worker ([`Worker`]) when the eye has moved enough (see [`moved_enough`]): the frame
//!   thread only hands the job over and uploads the result;
//! - the sections are drawn far to near (`WorldRenderer::render_pass`), the colour pass with the depth test, without depth writes and with the back
//!   faces culled, then a depth-only pass so that what is drawn later (the block outline, the rain, the clouds) is hidden by the surfaces as before;
//! - water quads are meshed twice, the second facing the other way, so that water is seen from below and from inside as before the culling.
//!
//! A layer whose quads all lie in one plane (the surface of a still lake or sea) is never sorted: its quads cannot cover one another.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use render_gl::TessBuffer;

use crate::terrain_sink::{Prepared, SectionKey, SectionPreparer};

/// Words of a vertex of a terrain batch.
const VERTEX_WORDS: usize = 8;
/// Words of a quad.
const QUAD_WORDS: usize = 4 * VERTEX_WORDS;

/// The translucent layer of a section in the mesher's order, the source of every sort of it, with the centres of its quads (section-relative).
pub struct SortSource {
    pub buf: TessBuffer,
    pub centres: Vec<[f32; 3]>,
}

impl SortSource {
    pub fn new(buf: TessBuffer) -> SortSource {
        let centres = quad_centres(&buf);
        SortSource { buf, centres }
    }
}

/// What the mesh made for the sort: the source and the eye (world position) the layer of the mesh is sorted for (NaN: not sorted yet).
#[derive(Clone)]
pub struct SortMade {
    pub src: Arc<SortSource>,
    pub eye: [f64; 3],
}

fn quads(buf: &TessBuffer) -> &[[u32; QUAD_WORDS]] {
    let n = (buf.vertex_count.max(0) as usize / 4) * QUAD_WORDS;
    match buf.data.get(..n) {
        Some(d) => d.as_chunks::<QUAD_WORDS>().0,
        None => &[],
    }
}

fn pos(q: &[u32; QUAD_WORDS], k: usize) -> [f32; 3] {
    let v = k * VERTEX_WORDS;
    [f32::from_bits(q[v]), f32::from_bits(q[v + 1]), f32::from_bits(q[v + 2])]
}

/// The centre of each quad (the mean of its corners).
pub fn quad_centres(buf: &TessBuffer) -> Vec<[f32; 3]> {
    quads(buf)
        .iter()
        .map(|q| {
            let mut c = [0f32; 3];
            for k in 0..4 {
                let p = pos(q, k);
                for a in 0..3 {
                    c[a] += p[a] * 0.25;
                }
            }
            c
        })
        .collect()
}

/// The plane of a quad with its normal's sign made canonical (the largest component positive): a quad and its mirror have the same.
fn plane(q: &[u32; QUAD_WORDS]) -> Option<([f32; 3], f32)> {
    let (p0, p1, p2, p3) = (pos(q, 0), pos(q, 1), pos(q, 2), pos(q, 3));
    let d1 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    let d2 = [p3[0] - p1[0], p3[1] - p1[1], p3[2] - p1[2]];
    let mut n = [d1[1] * d2[2] - d1[2] * d2[1], d1[2] * d2[0] - d1[0] * d2[2], d1[0] * d2[1] - d1[1] * d2[0]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len.is_nan() || len <= 1e-9 {
        return None;
    }
    let big = (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).unwrap_or(0);
    let s = if n[big] < 0.0 { -1.0 / len } else { 1.0 / len };
    n = n.map(|c| c * s);
    Some((n, n[0] * p0[0] + n[1] * p0[1] + n[2] * p0[2]))
}

/// Whether the order of the layer's quads can change the picture: false when they all lie in one plane (or there is at most one).
pub fn needs_sort(buf: &TessBuffer) -> bool {
    let mut first: Option<([f32; 3], f32)> = None;
    for q in quads(buf) {
        let Some(p) = plane(q) else { continue };
        match first {
            None => first = Some(p),
            Some((n, d)) => {
                if (0..3).any(|a| (n[a] - p.0[a]).abs() > 1e-3) || (d - p.1).abs() > 1e-3 {
                    return true;
                }
            }
        }
    }
    false
}

/// The quads' indices back to front from `eye` (section-relative): the farthest centre first, ties in the mesher's order.
pub fn back_to_front(centres: &[[f32; 3]], eye: [f32; 3]) -> Vec<u32> {
    let dist: Vec<f32> = centres.iter().map(|c| (0..3).map(|a| (c[a] - eye[a]) * (c[a] - eye[a])).sum()).collect();
    let mut order: Vec<u32> = (0..centres.len() as u32).collect();
    order.sort_by(|&a, &b| dist[b as usize].total_cmp(&dist[a as usize]));
    order
}

std::thread_local! {
    /// The sorts this thread made ([`sorted`]): the tests prove that the frame thread makes none of the re-sorts.
    static SORTS_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The sorts the calling thread made.
#[cfg(test)]
pub fn sorts_here() -> u64 {
    SORTS_HERE.with(|c| c.get())
}

/// The source's layer with its quads back to front from `eye` (section-relative).
pub fn sorted(src: &SortSource, eye: [f32; 3]) -> TessBuffer {
    SORTS_HERE.with(|c| c.set(c.get() + 1));
    let order = back_to_front(&src.centres, eye);
    let q = quads(&src.buf);
    let mut data = crate::buf_pool::take();
    data.clear();
    data.reserve(order.len() * QUAD_WORDS);
    for &i in &order {
        data.extend_from_slice(&q[i as usize]);
    }
    TessBuffer { data, vertex_count: (order.len() * 4) as i32, ..src.buf.clone_header() }
}

/// The eye relative to section `key`'s origin.
pub fn relative(eye: [f64; 3], key: SectionKey) -> [f32; 3] {
    [(eye[0] - f64::from(key.0) * 16.0) as f32, (eye[1] - f64::from(key.1) * 16.0) as f32, (eye[2] - f64::from(key.2) * 16.0) as f32]
}

/// Whether the eye moved far enough from `sorted_at` (where the section's layer was last sorted for) to sort it again: a block near the section,
/// a sixteenth of the distance farther away (the angle the section is seen under changes by about as much). Never sorted (NaN): yes.
#[cfg_attr(not(test), allow(dead_code))] // (the frame uses `quiet_slack`, which says the same and more)
pub fn moved_enough(eye: [f64; 3], sorted_at: [f64; 3], key: SectionKey) -> bool {
    if sorted_at.iter().any(|c| c.is_nan()) {
        return true;
    }
    let centre = [f64::from(key.0) * 16.0 + 8.0, f64::from(key.1) * 16.0 + 8.0, f64::from(key.2) * 16.0 + 8.0];
    let d2 = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f64>();
    let far = d2(eye, centre).sqrt();
    let limit = (far / 16.0).max(1.0);
    d2(eye, sorted_at) > limit * limit
}

/// [`moved_enough`] and, when it is false, a distance the eye may move from `eye` before it can turn true (RD80-CPU-3: the frame's scan of every
/// entry is skipped while the eye stays within the smallest of these and nothing else changed). `None`: the section is to be sorted again.
/// With the eye moved by `d`, the section's limit is at least `max(1, (far - d) / 16)` and its distance from `sorted_at` at most `dist + d`; the two
/// bounds below are each enough, the larger is taken and a hair is left off for the rounding.
pub fn quiet_slack(eye: [f64; 3], sorted_at: [f64; 3], key: SectionKey) -> Option<f64> {
    if sorted_at.iter().any(|c| c.is_nan()) {
        return None;
    }
    let centre = [f64::from(key.0) * 16.0 + 8.0, f64::from(key.1) * 16.0 + 8.0, f64::from(key.2) * 16.0 + 8.0];
    let d2 = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f64>();
    let far = d2(eye, centre).sqrt();
    let limit = (far / 16.0).max(1.0);
    let since2 = d2(eye, sorted_at);
    if since2 > limit * limit {
        return None;
    }
    let since = since2.sqrt();
    let by_floor = 1.0 - since;
    let by_far = (far / 16.0 - since) * (16.0 / 17.0);
    Some((by_floor.max(by_far).max(0.0) * 0.99 - 1e-6).max(0.0))
}

/// The eye the meshing workers sort a new translucent layer for (the game sets it every frame while the option is on; None: not sorted at the mesh).
static EYE: Mutex<Option<[f64; 3]>> = Mutex::new(None);

pub fn set_eye(eye: Option<[f64; 3]>) {
    *EYE.lock().unwrap_or_else(|e| e.into_inner()) = eye;
}

pub fn eye() -> Option<[f64; 3]> {
    *EYE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The mesh's part (`compile_view`, on the meshing worker): for a translucent layer whose order matters, the source and the layer sorted for the
/// eye of [`set_eye`] (when there is one).
pub fn at_mesh(layer: &mut TessBuffer, key: SectionKey) -> Option<SortMade> {
    at_mesh_for(layer, key, eye())
}

/// [`at_mesh`] for the eye `eye`.
fn at_mesh_for(layer: &mut TessBuffer, key: SectionKey, eye: Option<[f64; 3]>) -> Option<SortMade> {
    if !needs_sort(layer) {
        return None;
    }
    let src = Arc::new(SortSource::new(TessBuffer { data: layer.data.clone(), vertex_count: layer.vertex_count, ..layer.clone_header() }));
    let made = match eye {
        Some(e) => {
            let s = sorted(&src, relative(e, key));
            let old = std::mem::replace(layer, s);
            crate::buf_pool::give(old.data);
            e
        }
        None => [f64::NAN; 3],
    };
    Some(SortMade { src, eye: made })
}

/// A sort for the worker.
pub struct Job {
    pub key: SectionKey,
    /// The renderer's generation of the section's source (a result for an older one is dropped).
    pub gen: u64,
    pub src: Arc<SortSource>,
    pub eye: [f64; 3],
}

/// A sort made: the layer in its new order, what the sink's converter made of it, and the eye it is sorted for.
pub struct Done {
    pub key: SectionKey,
    pub gen: u64,
    pub buf: TessBuffer,
    pub prepared: Option<Prepared>,
    pub eye: [f64; 3],
}

/// The sort worker: one thread that sorts the jobs it gets and converts them with the sink's converter (`SectionPreparer`), in order.
pub struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    done: mpsc::Receiver<Done>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn new(preparer: Option<Arc<dyn SectionPreparer>>) -> Worker {
        let (jobs, rx) = mpsc::channel::<Job>();
        let (tx, done) = mpsc::channel::<Done>();
        let thread = std::thread::Builder::new()
            .name("translucent-sort".into())
            .spawn(move || {
                for job in rx {
                    let buf = sorted(&job.src, relative(job.eye, job.key));
                    let prepared = preparer.as_ref().and_then(|p| p.prepare([None, Some(&buf)])[1].take());
                    if tx.send(Done { key: job.key, gen: job.gen, buf, prepared, eye: job.eye }).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Worker { jobs: Some(jobs), done, thread }
    }

    /// Hands a job over; false when the worker is gone.
    pub fn send(&self, job: Job) -> bool {
        self.thread.is_some() && self.jobs.as_ref().is_some_and(|j| j.send(job).is_ok())
    }

    /// A finished job, if one is there.
    pub fn try_take(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }

    /// Waits for a finished job (tests).
    #[cfg(test)]
    pub fn take_wait(&self) -> Option<Done> {
        self.done.recv_timeout(std::time::Duration::from_secs(10)).ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // (the sender goes first: the thread's loop ends)
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

trait Header {
    fn clone_header(&self) -> TessBuffer;
}

impl Header for TessBuffer {
    /// The batch's flags and mode, without vertices.
    fn clone_header(&self) -> TessBuffer {
        TessBuffer { data: Vec::new(), vertex_count: 0, mode: self.mode, textured: self.textured, colored: self.colored, has_brightness: self.has_brightness, has_normals: self.has_normals }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_gl::Tesselator;

    /// A batch of axis-aligned unit quads: `(corner, axis of the normal, sign)`.
    fn batch(quads: &[([f64; 3], usize, bool)]) -> TessBuffer {
        let mut t = Tesselator::new();
        t.begin();
        for (i, &(c, axis, pos)) in quads.iter().enumerate() {
            t.color_i(i as i32, 0, 0, 255);
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut corners = [[0f64; 3]; 4];
            for (k, (da, db)) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].into_iter().enumerate() {
                let mut p = c;
                p[a] += da;
                p[b] += db;
                corners[k] = p;
            }
            if !pos {
                corners.reverse();
            }
            for p in corners {
                t.vertex_uv(p[0], p[1], p[2], 0.0, 0.0);
            }
        }
        t.take()
    }

    fn red_of(buf: &TessBuffer) -> Vec<u32> {
        quads(buf).iter().map(|q| q[5] & 0xFF).collect()
    }

    #[test]
    fn quads_come_back_to_front_from_the_eye() {
        // three faces facing +z at z = 1, 5, 9; an eye at z = 20 sees z = 1 farthest
        let b = batch(&[([0.0, 0.0, 5.0], 2, true), ([0.0, 0.0, 1.0], 2, true), ([0.0, 0.0, 9.0], 2, true)]);
        let src = SortSource::new(b);
        assert_eq!(red_of(&sorted(&src, [0.5, 0.5, 20.0])), vec![1, 0, 2]);
        // from the other side the order turns round
        assert_eq!(red_of(&sorted(&src, [0.5, 0.5, -20.0])), vec![2, 0, 1]);
        // every quad is there once, vertices whole
        let s = sorted(&src, [3.0, 7.0, 2.0]);
        assert_eq!(s.vertex_count, 12);
        let mut r = red_of(&s);
        r.sort();
        assert_eq!(r, vec![0, 1, 2]);
    }

    #[test]
    fn the_mesh_keeps_every_quad_and_sorts_for_the_eye_it_has() {
        let quads = [([0.0, 0.0, 5.0], 2, true), ([0.0, 0.0, 1.0], 2, true), ([0.0, 0.0, 9.0], 2, true)];
        // section (1, 0, 0): the eye at world x 16.5 is at 0.5 in the section
        let mut layer = batch(&quads);
        let made = at_mesh_for(&mut layer, (1, 0, 0), Some([16.5, 0.5, 20.0])).expect("three planes need sorting");
        assert_eq!(layer.vertex_count, 12);
        assert_eq!(red_of(&layer), vec![1, 0, 2]);
        assert_eq!(made.eye, [16.5, 0.5, 20.0]);
        // the source is the mesher's order, whole
        assert_eq!(made.src.buf.vertex_count, 12);
        assert_eq!(red_of(&made.src.buf), vec![0, 1, 2]);
        assert_eq!(made.src.centres.len(), 3);
        // without an eye: the layer as meshed, to be sorted at once (NaN)
        let mut layer = batch(&quads);
        let made = at_mesh_for(&mut layer, (1, 0, 0), None).expect("a source");
        assert_eq!(red_of(&layer), vec![0, 1, 2]);
        assert!(made.eye[0].is_nan());
        assert_eq!(red_of(&sorted(&made.src, [0.5, 0.5, 20.0])), vec![1, 0, 2]);
        // one plane: nothing to keep, the layer untouched
        let mut flat = batch(&[([0.0, 0.0, 0.0], 1, true), ([1.0, 0.0, 0.0], 1, true)]);
        assert!(at_mesh_for(&mut flat, (0, 0, 0), Some([0.0, 9.0, 0.0])).is_none());
        assert_eq!(red_of(&flat), vec![0, 1]);
    }

    #[test]
    fn equal_distances_keep_the_mesher_order() {
        let b = batch(&[([0.0, 0.0, 0.0], 1, true), ([2.0, 0.0, 0.0], 1, true), ([-2.0, 0.0, 0.0], 1, true)]);
        let order = back_to_front(&SortSource::new(b).centres, [0.5, 10.0, 0.5]);
        // (1 and 2 are as far; 0 is nearest)
        assert_eq!(order, vec![1, 2, 0]);
    }

    #[test]
    fn one_plane_needs_no_sort_two_do() {
        // a lake's surface: tops at one height, each with its mirror
        let mut t = Tesselator::new();
        t.begin();
        for x in 0..3 {
            let first = t.vertex_count();
            for (dx, dz) in [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)] {
                t.vertex_uv(x as f64 + dx, 14.875, dz, 0.0, 0.0);
            }
            t.mirror_up_quads_from(first);
        }
        let lake = t.take();
        assert_eq!(lake.vertex_count, 24);
        assert!(!needs_sort(&lake));
        assert!(!needs_sort(&batch(&[])));
        assert!(!needs_sort(&batch(&[([0.0, 0.0, 0.0], 0, true)])));
        // a second height, or a side face: the order matters
        assert!(needs_sort(&batch(&[([0.0, 0.0, 0.0], 1, true), ([0.0, 2.0, 0.0], 1, true)])));
        assert!(needs_sort(&batch(&[([0.0, 0.0, 0.0], 1, true), ([0.0, 0.0, 0.0], 0, true)])));
    }

    #[test]
    fn a_mirrored_quad_faces_the_other_way() {
        let mut t = Tesselator::new();
        t.begin();
        for (x, z) in [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)] {
            t.vertex_uv(x, 1.0, z, x, z);
        }
        t.mirror_up_quads_from(0);
        let b = t.take();
        let q = quads(&b);
        assert_eq!(q.len(), 2);
        let normal = |q: &[u32; QUAD_WORDS]| {
            let (p0, p1, p2) = (pos(q, 0), pos(q, 1), pos(q, 2));
            let (e1, e2) = ([p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]], [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]]);
            e1[2] * e2[0] - e1[0] * e2[2]
        };
        // (the top as the mesher winds it faces up: counter-clockwise from above)
        assert!(normal(&q[0]) > 0.0 && normal(&q[1]) < 0.0);
        // the same corners and texture coordinates
        let mut a: Vec<[u32; 8]> = q[0].as_chunks::<8>().0.to_vec();
        let mut m: Vec<[u32; 8]> = q[1].as_chunks::<8>().0.to_vec();
        a.sort();
        m.sort();
        assert_eq!(a, m);
    }

    /// Only the quads that face up are doubled: a side or a bottom face of water has no reversed copy (from above, through the surface, it
    /// would show the water's inner faces against air); the surface keeps its copy for the view from below.
    #[test]
    fn only_up_facing_quads_get_a_mirror() {
        let mut t = Tesselator::new();
        t.begin();
        // top (up), bottom (down: the mesher's order for it), a side (z 0, facing north)
        for (x, z) in [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)] {
            t.vertex_uv(x, 1.0, z, x, z);
        }
        for (x, z) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            t.vertex_uv(x, 0.0, z, x, z);
        }
        for (x, y) in [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)] {
            t.vertex_uv(x, y, 0.0, x, y);
        }
        t.mirror_up_quads_from(0);
        let b = t.take();
        assert_eq!(quads(&b).len(), 4, "one mirror, for the top only");
        // no quads at all: nothing happens
        let mut t = Tesselator::new();
        t.begin();
        t.mirror_up_quads_from(0);
        assert_eq!(t.vertex_count(), 0);
    }

    #[test]
    fn the_eye_must_move_farther_for_a_far_section() {
        let key = (0, 4, 0);
        let centre = [8.0, 72.0, 8.0];
        assert!(moved_enough(centre, [f64::NAN; 3], key));
        assert!(!moved_enough(centre, [8.5, 72.0, 8.0], key));
        assert!(moved_enough(centre, [9.5, 72.0, 8.0], key));
        // 160 blocks away: 10 blocks of movement before a new sort
        let far = [168.0, 72.0, 8.0];
        assert!(!moved_enough(far, [168.0, 72.0, 17.0], key));
        assert!(moved_enough(far, [168.0, 72.0, 19.0], key));
    }

    /// RD80-CPU-3: a section the eye may move `slack` from here without `moved_enough` turning true: the claim held for random sections, sort eyes and
    /// moves of exactly the slack (and `None` is `moved_enough`).
    #[test]
    fn the_quiet_slack_never_hides_a_section_that_needs_a_sort() {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut rnd = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut positive = 0;
        for _ in 0..20_000 {
            let key = ((rnd() * 400.0 - 200.0) as i32, (rnd() * 16.0) as i32, (rnd() * 400.0 - 200.0) as i32);
            let scale = if rnd() < 0.5 { 4.0 } else { 600.0 };
            let eye = [key.0 as f64 * 16.0 + (rnd() - 0.5) * scale, key.1 as f64 * 16.0 + (rnd() - 0.5) * scale, key.2 as f64 * 16.0 + (rnd() - 0.5) * scale];
            let at = [eye[0] + (rnd() - 0.5) * 6.0, eye[1] + (rnd() - 0.5) * 6.0, eye[2] + (rnd() - 0.5) * 6.0];
            let slack = quiet_slack(eye, at, key);
            assert_eq!(slack.is_none(), moved_enough(eye, at, key));
            let Some(slack) = slack else { continue };
            positive += usize::from(slack > 0.0);
            for _ in 0..4 {
                let (a, b) = (rnd() * std::f64::consts::TAU, rnd() * 2.0 - 1.0);
                let r = (1.0 - b * b).sqrt();
                let dir = [r * a.cos(), b, r * a.sin()];
                let len = if rnd() < 0.5 { slack } else { slack * rnd() };
                let moved = [eye[0] + dir[0] * len, eye[1] + dir[1] * len, eye[2] + dir[2] * len];
                assert!(!moved_enough(moved, at, key), "key {key:?} eye {eye:?} sorted at {at:?} slack {slack}");
            }
        }
        assert!(positive > 1000, "the slack is mostly positive: {positive}");
    }

    #[test]
    fn the_worker_sorts_off_the_calling_thread() {
        let before = sorts_here();
        let w = Worker::new(None);
        let src = Arc::new(SortSource::new(batch(&[([0.0, 0.0, 5.0], 2, true), ([0.0, 0.0, 1.0], 2, true)])));
        assert!(w.send(Job { key: (0, 0, 0), gen: 7, src, eye: [0.5, 0.5, 20.0] }));
        let d = w.take_wait().expect("the worker answers");
        assert_eq!((d.key, d.gen, d.eye), ((0, 0, 0), 7, [0.5, 0.5, 20.0]));
        assert_eq!(red_of(&d.buf), vec![1, 0]);
        assert_eq!(sorts_here(), before, "the calling thread sorted nothing");
    }

    /// The cost of a re-sort on the worker (the report's figure): a section of 16 x 16 water columns with side faces (a fall of water), as many quads
    /// as a busy translucent section has.
    #[test]
    fn sort_cost() {
        let mut q = Vec::new();
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..4 {
                    q.push(([x as f64, y as f64 * 4.0, z as f64], 1, true));
                    q.push(([x as f64, y as f64 * 4.0, z as f64], 0, x % 2 == 0));
                }
            }
        }
        let src = SortSource::new(batch(&q));
        let n = q.len();
        let t = std::time::Instant::now();
        let rounds = 20;
        for i in 0..rounds {
            let s = sorted(&src, [i as f32, 20.0, 3.0]);
            assert_eq!(s.vertex_count as usize, n * 4);
            crate::buf_pool::give(s.data);
        }
        let per = t.elapsed().as_secs_f64() * 1e6 / f64::from(rounds);
        // the native terrain's conversion of the sorted layer on the same worker
        #[cfg(feature = "vulkan")]
        let per = {
            let s = sorted(&src, [1.0, 20.0, 3.0]);
            let t = std::time::Instant::now();
            for _ in 0..rounds {
                assert_eq!(crate::vk_terrain::compact_batch(1, &s).quads as usize, n);
            }
            format!("{per:.0} us + the Vulkan conversion {:.0}", t.elapsed().as_secs_f64() * 1e6 / f64::from(rounds))
        };
        // (the figure as the failure message with `MC_TSORT_COST=1`: a passing test's output is not shown)
        assert!(std::env::var("MC_TSORT_COST").is_err(), "translucent sort: {n} quads in {per} us");
    }
}
