//! LOD v2 slice V2-2 / T7 glue (`mc_lod::horizon`, `docs/extensions/lod/LOD-TECH-HARDENED.md` T7): a worker keeps the horizon field (filled from the seed's
//! heights) and, when the eye moved 8 blocks or the plan changed, sweeps it and classifies the plan's fine nodes as `Seen`, `Near` or `Hidden`. The view
//! only *orders* its queues by the class (hidden land waits until nothing in view waits): nothing is culled or evicted here.
//!
//! The GPU's `seen` flags are **not** used as a correction in this slice: `lod_cull.wgsl` sets them for sections it did not test (a box that crosses the near
//! plane or covers over `occ.y` of the screen, `forced`), keeps them for every frame in which the section is outside the frustum, and clears them only on a
//! retest frame, so they mean "was visible at some time", not "visible now". The separate "passed the Hi-Z test this frame" bit of T7 needs a shader change
//! and a read-back and comes with the GPU slices.

use mc_core::lod_seed::{Sampler, SeedInfo};
use mc_lod::hash::FxMap;
use mc_lod::horizon::{self, HeightField, Vis, CELL, HULL, RESWEEP_DY, TILE};
use mc_lod::select::Node;
use mc_lod::JobPool;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nodes of this level and coarser are the pinned base: never deferred.
pub const HIDDEN_LEVEL: u8 = 3;
/// A node stays `Seen` this long after the last sweep that saw it (walking along a ridge must not thrash the queues).
pub const HYSTERESIS: Duration = Duration::from_secs(5);
/// A new sweep is not started more often than this.
pub const MIN_SWEEP_GAP: Duration = Duration::from_millis(250);
/// The class changes are put into the queues at most this often.
pub const MIN_REQUEUE_GAP: Duration = Duration::from_millis(500);

/// What a sweep job gives back.
pub struct HorizonResult {
    gen: u64,
    eye: (f64, f64, f64),
    classes: Vec<(Node, Vis)>,
    underground: bool,
    tiles: usize,
    ns: u64,
}

/// Counters of the horizon (the debug line and the bench).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HorizonStats {
    pub sweeps: u64,
    pub tiles: usize,
    pub seen: usize,
    pub near: usize,
    pub hidden: usize,
    /// Wall nanoseconds of the last sweep job (tiles loaded in it included) and of all of them.
    pub last_ns: u64,
    pub total_ns: u64,
}

pub struct Applied {
    pub vis: Vis,
    pub last_seen: Option<Instant>,
}

thread_local! {
    /// The sampler of the horizon worker (it holds a generator that is not `Send`: made on the worker), and the seed generation it was made for.
    static SAMPLER: RefCell<Option<(u64, Sampler)>> = const { RefCell::new(None) };
}

pub struct HorizonCtl {
    field: Arc<Mutex<HeightField>>,
    pool: JobPool<HorizonResult>,
    seed: Option<SeedInfo>,
    seed_gen: u64,
    in_flight: bool,
    /// Bumped by every plan and every seed / clear: a result of an older generation is dropped.
    gen: u64,
    plan_gen: u64,
    swept_plan: u64,
    last_eye: Option<(f64, f64, f64)>,
    last_start: Option<Instant>,
    last_requeue: Option<Instant>,
    classes: FxMap<Node, Applied>,
    /// The classes changed since the queues were put in order by them.
    dirty: bool,
    underground: bool,
    stats: HorizonStats,
}

impl HorizonCtl {
    pub fn new() -> HorizonCtl {
        HorizonCtl {
            field: Arc::new(Mutex::new(HeightField::new())),
            pool: JobPool::new("lod-horizon", 1),
            seed: None,
            seed_gen: 0,
            in_flight: false,
            gen: 0,
            plan_gen: 0,
            swept_plan: 0,
            last_eye: None,
            last_start: None,
            last_requeue: None,
            classes: FxMap::default(),
            dirty: false,
            underground: false,
            stats: HorizonStats::default(),
        }
    }

    /// The seed whose heights fill the field (None: no field, everything counts as seen).
    pub fn set_seed(&mut self, seed: Option<SeedInfo>) {
        self.seed = seed;
        self.seed_gen += 1;
        self.reset();
    }

    pub fn has_seed(&self) -> bool {
        self.seed.is_some()
    }

    /// Forgets the classes and the field (a dimension change, a clear).
    pub fn reset(&mut self) {
        *self.field.lock().unwrap_or_else(|e| e.into_inner()) = HeightField::new();
        self.pool.cancel_queued();
        self.gen += 1;
        self.in_flight = false;
        self.last_eye = None;
        self.classes.clear();
        self.dirty = false;
        self.underground = false;
        self.stats.tiles = 0;
    }

    /// Tests: sets the classes (and whether the eye is underground) as a sweep would.
    #[cfg(test)]
    pub fn inject(&mut self, classes: &[(Node, Vis)], underground: bool) {
        for &(n, vis) in classes {
            self.classes.insert(n, Applied { vis, last_seen: None });
        }
        self.underground = underground;
    }

    /// A plan was applied: its nodes are to be classified.
    pub fn plan_changed(&mut self) {
        self.plan_gen += 1;
    }

    pub fn underground(&self) -> bool {
        self.underground
    }

    pub fn stats(&self) -> HorizonStats {
        self.stats
    }

    /// The class the queues use: `Seen` for a node the horizon knows nothing about and for the pinned base.
    pub fn class(&self, n: Node) -> Vis {
        if n.level >= HIDDEN_LEVEL {
            return Vis::Seen;
        }
        match self.classes.get(&n) {
            None => Vis::Seen,
            // (the clock is read only for a node that is not seen now but was: most nodes are plainly seen)
            Some(a) if a.vis == Vis::Seen => Vis::Seen,
            Some(a) => Self::effective(a, Instant::now()),
        }
    }

    pub fn effective(a: &Applied, now: Instant) -> Vis {
        match a.last_seen {
            Some(t) if a.vis != Vis::Seen && now.saturating_duration_since(t) < HYSTERESIS => Vis::Seen,
            _ => a.vis,
        }
    }

    /// Takes a finished sweep; true when a class changed and the queues should be put in order again (at most every [`MIN_REQUEUE_GAP`]).
    pub fn poll(&mut self, now: Instant) -> bool {
        while let Some(r) = self.pool.poll() {
            self.in_flight = false;
            if r.gen != self.gen {
                continue;
            }
            self.stats.sweeps += 1;
            self.stats.last_ns = r.ns;
            self.stats.total_ns += r.ns;
            self.underground = r.underground;
            self.stats.tiles = r.tiles;
            self.last_eye = Some(r.eye);
            let old = std::mem::take(&mut self.classes);
            let (mut seen, mut near, mut hidden) = (0, 0, 0);
            for (n, vis) in r.classes {
                let before = old.get(&n).map(|a| Self::effective(a, now));
                let last_seen = if vis == Vis::Seen { Some(now) } else { old.get(&n).and_then(|a| a.last_seen) };
                let a = Applied { vis, last_seen };
                let after = Self::effective(&a, now);
                match after {
                    Vis::Seen => seen += 1,
                    Vis::Near => near += 1,
                    Vis::Hidden => hidden += 1,
                }
                if before != Some(after) && !(before.is_none() && after == Vis::Seen) {
                    self.dirty = true;
                }
                self.classes.insert(n, a);
            }
            self.stats.seen = seen;
            self.stats.near = near;
            self.stats.hidden = hidden;
        }
        let due = self.dirty && self.last_requeue.is_none_or(|t| now.saturating_duration_since(t) >= MIN_REQUEUE_GAP);
        if due {
            self.dirty = false;
            self.last_requeue = Some(now);
        }
        due
    }

    /// Starts a sweep when the eye moved 8 blocks (or 2 up or down) since the last one, or the plan changed; `nodes` are the plan's nodes (the fine ones are
    /// classified), `radius_blocks` how far the plan reaches.
    pub fn tick(&mut self, now: Instant, eye: (f64, f64, f64), radius_blocks: f64, nodes: &mut dyn FnMut() -> Vec<Node>) {
        let Some(seed) = self.seed.as_ref() else { return };
        if self.in_flight || self.last_start.is_some_and(|t| now.saturating_duration_since(t) < MIN_SWEEP_GAP) {
            return;
        }
        let moved = self.last_eye.is_none_or(|l| (eye.0 - l.0).hypot(eye.2 - l.2) >= f64::from(HULL) - 1.0 || (eye.1 - l.1).abs() > f64::from(RESWEEP_DY) - 0.5);
        if !moved && self.swept_plan == self.plan_gen {
            return;
        }
        let list: Vec<Node> = nodes().into_iter().filter(|n| n.level < HIDDEN_LEVEL).collect();
        self.swept_plan = self.plan_gen;
        self.last_start = Some(now);
        self.in_flight = true;
        // (the eye the result is made for is the one the next "moved" is measured from)
        self.last_eye = Some(eye);
        let (field, seed, seed_gen, gen) = (self.field.clone(), seed.clone(), self.seed_gen, self.gen);
        self.pool.submit(0, move || horizon_job(&field, &seed, seed_gen, gen, eye, radius_blocks, &list));
    }

}

impl Default for HorizonCtl {
    fn default() -> Self {
        Self::new()
    }
}

fn horizon_job(field: &Arc<Mutex<HeightField>>, seed: &SeedInfo, seed_gen: u64, gen: u64, eye: (f64, f64, f64), radius_blocks: f64, nodes: &[Node]) -> HorizonResult {
    let t0 = Instant::now();
    let (ecx, ecz) = ((eye.0 / f64::from(CELL)).floor() as i32, (eye.2 / f64::from(CELL)).floor() as i32);
    // (cells the plan reaches, with a margin for the nodes that stick out; at most a 4096-block radius)
    let r = ((radius_blocks / f64::from(CELL)).ceil() as i32 + 2).clamp(4, 256);
    // 1. the tiles of the disc the field does not have yet, the nearest first
    let (t0x, t1x, t0z, t1z) = ((ecx - r).div_euclid(TILE), (ecx + r).div_euclid(TILE), (ecz - r).div_euclid(TILE), (ecz + r).div_euclid(TILE));
    let mut missing: Vec<(i32, i32)> = Vec::new();
    {
        let f = field.lock().unwrap_or_else(|e| e.into_inner());
        for tz in t0z..=t1z {
            for tx in t0x..=t1x {
                if !f.has_tile(tx, tz) {
                    missing.push((tx, tz));
                }
            }
        }
    }
    let near = |&(tx, tz): &(i32, i32)| -> i64 {
        let (dx, dz) = (i64::from(tx * TILE + TILE / 2 - ecx), i64::from(tz * TILE + TILE / 2 - ecz));
        dx * dx + dz * dz
    };
    missing.sort_by_key(near);
    if !missing.is_empty() {
        SAMPLER.with(|s| {
            let mut s = s.borrow_mut();
            if s.as_ref().is_none_or(|(g, _)| *g != seed_gen) {
                *s = Sampler::new(seed).map(|sm| (seed_gen, sm));
            }
            let Some((_, sampler)) = s.as_mut() else { return };
            for (tx, tz) in missing {
                // (a panic in the sampler loses that tile: its cells stay unknown, which counts as seen)
                if let Ok(t) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sampler.horizon_tile(tx, tz))) {
                    field.lock().unwrap_or_else(|e| e.into_inner()).set_tile(tx, tz, t);
                }
            }
        });
    }
    // 2. the sweep
    let (win, tiles) = {
        let f = field.lock().unwrap_or_else(|e| e.into_inner());
        (f.window(ecx, ecz, r), f.tiles())
    };
    let ey = win.sweep_height(eye.1 as f32);
    let underground = win.underground(eye.1 as f32);
    let origin = (f64::from(ecx) * f64::from(CELL), f64::from(ecz) * f64::from(CELL));
    let hz = horizon::sweep(&win, [(eye.0 - origin.0) as f32, ey, (eye.2 - origin.1) as f32]);
    let mut classes = Vec::with_capacity(nodes.len());
    for &n in nodes {
        let (x0, z0, x1, z1) = n.rect();
        let hi = hz.hi_of_chunks(x0 >> 4, z0 >> 4, x1 >> 4, z1 >> 4);
        let rect = [(x0 as f64 - origin.0) as f32, (z0 as f64 - origin.1) as f32, (x1 as f64 - origin.0) as f32, (z1 as f64 - origin.1) as f32];
        classes.push((n, hz.classify(rect, hi)));
    }
    HorizonResult { gen, eye, classes, underground, tiles, ns: t0.elapsed().as_nanos() as u64 }
}
