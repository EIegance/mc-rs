# GPU-MICROBENCH - one shared GPU micro-bench that sets the Auto tier of costly graphics options (plan, 2026-11-10)

User 2026-11-10 (BIOME-ATMOSPHERE decision 2, `VOLUMETRICS-RESEARCH.md` section 9): "Micro bench for many features would be good". One hidden,
one-time measurement of the Vulkan device (under 2 s), stored per GPU and driver; options that cost GPU time get an `auto` word that resolves
to a tier from those numbers; any word the player picks wins. Vulkan only (memory `vulkan-only-features`); OpenGL runs no bench and every
`auto` there resolves to its OpenGL fallback. Behaviour of the game never depends on it: only picture options and thread-wait strategy.

Read for this plan: `crates/render-vk/src/{caps,device,instance,frame,headless}.rs`, `crates/client/src/vk_backend.rs` (`VkState::init`),
`crates/mc-settings/src/{lib,registry,file}.rs`, `crates/client/src/{settings_model,settings_screens,settings_store,lod_cfg}.rs`,
`VOLUMETRICS-RESEARCH.md` (branch `worktree-agent-a86caa0d8202f87cd`), `CLIENT-PLAN-2.md` (SPIN-UMA, D1, D3), `GPU-PLAN.md`, `../lod/LOOK-PLAN.md`.

## 1. What exists today (facts)

- **Device facts, no speed.** `Caps::probe` (`render-vk/src/caps.rs`) already reads `device_name`, `device_type` (`"INTEGRATED_GPU"` /
  `"DISCRETE_GPU"` as `Debug` text), `vendor_id`, `device_id`, `driver_version_raw`, `driver_id`, `limits.timestamp_period_ns`,
  per-family `timestamp_valid_bits`, `memory.rebar` and the UMA window (`device_local_host_visible_bytes`). `Device` exposes
  `timestamp_valid_bits()` / `timestamp_period_ns()`. Nothing measures throughput; nothing picks a quality by speed.
- **Timestamp code to copy.** Four timestamp-pool users: `frame.rs:351` (frame GPU time), `emu/gpass.rs:125` (GP-0 per pass),
  `emu/marks.rs:35`, `lod/replay.rs:121` (a one-shot replay with `1 + 3 * frames` stamps - the closest model for a bench).
- **Where it can run.** `vk_backend::VkState::init` (`client/src/vk_backend.rs:556`) creates the `Renderer` (`new_windowed` / `new_offscreen`),
  then sets the tier request and builds `Terrain`, then registers the emulator, whose worker owns the queue from then on. `Device` has no
  queue lock, so the bench must run either in `init` before the emulator is registered, or later as a job on the render thread.
- **Settings.** `mc-settings` is data only, std only; the game, the launcher and the Server Manager read it. A key's default is
  `DefaultValue::{Fixed, ByRenderer, ByBuild, Absent}`; `rust-extensions.txt` holds **only keys that differ from the default**
  (`file.rs` header), so a default that changes reaches every player who never touched the key. Rows on Graphics / Performance carry a
  `Cost` tag (`HighCost`: `render_distance`, `uncapped_fps`; `MediumCost`: `entity_distance`, `antialiasing`, `lod`, `lod_distance`,
  `lod_quality`, `shine_bloom`). `vk_tier` already has an `auto` word (capabilities, not speed). Sliders already have a "no key, something
  else decides" notch (`End::GameSetting`), which is the precedent for `auto`.
- **UI.** `settings_model::value_text` makes the `Label: Value` text (with one special case, `voice_mic_device`, that computes the label);
  `Control::Editor(name)` rows open a custom screen (`settings_screens::editor`: `inv_sort`, `voice`).
- **Test rigs.** `render-vk/tests/*.rs` run on lavapipe when it is installed (`lvp_icd.json` check, e.g. `tests/aa.rs:24`), else skip.
  GPU-PLAN D1: no iGPU machine for gates; the weak-GPU stand-in is the clock-locked RTX (`gpu_gate.py`, admin). CLIENT-PLAN-2 D1 (user):
  **no iGPU capture runs by the user** - this bench is how iGPU numbers arrive passively, on the laptop's own first start.

## 2. Design

### 2.1 When it runs

| trigger | what runs |
|---|---|
| Vulkan start, no profile entry for this **fingerprint** | the whole bench |
| entry exists but some tests have an older **test version** (a feature added or changed its representative pass) | only those tests |
| entry was measured **on battery** and this start is on AC (Windows `GetSystemPowerStatus`; decision D4) | the whole bench, once |
| player presses **Test Again** (section 2.6) | the whole bench, live |
| a start finds the **running marker** of a bench that never finished (driver crash, hang, kill) | nothing: the entry is written `failed=crash`, device-type fallbacks apply, no automatic retry until the fingerprint changes |
| `MC_GPU_BENCH=0` / `=force`, `MC_GPU_PROFILE=<file>` | skip / run anyway / load this profile instead (tests, screenshot runs, A/B) |
| OpenGL renderer, or Vulkan without timestamps and without a usable fence clock | no bench; fallbacks |

Fingerprint = `vendor_id:device_id:driver_version_raw:driver_id` (all from `Caps`). A driver update or another GPU (a laptop that
switches to its dGPU, a portable install on another PC) is a new fingerprint; the old entries stay in the file (up to 8, oldest dropped).

**Where in the start:** inside `VkState::init`, right after `Renderer::new_*` and before `Terrain` / the emulator exist, on the init
thread, against a private 1920x1080 offscreen target (never the swapchain). The window is open but shows nothing yet, as on any first
start that compiles pipelines; this happens once per GPU / driver. Alternative (D2): defer to the first title-screen frame as a render-thread
job (the same mechanism as Test Again), so the first frame is not delayed but the title screen holds still for under a second once.

### 2.2 What it measures

All passes draw or dispatch into private resources at a **reference size of 1920x1080** (2 073 600 px) so numbers compare across windows;
a pixel-bound cost is scaled to the player's pixels later (2.4). Each test: one **calibration** submit (small N), N scaled so a timed submit
takes 2-8 ms (never above 20 ms: below Windows' 2 s TDR by 100x even on a 10x misjudged GPU), one **warm-up** submit (clocks ramp from
idle), three **timed** submits; the result is the **minimum** of the three (peak the GPU reaches when busy; startup noise only ever makes it
slower). Timing: two timestamps around the work in the same command buffer (`timestamp_valid_bits > 0`), else fence wall time
(`Instant` around submit + `wait_for_fences`) with a flag `clock=fence` (overestimates by the submit latency: conservative).

| id | metric (unit) | pass | feeds |
|---|---|---|---|
| `fill` | opaque fill (Gpix/s) | 16 layers of a full-target quad, flat colour, RGBA8, blend off, depth off | class, AA, LOD fragment share |
| `blend` | blended fill (Gpix/s) | same, `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` | translucency-heavy options (bloom, weather, fog layers) |
| `tex` | trilinear texel rate (Gtex/s) | full-target quads sampling a 2048^2 mipmapped RGBA8 array, 4 fetches / px, 1:1 texel mapping | LOD tile array (LK-2), mipmaps |
| `aniso` | cost ratio of 16x vs trilinear | a grazing ground plane, same fetches with `maxAnisotropy` = min(16, limit) | `anisotropic` (candidate only, 3.3) |
| `alu` | FP32 rate (TFLOP/s) | compute, 64 threads x 256 dependent FMA x 8 chains, result written once | fog math, froxel medium / light |
| `bw` | device memory bandwidth (GB/s) | compute copy of a 32 MiB storage buffer into another (read + write counted) | UMA vs dedicated, froxel history, uploads |
| `msaa4` | ms at reference | 1080p 4x MSAA colour + depth, 200k small triangles, resolve | `antialiasing` MSAA words |
| `post` | ms at reference | the real FXAA and SMAA pipelines (`post/fxaa.rs`, `post/smaa.rs`) on a fixed noise image | `antialiasing` FXAA / SMAA words |
| `fog` | ms at reference | the real `parts/fog.wgsl` analytic tier over 4 full-target quads (VOLUMETRICS 4.5); until ATM-4a lands, a proxy: ~45 FMA + one 3D fetch per fragment | `atmos_fog_quality` |
| `froxel_s` / `froxel_l` | ms (resolution-free) | one froxel frame (fill + integrate + one full-target apply) on the 64x36x32 and 128x72x64 grids; arrives with ATM-8a | `atmos_fog_quality` volume words |
| `lod` | ms at reference | a synthetic LOD frame: a 512 x 512 depth-tested heightfield (~520k triangles) drawn with the LOD pipeline layout and a tile-array fetch per fragment; replaced by the real `lod.wgsl` once LK-2 lands | `lod_quality` |

Each row has its own **test version** (a `u32` in `microbench::TESTS`): a feature that changes its representative pass bumps only its row,
so the next start re-runs only that test (tens of ms).

**Budget.** Estimates (to be checked by MB-1's PC run): pipelines (about 10) built in parallel on the existing worker pool, first compile
on an Intel driver 10-40 ms each -> 50-150 ms wall; resources (one 8 MiB target, one 33 MiB MSAA target, a 22 MiB texture array, two 32 MiB
buffers; peak ~130 MiB, freed at the end) 20-40 ms; tests on a weak iGPU 11 x (calibration + warm-up + 3 x <= 8 ms) <= 450 ms, on the
RTX < 100 ms. Total: ~0.7 s on a weak iGPU, ~0.25 s on the PC. **Hard cap 2.0 s wall**: tests left when the cap hits are marked missing,
their rules use the device-type fallback this start, and they run at the next start (resume). Any fence wait over 500 ms aborts the bench
(`failed=timeout`); any Vulkan error aborts it (`failed=<error>`). A failed bench never blocks the game.

### 2.3 Where the results live

`<game dir>/gpu-profile.txt` (next to `rust-extensions.txt`; same atomic write, `mc_settings::file::write_atomic`), plain `key=value`
with one `[gpu <fingerprint>]` section per device, so the launcher can read it with the standard library:

```
# GPU micro-bench results (format 1). Delete this file to measure again.
[gpu 8086:5917:1660893:INTEL_PROPRIETARY_WINDOWS]
name=Intel(R) UHD Graphics 620
type=integrated
measured=2026-11-12T18:03:11Z
power=ac
clock=timestamp
running=0
fill=2.6 v1
blend=1.9 v1
tex=11.0 v1
alu=0.36 v1
bw=21.5 v1
...
picks=atmos_fog_quality:analytic,lod_quality:fast,vk_solid_split:on
```

`picks=` is what Auto chose last time (for hysteresis, 2.4, and for the launcher's label). `running=1` is written before the first submit
and cleared after the last: the crash marker. The flight recorder (`client/src/flight.rs`) copies the active section into each record; the
modern F3 (`debug_info`) shows `GPU class: Weak (measured 2026-11-12)`. Nothing is uploaded anywhere.

### 2.4 How features declare tiers (in `mc-settings`, data only)

New module `crates/mc-settings/src/gpu_tiers.rs` (std only, like the rest of the crate):

```rust
pub enum Metric { Fill, Blend, Tex, Aniso, Alu, Bw }                 // throughputs
pub enum Pass { Msaa4, Fxaa, Smaa, Fog, FroxelS, FroxelL, Lod }      // ms at the reference size
pub enum Need {
    Always,
    Integrated, Discrete,                                             // device type, no bench needed (SPIN-UMA)
    AtLeast(Metric, f32),
    PassMs { pass: Pass, scales_with_pixels: bool, budget_ms: f32 }, // predicted ms on the player's pixels <= budget
    All(&'static [Need]),
}
pub struct TierRule {
    pub key: &'static str,                              // a registry key whose Choice list has "auto"
    pub ladder: &'static [(&'static str, Need)],        // best first; the first whose Need holds wins; the last is Always
    pub no_bench_discrete: &'static str,                // fallback words when there is no profile (GL, failed, missing test)
    pub no_bench_integrated: &'static str,
    pub gl: &'static str,                               // what auto means on OpenGL
}
pub static TIER_RULES: &[TierRule] = &[ /* section 3 */ ];
pub fn resolve(rule: &TierRule, gpu: Option<&GpuEntry>, pixels: u32, last: Option<&str>) -> &'static str;
```

`crates/mc-settings/src/gpu_profile.rs` holds `GpuEntry` (the section above), `parse` / `text_of`, `fingerprint`, `upsert` (keeps 8).

**Prediction.** `PassMs` with `scales_with_pixels` predicts `ms_ref * pixels / 2_073_600`; `pixels` = the primary monitor's full-screen
size times `(render_scale / 100)^2` when `non_native_rendering` is on (decision D5: the full-screen size, the worst case the player meets,
read once per start). Grid passes (`FroxelS`, `FroxelL`) do not scale.

**Hysteresis.** A Test Again whose numbers move a pick by one rung only when the deciding value is more than 10 % past the threshold;
otherwise `last` (from `picks=`) is kept. A first measurement has no `last`.

**Global budget (decision D3).** Each rule has its own budget (below). Recommended addition: the Auto picks together may spend at most
**4 ms at the player's pixels** (a quarter of a 60 fps frame on top of the base frame); if the sum of the chosen rungs' predicted ms is
over it, rules are stepped down one rung at a time in the order of `TIER_RULES` from the end (the least important last in the table).

**Resolution at run time.** The client resolves an `auto` word in exactly one place, `crate::gpu_bench::word(key, file_word) -> &str`, used
by each consumer that parses the key (`lod_cfg.rs` for `lod_quality`, `aa_options.rs` for `antialiasing`, `gfx_options.rs` for the Vulkan
optimisations, the ATM consumer). Picks are computed once per start (after the bench) and again after Test Again; they never change during
play otherwise (no flicker on window resize).

### 2.5 Player overrides win

`auto` is an ordinary word of the row's `Control::Choice` list. A tiered row's registry default is `Fixed("auto")` **only where the user
decides so** (hard rule 3; table in section 3); then an absent key means Auto, any other word in the file is the player's pick and is used
as is, and the Defaults button returns the row to Auto. A row whose default stays a fixed word still gains `auto` as a choice. Toggles
that get Auto become three-word choices (`auto` / `on` / `off`); old files' `on` / `off` stay valid. `MC_OPT_<KEY>` and `MC_GPU_PROFILE`
win over everything, as today. The launcher shows `Auto` and, when `gpu-profile.txt` has a `picks=` entry for the last-used GPU,
`Auto (Balanced)`; it never measures.

**Label.** `settings_model::value_text` gets one more case: a `Choice` whose word is `auto` and that has a `TierRule` shows
`Auto (<label of the resolved word>)`, e.g. `Detail: Auto (Balanced)`, `Atmosphere: Auto (Analytic)`. The hint (Option Hints on) adds
"Auto follows the graphics card test." Button fit: the existing fit test covers `Auto (` + the longest label of each list.

### 2.6 Test Again (in-game) and the report

A registry row `Setting::new("gpu_bench_screen", Video, "Graphics Card Test...", Control::Editor("gpu_bench"), Fixed(""), Live).absent()
.vk().at(U::Graphics, "Rendering").cost(C::NoCost)` opens `crates/client/src/gpu_bench_screen.rs` (registered in `settings_screens::editor`):
device name and type, when measured, `power`, the class (Strong / Mid / Weak by `alu` and `fill`), each tiered option with its Auto pick
and its predicted ms, and buttons **Test Again**, **Copy Report** (the section's text to the clipboard via `clipboard.rs`, for the player to
paste if they want; nothing is sent), **Done**. Test Again posts a job to the render thread (the emulator worker owns the queue): the worker
finishes the frame in flight, waits idle, runs the bench (same code, same cap), and the screen draws "Testing the graphics card..." for the
frame before. Picks then re-resolve and apply live (all tiered rows are `Live`).

## 3. The first rules (estimates; tuned from MB-1's PC numbers and the clock-locked RTX proxy)

| key | ladder (best first) | fallback discrete / integrated / GL | default Auto? |
|---|---|---|---|
| `atmos_fog_quality` (ATM-4b, decided) | `volume_shafts`: Discrete and FroxelL <= 0.5 ms; `volume`: FroxelS + Fog(px) <= 0.8 ms; `analytic`: Fog(px) <= 0.8 ms; `simple` | `analytic` / `analytic` / `simple` | yes (BIOME-ATMOSPHERE decision 2) |
| `vk_spin` (SPIN-UMA, new row) | `park`: Integrated; `spin` | `spin` / `park` / `spin` | yes (CLIENT-PLAN-2 D3: park on integrated only) |
| `lod_quality` | `fine`: Lod(px) <= 1.5 ms; `balanced`: Lod(px) <= 4.0 ms (LOD PLAN 8 budget); `fast` | `balanced` / `fast` / n.a. | D1 (recommended yes; `lod` itself stays off by default) |
| `vk_solid_split` (Early-Z, "for weak and integrated cards", same picture) | `on`: Fill < 10 Gpix/s or Integrated; `off` | `off` / `on` / n.a. | D1 (recommended yes, after an A/B on the clock-locked proxy shows the win) |
| `antialiasing` | `smaa`: Smaa(px) <= 0.5 ms; `fxaa`: Fxaa(px) <= 0.3 ms; `off` | `off` / `off` / n.a. | D1 (recommended **no**: it changes vanilla's look; Auto offered as a word) |
| `shine_bloom` (when built) | `on`: Blend >= 20 Gpix/s; `off` | `off` / `off` / `off` | decided with Shine |

Not tiered (recorded so they are not re-proposed): `render_distance` (vanilla's Video Settings decides; a bench-chosen view distance would
surprise), `mipmap_levels` / `anisotropic` / `biome_blend` / `clouds_far` / `dynamic_lights` (low cost, they change the look: the player
chooses), `vk_tier` (capabilities, not speed; already `auto`), `render_scale` / `non_native_rendering` (the Low-End lever stays manual).

### 3.1 How the user's two machines land (estimates; peak figures x 0.6-0.8 for a micro-bench)

| | PC: RTX 4060 Ti, 2560x1440 (3.69 Mpx) | laptop: weak iGPU (UHD 620 class, 1920x1080) | (if Iris Xe / Vega 8 class) |
|---|---|---|---|
| fill / blend Gpix/s | ~80-100 / ~60-80 | ~2-3 / ~1.5-2 | ~8-15 / ~6-10 |
| tex Gtex/s, alu TFLOP/s, bw GB/s | ~200, ~15, ~250 (L2 helps) | ~10, ~0.35, ~20 (shared DDR4) | ~30, ~1.3, ~35 |
| Fog(px) / FroxelS / FroxelL | ~0.05 / ~0.02 / ~0.15 ms | ~0.5 / ~0.5 / ~6 ms | ~0.2 / ~0.2 / ~2 ms |
| Lod(px), Smaa(px) | ~0.6 ms, ~0.25 ms | ~5 ms, ~1.6 ms | ~2 ms, ~0.6 ms |
| **Auto picks** | fog `volume_shafts`, LOD `fine`, Early-Z `off`, spin `spin`, (AA `smaa` if D1) | fog `analytic`, LOD `fast`, Early-Z `on`, spin `park`, (AA `off`) | fog `volume`, LOD `balanced`, Early-Z `on`, spin `park`, (AA `fxaa`) |
| class, bench time | Strong, ~0.25 s | Weak, ~0.7 s | Mid, ~0.4 s |

The laptop's real numbers arrive in its `gpu-profile.txt` the first time the user plays there; Copy Report brings them back only if the
user chooses to.

## 4. Slices (feature lane: `builder`, own tests, `preland.py --quick`; one builder at a time on `render-vk`)

| id | what | size | files / functions | tests |
|---|---|---|---|---|
| MB-0 | Data model and resolver, no GPU: `GpuEntry`, file format, fingerprint, `upsert`; `Need`, `TierRule`, `TIER_RULES` (only `vk_spin`'s rule at first), `resolve`, prediction, hysteresis, global budget | S | new `mc-settings/src/gpu_profile.rs`, `gpu_tiers.rs`; `lib.rs` exports; `tests.rs` | fake profiles as consts (`RTX_4060_TI`, `UHD_620`, `IRIS_XE`, `LAVAPIPE`, `NO_TIMESTAMPS`, `PARTIAL`, `BATTERY`, `FAILED`): a golden table key x profile -> word; **monotonic**: every metric x k (k > 1) never gives a lower rung; ladders end in `Always`; every rule's key exists, is a `Choice` holding `auto` and every ladder word; parse / write round trip; 9th GPU drops the oldest; hysteresis keeps `last` inside 10 % |
| MB-1 | The bench in `render-vk`: plan, adaptive sizing, timestamp and fence clocks, the 9 generic tests (`fill` .. `post`, the `fog` / `lod` proxies), cap and abort, an example that prints the section | M | new `render-vk/src/microbench/{mod,passes,timing}.rs`, `shaders/microbench_{fill,tex,alu,bw,geo}.wgsl` (+ `build.rs` list), `shaders.rs` getters, `examples/microbench.rs` | pure: `size_for(calib_ms) -> N` clamps to 2-8 ms and 20 ms max; minimum-of-3; fence clock path with a fake clock; cap marks the rest missing. Lavapipe (`tests/microbench.rs`, skips without it, `Plan::tiny()`): finishes, every metric finite and > 0, `clock=timestamp`. PC GPU (agent, shared GPU allowed): `examples/microbench` 3 runs within +-10 %; the bench time printed |
| MB-2 | Client wiring: trigger table 2.1, crash marker, power state, env vars, `gpu-profile.txt` in the game dir, run in `VkState::init` after `Renderer::new_*`, global `gpu_bench::profile()` / `word()`, flight record + F3 line + one log line | S-M | new `client/src/gpu_bench.rs`; `vk_backend.rs` (`VkState::init`); `flight.rs`; `debug_info.rs` | trigger decisions as a pure function over (file, fingerprint, power, env) with every row of 2.1; marker found -> `failed=crash` and no run; `MC_GPU_PROFILE` loads a fixture; GL start never benches; a start with a complete entry adds 0 GPU work (counter) |
| MB-3 | `auto` words and labels: `vk_spin` row + SPIN-UMA reading it; `lod_quality`, `vk_solid_split`, `antialiasing` gain `auto` (defaults per D1); consumers call `gpu_bench::word`; `Auto (X)` in the game and the launcher | S | `registry.rs` rows; `settings_model.rs` `value_text`; `lod_cfg.rs`, `aa_options.rs`, `gfx_options.rs`; `launcher/src/ext_store.rs` label | registry tests (auto in list, defaults as decided); label fit; a file word beats Auto; Defaults removes the key; consumers get the resolved word under each fake profile; launcher label with / without a profile |
| MB-4 | Graphics Card Test screen, Test Again as a render-thread job, Copy Report | S-M | `registry.rs` row `gpu_bench_screen`; new `client/src/gpu_bench_screen.rs`; `settings_screens::editor`; a job hook in `render-vk/src/emu/thread.rs` | screen model with a fake profile (rows, picks, predicted ms); the job runs between frames (headless emu test on lavapipe); picks re-apply live; report text round-trips through `gpu_profile::parse` |
| MB-5 | Representative passes that ride with their features: ATM-4a swaps the `fog` proxy for `parts/fog.wgsl` (bump `fog` v2) and registers `atmos_fog_quality`'s rule (this is ATM-4b); ATM-8a adds `froxel_s` / `froxel_l`; LK-2 swaps the `lod` proxy for `lod.wgsl` (bump `lod` v2); Shine adds bloom's rule | S each | the feature's slice | the feature's own GPU-ms numbers on the PC; MB-0's golden table extended |

Order: MB-0 -> MB-1 -> MB-2 -> MB-3 (needs D1) -> MB-4; MB-5 items land inside ATM / LK / Shine. MB-0 and the MB-1 shaders can run in
parallel (different crates). Done = the PC's profile file written on first Vulkan start, the picks shown as `Auto (X)`, Test Again working,
and all tiered rows identical to today when the player has picked a word.

## 5. Risks

- **Startup clocks / power plans.** Laptops start slow and may sit in a power-saving plan: warm-up submit, minimum of 3, `power=` with
  the one AC re-run (D4). A residual under-estimate only ever picks a cheaper rung.
- **Driver compile time** dominates the first run on Intel; parallel pipeline builds and the 2 s cap bound it; missing tests resume next start.
- **TDR / hangs.** 2-8 ms submits, 20 ms ceiling, 500 ms fence timeout, crash marker: a GPU that hung once is never benched again
  automatically.
- **Synthetic vs real passes.** The `fog` and `lod` proxies may mispredict until MB-5 swaps in the real shaders; budgets carry a margin.
- **Thresholds from estimates** (no iGPU captures, CLIENT-PLAN-2 D1): tuned on the RTX and the clock-locked proxy; the hysteresis and the
  player override keep a wrong guess cheap.

## 6. Decisions for the user (recommendation first)

1. **D1 Which rows default to Auto:** fog (decided) and the spin (decided), plus **`lod_quality` and `vk_solid_split` (same picture or the
   LOD's own detail level)**; `antialiasing` keeps Off with Auto offered as a word (it changes vanilla's look). Or: every tiered row
   defaults to Auto, AA included.
2. **D2 When the first bench runs:** **at start, before the first frame** (a blank window for under a second, once per GPU / driver); or at
   the first title-screen frame (the title holds still for under a second once).
3. **D3 Shared budget:** **per-rule budgets plus a 4 ms total for the Auto picks** at the player's pixels; or per-rule budgets only.
4. **D4 Measured on battery:** **measure again once on AC**; or keep the battery numbers (cheaper picks on that laptop).
5. **D5 Pixels the prediction uses:** **the monitor's full-screen size x render scale**, read once per start; or the window's size at start.
6. **D6 Copy Report button** on the test screen: **yes** (nothing is sent; the user pastes it only if they want); or no button.

## 7. User decisions (2026-11-10)

- D1: **"All graphic features are off by default, lossless performance features on by default."** The bench never turns a graphics
  feature on; it picks the *quality tier* (Auto) a feature uses once the player turns it on, and the bench tier sets LOD distance /
  detail on first start (GPU-LOD-PLAN decision 1). Biome atmosphere, fog volumes and light shafts start **off** (supersedes the
  earlier "on" in BIOME-ATMOSPHERE-PLAN decision 1 and VOLUMETRICS decision 4).
- D2 (user: "you decide"): before the first frame.
- D3 (user: "you decide"): per-feature budgets plus a 4 ms total for the Auto picks.
- D4: no battery handling - "just assume it's plugged in" (the user has no laptop to test).
- D5, D6: recommendations taken (full-screen size x render scale; Copy Report button).
