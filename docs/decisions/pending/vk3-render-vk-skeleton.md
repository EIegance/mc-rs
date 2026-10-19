## D-pending: VK3 - `render-vk` headless skeleton, capability probe, shader toolchain

**What.** New crate `crates/render-vk` (ash 0.38 `loaded`, gpu-allocator 0.28, serde_json; naga 30.0.1 as a build-dependency). Nothing outside it changed.
- `Instance::new(validation)`: `Entry::load` (a machine without the loader gets `Err(VkError::Load)`, tested with a bogus library path), requests API
  min(loader, 1.3), optional `VK_LAYER_KHRONOS_validation` + debug-utils messenger whose callback counts errors / warnings (and keeps the first 32 texts).
  Missing layer = `Err(ValidationUnavailable)`. Device pick (`choose_device`, pure + unit-tested): `MC_VK_DEVICE=<index>`, else discrete > integrated > virtual > any, devices without a graphics queue skipped.
- `Caps::probe`: read-only. API / driver, the D3-D5 features, `D32_SFLOAT` / `B8G8R8A8_UNORM`, memory heaps incl. the device-local host-visible (ReBAR) window,
  queue families (dedicated compute / transfer), subgroup size, and the modern-tier paths below. Feature structs are chained only for extensions the device lists.
  `minimum_met()` = Vulkan 1.2 + dynamic rendering + extended dynamic state (core in 1.3) + both formats; `missing()` names what lacks. `tier()` = `Modern` when the
  minimum is met and Vulkan 1.3 + synchronization2 + maintenance4 + bindless descriptor indexing (runtime array, partially bound, sampled-image update-after-bind,
  non-uniform indexing) + buffer device address + timeline semaphores are all present; otherwise `Baseline`.
- `Headless`: R8G8B8A8 target + reverse-Z D32 (clear 0, GREATER), dynamic rendering (core 1.3 or `VK_KHR_dynamic_rendering`; `force_khr_dynamic_rendering` tests the 1.2 path on a 1.3 device),
  one pipeline from `shaders/tri.wgsl` with a 32-byte push constant, readback through a GpuToCpu buffer.
- `examples/vk_info.rs`: prints devices + `Caps` + `minimum_met` / `missing` / `tier` as JSON (`--validation` adds the counters).

**Framing (user, 2026-10-18).** The modern tier is only about using the hardware for more performance, not features. `vk_info` is read as "which performance paths this GPU
supports" (bindless textures, buffer device address, draw-indirect-count, mesh shaders, async compute / transfer queues, timeline semaphores, ReBAR). Nothing is built because it
exists; a path is taken only if a bench shows a gain. The ray tracing / fragment-shading-rate flags are probed only because the brief lists them (they are not wanted features).

**Shader toolchain verdict.** naga 30 compiles WGSL to SPIR-V in `build.rs` (pure Rust, the same naga as the workspace's wgpu, no new heavy dependency tree): works, validated
with `Capabilities::all()`, `lang_version` 1.3, `WriterFlags::empty()` (no y flip: the WGSL is written in Vulkan clip space; the emulator will hand over Vulkan clip space). Gotchas:
naga 30 names push constants the `immediate` address space (`var<immediate>`, not `var<push_constant>`); `ADJUST_COORDINATE_SPACE` must stay off. No checked-in SPIR-V fallback was needed.
Mesh / task shaders and ray queries still need GLSL + glslangValidator (not exercised here).

**Test setup (GCP).** Ubuntu 24.04 VM: `mesa-vulkan-drivers` (lavapipe, `lvp_icd.json`) was installed; `vulkan-validationlayers` was installed with `sudo apt-get install` (a one-time VM change;
the Oracle VM needs the same before running `render-vk`'s tests there). `tests/headless.rs` skips with a `SKIPPED` line on a machine with no Vulkan, but fails when Vulkan is expected
(`MC_VK_REQUIRE=1`, or a lavapipe ICD file is installed), so a VM without the packages cannot pass silently. Checks: far-then-near and near-then-far give the identical image, the nearer
(green) triangle wins at the overlap, 512-pixel triangle areas, empty draw list = all background, and validation reports 0 errors, 0 warnings; both dynamic-rendering paths.

**Alternatives.** wgpu (rejected in D5); glslang for all shaders (needs the SDK in the build); `ash` linked instead of loaded (a panic-free missing-driver path needs `loaded`).

**Mutants** (`tests/mutants/vk3.py`, mutgen 30, GCP): 18 killed, 5 compile errors, 7 survived and explained: `sync2_ext ||` (extra chained feature struct on a 1.3 device; the result reads `f13`, unobservable),
`eds3` chain deleted (the EDS3 flags are device-specific; PC `vk_info` shows them true, lavapipe is not guaranteed), the `0` of `max_update_after_bind_sampled_images` on a < 1.2 device,
`array_layers(2)` (extra unused layer), the null guard of the debug callback (the loader never passes null), and two test-side mutations that stay equivalent (`usable` array longer than `types`; a second `false`).
The first run found a real gap (`core13` with `>`: the default path silently took the KHR route); `uses_khr_dynamic_rendering()` and the test now pin it.
