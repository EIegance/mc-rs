//! The tier rules of the GPU micro-bench (`docs/extensions/perf/GPU-MICROBENCH-PLAN.md` sections 2.4 and 3), as data: a costly graphics option whose
//! choice list has an `auto` word names a ladder of words, best first, each with the [`Need`] a card must meet; [`resolve`] walks it with a
//! [`GpuEntry`](crate::gpu_profile::GpuEntry). **The bench never turns a feature on** (user 2026-11-10: "all graphic features are off by default"): it
//! only picks the quality tier a feature uses once the player has turned it on. Any word the player picks wins over Auto (the callers' business).
//!
//! The rule of thumb for every ladder: a faster card never gets a lower rung (a test checks every rule against every metric).
//!
//! Besides the ladders: [`resolve_all`] (hysteresis against the last pick, the 4 ms total budget), [`class_of`] (the four classes the LOD defaults and the
//! screen use) and [`class_lod_defaults`] (what the first measurement writes for Terrain Distance and Detail, GPU-LOD-PLAN decision 1).

use crate::gpu_profile::{DeviceKind, GpuEntry, Metric, Pass, REFERENCE_PIXELS};

/// What a rung needs from the card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Need {
    Always,
    /// The driver says integrated GPU (or a software rasteriser): decided by the device type alone, no bench needed (SPIN-UMA).
    Integrated,
    /// Not [`Need::Integrated`].
    Discrete,
    /// A throughput of at least this much (the metric's unit).
    AtLeast(Metric, f32),
    /// The pass's predicted milliseconds on the player's pixels are within `budget_ms`.
    PassMs { pass: Pass, scales_with_pixels: bool, budget_ms: f32 },
    All(&'static [Need]),
}

/// One tiered option.
#[derive(Clone, Copy, Debug)]
pub struct TierRule {
    /// A registry key whose choice list has `auto` and every word of the ladder.
    pub key: &'static str,
    /// Best first; the first rung whose need holds wins; the last is `Need::Always`.
    pub ladder: &'static [(&'static str, Need)],
    /// What Auto means without a usable measurement (a failed or incomplete bench), by the device type.
    pub no_bench_discrete: &'static str,
    pub no_bench_integrated: &'static str,
    /// What Auto means on OpenGL (no bench runs there).
    pub gl: &'static str,
}

/// The Auto picks together may cost at most this many milliseconds at the player's pixels (user 2026-11-10, D3).
pub const TOTAL_BUDGET_MS: f32 = 4.0;

/// How far past a threshold a measurement must move before a Test Again changes the pick (the hysteresis, plan 2.4).
pub const HYSTERESIS: f32 = 0.10;

// ---- the classes --------------------------------------------------------------------------------------------------------------------------

/// The numbers of the four classes: (fill Gpix/s, FP32 TFLOP/s) a card must reach. The RTX 4060 Ti measures 115-130 / 5.8 (MB-1, three runs on the PC: the
/// compute test reaches about a quarter of the card's 22 TFLOP/s peak, steadily); the plan's estimates for the laptop (3.1) are a UHD 620 at about 2.6 / 0.1-0.36
/// (Low) and an Iris Xe at about 10 / 0.5-1.3 (Medium), to be tuned when its profile arrives.
pub const MEDIUM_AT: (f32, f32) = (6.0, 0.5);
pub const HIGH_AT: (f32, f32) = (20.0, 2.0);
pub const ULTRA_AT: (f32, f32) = (45.0, 4.5);

/// The class of a card (the names of GPU-LOD-PLAN 3.8's tiers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GpuClass {
    Low,
    Medium,
    High,
    Ultra,
}

impl GpuClass {
    pub const fn label(self) -> &'static str {
        match self {
            GpuClass::Low => "Low",
            GpuClass::Medium => "Medium",
            GpuClass::High => "High",
            GpuClass::Ultra => "Ultra",
        }
    }
}

/// The class by the fill rate and the FP32 rate, the lower of the two. `None` when either was not measured.
pub fn class_of(gpu: &GpuEntry) -> Option<GpuClass> {
    let (fill, alu) = (gpu.metric(Metric::Fill)?, gpu.metric(Metric::Alu)?);
    Some(class_of_numbers(fill, alu))
}

pub fn class_of_numbers(fill: f32, alu: f32) -> GpuClass {
    let reach = |at: (f32, f32)| fill >= at.0 && alu >= at.1;
    if reach(ULTRA_AT) {
        GpuClass::Ultra
    } else if reach(HIGH_AT) {
        GpuClass::High
    } else if reach(MEDIUM_AT) {
        GpuClass::Medium
    } else {
        GpuClass::Low
    }
}

/// The class when nothing was measured: the device type alone (GPU-LOD-PLAN 3.8: integrated -> Low / Medium, discrete by memory; no memory here, so Medium / High).
pub fn class_by_type(kind: DeviceKind) -> GpuClass {
    if kind.weak_by_type() {
        GpuClass::Low
    } else {
        GpuClass::High
    }
}

/// What the first measurement writes for `lod_distance` (chunks) and `lod_quality` when the player has not set them (GPU-LOD-PLAN 3.8's tier table; the
/// player's own values always win, and a value already in the file is never touched).
pub const fn class_lod_defaults(class: GpuClass) -> (&'static str, &'static str) {
    match class {
        GpuClass::Low => ("48", "fast"),
        GpuClass::Medium => ("80", "balanced"),
        GpuClass::High => ("128", "balanced"),
        GpuClass::Ultra => ("256", "balanced"),
    }
}

// ---- the rules ----------------------------------------------------------------------------------------------------------------------------

/// The tiered options, most important first (the 4 ms budget steps down from the end). Only rules the base tests can decide are here; the passes and
/// rules that need them (fog, froxels, anti-aliasing, bloom, the LOD's Detail) arrive with their features (MB-5). The keys whose registry rows lack the
/// `auto` word are listed in the tests (`PENDING_AUTO`, MB-3).
pub static TIER_RULES: &[TierRule] = &[
    // SPIN-UMA (CLIENT-PLAN-2 D3): the render thread parks instead of spinning on an integrated GPU (shared memory and power), spins on a discrete one.
    TierRule { key: "vk_spin", ladder: &[("spin", Need::Discrete), ("park", Need::Always)], no_bench_discrete: "spin", no_bench_integrated: "park", gl: "spin" },
    // Early-Z terrain, "for weak and integrated cards" (same picture): off on a discrete card that fills at 10 Gpix/s or more.
    TierRule {
        key: "vk_solid_split",
        ladder: &[("off", Need::All(&[Need::Discrete, Need::AtLeast(Metric::Fill, 10.0)])), ("on", Need::Always)],
        no_bench_discrete: "off",
        no_bench_integrated: "on",
        gl: "off",
    },
];

pub fn rule(key: &str) -> Option<&'static TierRule> {
    TIER_RULES.iter().find(|r| r.key == key)
}

fn need_is_known(need: &Need, gpu: &GpuEntry) -> bool {
    match need {
        Need::Always | Need::Integrated | Need::Discrete => true,
        Need::AtLeast(m, _) => gpu.metric(*m).is_some(),
        Need::PassMs { pass, .. } => gpu.pass_ms(*pass).is_some(),
        Need::All(list) => list.iter().all(|n| need_is_known(n, gpu)),
    }
}

/// Whether `need` holds. `slack` scales every threshold: above 1 is stricter (a throughput must reach `threshold * slack`, a pass must cost under
/// `budget / slack`), below 1 looser. Missing data counts as not holding (callers check [`need_is_known`] first).
fn holds(need: &Need, gpu: &GpuEntry, pixels: u32, slack: f32) -> bool {
    match need {
        Need::Always => true,
        Need::Integrated => gpu.kind.weak_by_type(),
        Need::Discrete => !gpu.kind.weak_by_type(),
        Need::AtLeast(m, at) => gpu.metric(*m).is_some_and(|v| v >= at * slack),
        Need::PassMs { pass, scales_with_pixels, budget_ms } => predicted(gpu, *pass, *scales_with_pixels, pixels).is_some_and(|ms| ms * slack <= *budget_ms),
        Need::All(list) => list.iter().all(|n| holds(n, gpu, pixels, slack)),
    }
}

/// A pass's milliseconds on `pixels`: the reference-size number scaled by the pixel count (grid passes do not scale).
pub fn predicted(gpu: &GpuEntry, pass: Pass, scales_with_pixels: bool, pixels: u32) -> Option<f32> {
    let ms = gpu.pass_ms(pass)?;
    Some(if scales_with_pixels { ms * pixels as f32 / REFERENCE_PIXELS as f32 } else { ms })
}

/// The predicted milliseconds a rung costs (the sum of its pass needs; throughput needs cost nothing by themselves).
pub fn need_cost_ms(need: &Need, gpu: &GpuEntry, pixels: u32) -> f32 {
    match need {
        Need::PassMs { pass, scales_with_pixels, .. } => predicted(gpu, *pass, *scales_with_pixels, pixels).unwrap_or(0.0),
        Need::All(list) => list.iter().map(|n| need_cost_ms(n, gpu, pixels)).sum(),
        _ => 0.0,
    }
}

/// The index of the word `rule` has for this card, or the fallback's. Without a measurement of what the ladder reads, the device type decides.
fn rung_index(rule: &TierRule, gpu: &GpuEntry, pixels: u32, last: Option<&str>) -> usize {
    let word_index = |w: &str| rule.ladder.iter().position(|(l, _)| *l == w).unwrap_or(rule.ladder.len() - 1);
    if !rule.ladder.iter().all(|(_, n)| need_is_known(n, gpu)) {
        return word_index(if gpu.kind.weak_by_type() { rule.no_bench_integrated } else { rule.no_bench_discrete });
    }
    let first = |slack: f32| rule.ladder.iter().position(|(_, n)| holds(n, gpu, pixels, slack)).unwrap_or(rule.ladder.len() - 1);
    let plain = first(1.0);
    let Some(kept) = last.and_then(|w| rule.ladder.iter().position(|(l, _)| *l == w)) else { return plain };
    // Hysteresis: a better rung is taken only when it holds with every threshold 10 % tighter; the kept rung is left only when it fails with every
    // threshold 10 % looser.
    let up = first(1.0 + HYSTERESIS);
    let down = first(1.0 - HYSTERESIS);
    if up < kept {
        up
    } else if down > kept {
        plain
    } else {
        kept
    }
}

/// The word Auto means for `rule` on this card. `gpu` is `None` on OpenGL (no bench runs there). `pixels` is what the player's frame will have
/// ([`pixels_for`]); `last` is the word picked last time (`GpuEntry::pick`), for the hysteresis.
pub fn resolve(rule: &TierRule, gpu: Option<&GpuEntry>, pixels: u32, last: Option<&str>) -> &'static str {
    match gpu {
        None => rule.gl,
        Some(g) => rule.ladder[rung_index(rule, g, pixels, last)].0,
    }
}

/// One rule's pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub key: &'static str,
    pub word: &'static str,
    /// The index in the ladder (0 is the best).
    pub rung: usize,
    /// The predicted milliseconds this rung costs on the player's pixels.
    pub ms: f32,
}

/// The pixels the prediction uses: the monitor's full-screen size, times `(render_scale / 100)^2` when the render scale is in use (plan D5).
pub fn pixels_for(width: u32, height: u32, render_scale_percent: Option<u32>) -> u32 {
    match render_scale_percent {
        Some(p) => {
            let f = p.clamp(25, 400) as f64 / 100.0;
            ((width as f64 * height as f64) * f * f).round() as u32
        }
        None => width * height,
    }
}

/// Every rule of `rules`, resolved, with the shared budget: when the picks' predicted milliseconds together exceed `budget_ms`, rules step down one
/// rung at a time from the end of the table (only to a rung that costs less) until they fit or nothing can step.
pub fn resolve_all_with(rules: &[TierRule], gpu: Option<&GpuEntry>, pixels: u32, last: &dyn Fn(&str) -> Option<String>, budget_ms: f32) -> Vec<Pick> {
    let Some(g) = gpu else {
        return rules.iter().map(|r| Pick { key: r.key, word: r.gl, rung: r.ladder.iter().position(|(w, _)| *w == r.gl).unwrap_or(0), ms: 0.0 }).collect();
    };
    let cost = |r: &TierRule, i: usize| if r.ladder.iter().all(|(_, n)| need_is_known(n, g)) { need_cost_ms(&r.ladder[i].1, g, pixels) } else { 0.0 };
    let mut rungs: Vec<usize> = rules.iter().map(|r| rung_index(r, g, pixels, last(r.key).as_deref())).collect();
    loop {
        let total: f32 = rules.iter().zip(&rungs).map(|(r, &i)| cost(r, i)).sum();
        if total <= budget_ms {
            break;
        }
        let step = (0..rules.len()).rev().find(|&j| rungs[j] + 1 < rules[j].ladder.len() && cost(&rules[j], rungs[j] + 1) < cost(&rules[j], rungs[j]));
        match step {
            Some(j) => rungs[j] += 1,
            None => break,
        }
    }
    rules.iter().zip(&rungs).map(|(r, &i)| Pick { key: r.key, word: r.ladder[i].0, rung: i, ms: cost(r, i) }).collect()
}

/// [`resolve_all_with`] over [`TIER_RULES`] and the budget of [`TOTAL_BUDGET_MS`], with `last` from the entry's `picks`.
pub fn resolve_all(gpu: Option<&GpuEntry>, pixels: u32) -> Vec<Pick> {
    let last = |key: &str| gpu.and_then(|g| g.pick(key)).map(str::to_string);
    resolve_all_with(TIER_RULES, gpu, pixels, &last, TOTAL_BUDGET_MS)
}
