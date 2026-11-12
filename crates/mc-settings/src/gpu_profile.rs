//! The GPU micro-bench's results (GPU-MICROBENCH, `docs/extensions/perf/GPU-MICROBENCH-PLAN.md` section 2.3): one [`GpuEntry`] per graphics card and
//! driver, kept in `<game dir>/gpu-profile.txt` as plain `key=value` text with one `[gpu <fingerprint>]` section per device, so the launcher can read
//! it with the standard library. This module is data only: parse, write, fingerprint, the list of eight entries. The measuring is `render-vk`'s
//! `microbench`; the tier rules that read an entry are [`crate::gpu_tiers`].
//!
//! ```text
//! # GPU micro-bench results (format 1). Delete this file to measure again.
//! [gpu 8086:5917:1660893:INTEL_PROPRIETARY_WINDOWS]
//! name=Intel(R) UHD Graphics 620
//! type=integrated
//! measured=2026-11-12T18:03:11Z
//! clock=timestamp
//! running=0
//! bench_ms=640
//! fill=2.6 v1
//! blend=1.9 v1
//! picks=vk_solid_split:on,vk_spin:park
//! ```
//!
//! A test line is `<id>=<value> v<test version>`. A test that is missing was not measured (the cap, an error, an older test version): its rules use the
//! device-type fallback. `running=1` is written before the first submit and cleared after the last: a start that finds it set knows a bench never finished.

use std::fmt::Write as _;

/// The file in the game folder, next to `rust-extensions.txt`.
pub const FILE_NAME: &str = "gpu-profile.txt";
/// The first line of the file.
pub const HEADER: &str = "# GPU micro-bench results (format 1). Delete this file to measure again.";
/// The most devices the file keeps (the oldest is dropped).
pub const MAX_ENTRIES: usize = 8;
/// The size the passes are measured at (1920x1080); a pixel-bound cost is scaled to the player's pixels from it.
pub const REFERENCE_PIXELS: u32 = 1920 * 1080;

/// A throughput test (higher is faster).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    /// Opaque fill, Gpix/s.
    Fill,
    /// Blended fill, Gpix/s.
    Blend,
    /// Trilinear texel rate, Gtex/s.
    Tex,
    /// How much of the trilinear rate 16x anisotropic filtering keeps (1.0 = free, 0.5 = twice the time); the inverse of the "cost ratio".
    Aniso,
    /// FP32 rate, TFLOP/s.
    Alu,
    /// Device memory bandwidth, GB/s (read + write).
    Bw,
}

impl Metric {
    pub const ALL: [Metric; 6] = [Metric::Fill, Metric::Blend, Metric::Tex, Metric::Aniso, Metric::Alu, Metric::Bw];

    /// The key of the test line.
    pub const fn id(self) -> &'static str {
        match self {
            Metric::Fill => "fill",
            Metric::Blend => "blend",
            Metric::Tex => "tex",
            Metric::Aniso => "aniso",
            Metric::Alu => "alu",
            Metric::Bw => "bw",
        }
    }

    pub const fn unit(self) -> &'static str {
        match self {
            Metric::Fill | Metric::Blend => "Gpix/s",
            Metric::Tex => "Gtex/s",
            Metric::Aniso => "x trilinear",
            Metric::Alu => "TFLOP/s",
            Metric::Bw => "GB/s",
        }
    }
}

/// A pass measured in milliseconds at the reference size (lower is faster). Their tests arrive with the features whose real passes they time (MB-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pass {
    Msaa4,
    Fxaa,
    Smaa,
    Fog,
    FroxelS,
    FroxelL,
    Lod,
}

impl Pass {
    pub const ALL: [Pass; 7] = [Pass::Msaa4, Pass::Fxaa, Pass::Smaa, Pass::Fog, Pass::FroxelS, Pass::FroxelL, Pass::Lod];

    pub const fn id(self) -> &'static str {
        match self {
            Pass::Msaa4 => "msaa4",
            Pass::Fxaa => "fxaa",
            Pass::Smaa => "smaa",
            Pass::Fog => "fog",
            Pass::FroxelS => "froxel_s",
            Pass::FroxelL => "froxel_l",
            Pass::Lod => "lod",
        }
    }
}

/// The ids of every known test in file order.
pub fn test_ids() -> impl Iterator<Item = &'static str> {
    Metric::ALL.iter().map(|m| m.id()).chain(Pass::ALL.iter().map(|p| p.id()))
}

fn test_rank(id: &str) -> usize {
    test_ids().position(|k| k == id).unwrap_or(usize::MAX)
}

/// What kind of device the Vulkan driver says this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Integrated,
    Discrete,
    /// A virtual GPU (a VM's).
    Virtual,
    /// A software rasteriser (lavapipe, SwiftShader).
    Cpu,
    Other,
}

impl DeviceKind {
    pub const fn word(self) -> &'static str {
        match self {
            DeviceKind::Integrated => "integrated",
            DeviceKind::Discrete => "discrete",
            DeviceKind::Virtual => "virtual",
            DeviceKind::Cpu => "cpu",
            DeviceKind::Other => "other",
        }
    }

    pub fn from_word(w: &str) -> DeviceKind {
        match w.trim() {
            "integrated" => DeviceKind::Integrated,
            "discrete" => DeviceKind::Discrete,
            "virtual" => DeviceKind::Virtual,
            "cpu" => DeviceKind::Cpu,
            _ => DeviceKind::Other,
        }
    }

    /// The `Debug` text of `ash`'s `PhysicalDeviceType` (`INTEGRATED_GPU`, `DISCRETE_GPU`, ...), which `Caps` carries as a string.
    pub fn from_vk(text: &str) -> DeviceKind {
        match text.trim() {
            "INTEGRATED_GPU" => DeviceKind::Integrated,
            "DISCRETE_GPU" => DeviceKind::Discrete,
            "VIRTUAL_GPU" => DeviceKind::Virtual,
            "CPU" => DeviceKind::Cpu,
            _ => DeviceKind::Other,
        }
    }

    /// The device-type fallbacks treat these as weak: an integrated GPU, a software rasteriser, an unknown kind. A discrete or virtual GPU is strong.
    pub const fn weak_by_type(self) -> bool {
        !matches!(self, DeviceKind::Discrete | DeviceKind::Virtual)
    }
}

/// Which clock timed the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// GPU timestamps around the work.
    Timestamp,
    /// The wall time of submit + wait (overestimates by the submit latency: conservative).
    Fence,
}

impl Clock {
    pub const fn word(self) -> &'static str {
        match self {
            Clock::Timestamp => "timestamp",
            Clock::Fence => "fence",
        }
    }
}

/// One test's result: the value and the version of the test that made it.
#[derive(Clone, Debug, PartialEq)]
pub struct TestValue {
    pub id: String,
    pub value: f32,
    pub version: u32,
}

/// What the bench knows about one device.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuEntry {
    /// [`fingerprint`].
    pub fingerprint: String,
    pub name: String,
    pub kind: DeviceKind,
    /// `YYYY-MM-DDTHH:MM:SSZ` (UTC) or empty.
    pub measured: String,
    pub clock: Clock,
    /// The crash marker: set before the first submit, cleared after the last.
    pub running: bool,
    /// Why the bench ended early (`crash`, `timeout`, an error text); `None` for a clean run (tests the cap cut off are only missing).
    pub failed: Option<String>,
    /// Wall milliseconds the last bench took.
    pub bench_ms: Option<u32>,
    pub tests: Vec<TestValue>,
    /// Tests this device cannot run (anisotropic filtering absent): not missing, never run again.
    pub unsupported: Vec<String>,
    /// What Auto chose last time, `(key, word)`: the hysteresis' memory and the launcher's label.
    pub picks: Vec<(String, String)>,
}

impl GpuEntry {
    /// An entry that knows only the device (no test measured).
    pub fn bare(fingerprint: &str, name: &str, kind: DeviceKind) -> GpuEntry {
        GpuEntry {
            fingerprint: fingerprint.to_string(),
            name: one_line(name),
            kind,
            measured: String::new(),
            clock: Clock::Timestamp,
            running: false,
            failed: None,
            bench_ms: None,
            tests: Vec::new(),
            unsupported: Vec::new(),
            picks: Vec::new(),
        }
    }

    /// Sets (or replaces) a test's value, keeping the canonical order. Non-finite and non-positive values are not results and are dropped.
    pub fn set_test(&mut self, id: &str, value: f32, version: u32) {
        self.tests.retain(|t| t.id != id);
        if value.is_finite() && value > 0.0 {
            self.tests.push(TestValue { id: id.to_string(), value, version });
            self.tests.sort_by_key(|t| test_rank(&t.id));
        }
    }

    pub fn test(&self, id: &str) -> Option<&TestValue> {
        self.tests.iter().find(|t| t.id == id)
    }

    pub fn metric(&self, m: Metric) -> Option<f32> {
        self.test(m.id()).map(|t| t.value)
    }

    /// A pass's milliseconds at the reference size.
    pub fn pass_ms(&self, p: Pass) -> Option<f32> {
        self.test(p.id()).map(|t| t.value)
    }

    pub fn pick(&self, key: &str) -> Option<&str> {
        self.picks.iter().find(|(k, _)| k == key).map(|(_, w)| w.as_str())
    }

    /// Every test in `current` (id, version) that this entry lacks or has from an older version: what a start must run again.
    pub fn stale_tests(&self, current: &[(&str, u32)]) -> Vec<String> {
        current.iter().filter(|(id, v)| !self.unsupported.iter().any(|u| u == id) && self.test(id).is_none_or(|t| t.version < *v)).map(|(id, _)| id.to_string()).collect()
    }

    /// The section as text (`[gpu ...]` and its lines).
    pub fn section_text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "[gpu {}]", self.fingerprint);
        let _ = writeln!(s, "name={}", self.name);
        let _ = writeln!(s, "type={}", self.kind.word());
        if !self.measured.is_empty() {
            let _ = writeln!(s, "measured={}", self.measured);
        }
        let _ = writeln!(s, "clock={}", self.clock.word());
        let _ = writeln!(s, "running={}", u8::from(self.running));
        if let Some(f) = &self.failed {
            let _ = writeln!(s, "failed={}", one_line(f));
        }
        if let Some(ms) = self.bench_ms {
            let _ = writeln!(s, "bench_ms={ms}");
        }
        for t in &self.tests {
            let _ = writeln!(s, "{}={} v{}", t.id, t.value, t.version);
        }
        if !self.unsupported.is_empty() {
            let _ = writeln!(s, "unsupported={}", self.unsupported.join(","));
        }
        if !self.picks.is_empty() {
            let list: Vec<String> = self.picks.iter().map(|(k, w)| format!("{k}:{w}")).collect();
            let _ = writeln!(s, "picks={}", list.join(","));
        }
        s
    }

    /// The text the Copy Report button puts on the clipboard: a whole one-device profile file, which [`GpuProfile::parse`] reads back.
    pub fn report(&self) -> String {
        format!("{HEADER}\n{}", self.section_text())
    }
}

/// The file: the devices measured so far, the most recently measured last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuProfile {
    pub entries: Vec<GpuEntry>,
}

impl GpuProfile {
    /// Reads a file. Lines that do not parse are ignored (a hand-edited or newer file never fails the game).
    pub fn parse(text: &str) -> GpuProfile {
        let mut entries: Vec<GpuEntry> = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("[gpu ").and_then(|r| r.strip_suffix(']')) {
                entries.push(GpuEntry::bare(rest.trim(), "", DeviceKind::Other));
                continue;
            }
            let (Some(e), Some((key, value))) = (entries.last_mut(), line.split_once('=')) else { continue };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "name" => e.name = one_line(value),
                "type" => e.kind = DeviceKind::from_word(value),
                "measured" => e.measured = value.to_string(),
                "clock" => e.clock = if value == "fence" { Clock::Fence } else { Clock::Timestamp },
                "running" => e.running = value == "1",
                "failed" => e.failed = Some(value.to_string()).filter(|v| !v.is_empty()),
                "bench_ms" => e.bench_ms = value.parse().ok(),
                "unsupported" => e.unsupported = value.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect(),
                "picks" => {
                    e.picks = value.split(',').filter_map(|p| p.split_once(':')).map(|(k, w)| (k.trim().to_string(), w.trim().to_string())).filter(|(k, w)| !k.is_empty() && !w.is_empty()).collect();
                }
                _ => {
                    // a test line: `<value> v<version>`
                    let Some((num, ver)) = value.split_once(' ') else { continue };
                    let (Ok(v), Some(Ok(version))) = (num.parse::<f32>(), ver.trim().strip_prefix('v').map(str::parse::<u32>)) else { continue };
                    e.set_test(key, v, version);
                }
            }
        }
        // a fingerprint that appears twice keeps its last section
        let mut out: Vec<GpuEntry> = Vec::new();
        for e in entries {
            out.retain(|o| o.fingerprint != e.fingerprint);
            out.push(e);
        }
        while out.len() > MAX_ENTRIES {
            out.remove(0);
        }
        GpuProfile { entries: out }
    }

    /// The file's text.
    pub fn text_of(&self) -> String {
        let mut s = format!("{HEADER}\n");
        for e in &self.entries {
            s.push_str(&e.section_text());
        }
        s
    }

    pub fn find(&self, fingerprint: &str) -> Option<&GpuEntry> {
        self.entries.iter().find(|e| e.fingerprint == fingerprint)
    }

    /// Puts `entry` in as the most recent one (replacing the one with its fingerprint); more than [`MAX_ENTRIES`] drops the oldest.
    pub fn upsert(&mut self, entry: GpuEntry) {
        self.entries.retain(|e| e.fingerprint != entry.fingerprint);
        self.entries.push(entry);
        while self.entries.len() > MAX_ENTRIES {
            self.entries.remove(0);
        }
    }
}

/// `vendor_id:device_id:driver_version_raw:driver_id` (the two ids in hex, the driver version as the raw number): a driver update
/// or another GPU is a new fingerprint. `driver_id` is the `Debug` text of the Vulkan driver id (`NVIDIA_PROPRIETARY`) or empty.
pub fn fingerprint(vendor_id: u32, device_id: u32, driver_version_raw: u32, driver_id: &str) -> String {
    let id: String = driver_id.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    format!("{vendor_id:x}:{device_id:x}:{driver_version_raw}:{}", if id.is_empty() { "UNKNOWN" } else { &id })
}

fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// `YYYY-MM-DDTHH:MM:SSZ` of a Unix time in seconds (UTC; no time zone data needed).
pub fn utc_text(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}
