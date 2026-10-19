## D-pending: the GL dispatch layer (VK4): `GlApi`, feature `vulkan`, `ForwardApi`

**What.** `render-gl` feature `vulkan` (client feature `vulkan` forwards it). `build.rs` emits, besides VK2's `gl_used.txt`, a trait
`gl::GlApi: Send + Sync` with one `unsafe fn X(&self, ..) -> ..` per GL command the client uses (94; raw GL signatures, pointer
types as in the bindings) and one wrapper per command: `if vk_active() { api().X(..) } else { raw::X(..) }`. `gl::register_api(&'static dyn GlApi)`
sets a `OnceLock` once at start (false if already set); `vk_active()` = it is set, `api()` returns it (panics if not). A build with the
feature and no backend registered stays on raw GL (one `OnceLock::get`, an acquire load plus a branch per call). `gl::ForwardApi` is the
generated test backend: every method counts in `gl::FORWARDED` and calls `raw::X`. `render_gl::load` registers it when `MC_GL_FORWARD=1`
(`render_gl::register_forward_api()` for tests); `trace_flush()` prints `ForwardApi forwarded N calls` when it was used (in each scene's
`run/screens/<scene>/rust.log`: the proof that the layer was in the path).
**Composition.** `gl-trace` + `vulkan`: the trace wrappers are the `gl::X` the client sees, they call `disp::X` (the dispatch wrappers,
`pub mod disp`), which call the backend or `raw`. Trace outermost, so a Vulkan backend is traced as the client sees it.
**Generator layout.** The pure part moved from `build.rs` to `crates/render-gl/gen/emit.rs` (scan, `Sig`, `kind`, `ptr_entry`, `emit_trace`,
`emit_api`, `emit_dispatch`, `emit_bindings`); `build.rs` keeps the registry walk. `lib.rs` includes `emit.rs` in test builds, so the emitters
have unit tests (13, no GL needed). A pointer command still needs its `ptr_entry` (the hand-written length table of the trace) in the
`vulkan` mode: without one the build fails, with one the trait method carries a doc line naming the pointer parameters. A backend takes
the lengths from that table (`trace.rs` `*_len`); VK6 may move them out of `trace.rs` when it needs them.
**Default build unchanged.** No feature: `gl_bindings.rs` is the registry's output as before. sha256 of the generated `gl_bindings.rs`,
main (d6e05cf2) vs this branch: both `4341a96dc82a4a3b4dd5a3c5b8f7c24fdc792b1fbba1f4312d313b532a07eea9`. Release `.text` of `mc-client`
(default features, GCP, same target dir): main 10600592 B, branch 10600592 B (0.000 %); with `--features vulkan` (GL selected, nothing
registered) 10736064 B (+1.28 %, the 94 branches plus the trait glue).
**Evidence** (GCP, Xvfb 1280x1024x24 + llvmpipe, VK2's 40 scenes; E = `gl-trace` build, F = `gl-trace,vulkan` build with `MC_GL_FORWARD=1`, recorded in
one run): `gltrace.py diff E F` -> `GLTRACE OK 40/40`; F against VK2's recording D (final VK2 code) -> `GLTRACE OK 40/40`. Every scene's `rust.log` has
`ForwardApi forwarded N calls` (e.g. tnt_cave 137931, inv_items_atlas 361310). (An earlier E-vs-F run failed `plains`, `rain`: E was recorded at a VM load of
140, 474 vs 251 frames, the wall clock; re-recorded together they were identical, and the final full run is 40/40.)
Unit tests: `cargo test -p render-gl` 13 passed (default: the emitters), `--features vulkan` 16, `--features vulkan,gl-trace` 40 (24 of the trace + 16).
`remote.py clippy --vm gcp` -> `CLIPPY OK`; also clean with `-D warnings` for `render-gl --features vulkan[,gl-trace] --tests` and `client --features vulkan[,gl-trace]`.
Mutants (`tests/mutants/vk4.py`, `mutgen.py HEAD --max 30`, one line replaced by two for the env check = 31, test: `-p render-gl --features vulkan`): 19 killed, 5 do not compile, 1 skipped,
6 survive, all explained: `while i + 4 <= len` and `used.len() >= 90` (boundary, equivalent), `find(disp) < find(..)` (positions never equal), `if n > 0` in
`trace_flush` (only the stderr line), `if forward_requested(..)` in `load` (needs the process environment; covered by the scene runs: the count line appears
only with `MC_GL_FORWARD=1`), `fs::write(gl_bindings.rs)` deleted (survives only in a warm target dir where the previous file is still there; a cold build
fails: the first run reported COMPILE-ERROR).
**Alternatives.** A trait object per call site: rejected (D1, 1938 sites). A `static mut` function-pointer table: no gain over `OnceLock`
(the cost is the indirect call), and the trait gives the backend type checking. Registering from the client's `main`: not needed, `load` is
the one place every context goes through; VK5 registers the real backend before `load`, or instead of it.
**Not covered.** Vulkan itself (VK5+); the `*_len` tables for a backend (VK6).
