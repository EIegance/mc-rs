## D-pending: the GL call trace (S0 / VK2): what is recorded, how it is compared, what it measured

**What.** `render-gl` feature `gl-trace` (client feature `gl-trace` forwards it). `build.rs` scans `crates/client/src` and `crates/render-gl/src`
for `gl::Name` that is a registry command (94 commands, = the inventory), writes `OUT_DIR/gl_used.txt` (always; VK4's dispatch reads it), and
with the feature writes the bindings into `mod raw` plus one wrapper per used command (same name and signature). The wrapper calls `raw`,
then, when `MC_GL_TRACE=<file>` is set (else one relaxed atomic load), records `(id, words)` through `src/trace.rs`. The registry walk, the scan
and `sig()` (name, params, kinds) are separate functions, so VK4's `GlApi` emitter is one more `emit_*`. Default build: `gl_bindings.rs` is
byte-identical (sha256 equal to main's), no feature = no trace code. A used pointer command without a `ptr_entry` fails the build.
Frame marks: `render_gl::trace_frame()` after `swap_buffers`; `trace_flush()` after the screenshot read-back (the exit paths do not run drops).
**Recorded.** Scalars as bits; pointers as content hashes (FNV-1a: `Lightfv`, `TexGenfv`, `Fogfv`, `MultMatrixf`, `TexImage2D`/`TexSubImage2D` pixels by
format/type/UNPACK_ALIGNMENT), never as addresses; out-values after the call (`Get*`, `Gen*`, `IsEnabled`, `ReadPixels` pixel hash, `GetString` hash);
`*Pointer` + `Enable/DisableClientState` + `ClientActiveTexture` are tracked and `DrawArrays` appends (slot, hash of the drawn bytes of every enabled array).
Name lists (`DeleteTextures`, `CallLists`) are raw words; `gltrace.py` renumbers GL names by first appearance. GPU-timer results and `GetTexImage` data
are not recorded (times / debug dump). Unknown `GetFloatv` pnames count 1 word (table `get_len`): extend it when a new multi-value pname appears.
**Compare** (`gltrace.py diff`; `--strict` = frame for frame, lists by name). The determinism run (same build twice) showed the *frames* equal but not
their number or the terrain progress, so by default: (1) consecutive identical frames count once (scenes wait for wall-clock ticks); (2) display lists are
named by the hash of their content, compile spans and `GenLists/DeleteLists` are cut, a `CallList(s)` is the sequence of content hashes it runs, empty or
unmade lists are no-ops (terrain meshing is on a 12 ms budget); (3) the sequences of distinct frames must be the same progression (`align`): equal frame for frame, except up to `TAIL_SLACK`=4 distinct frames in all that only the longer run has, namely runs of <= `SHORT_RUN`=6 repeats (a transitional state the wall clock skipped: `hud_hotbar` draws a 4-frame state in some runs) or frames after the other's end (it stopped earlier in the same progression: `rain`); a frame that is in both but different never matches; (3b) the screenshot read-back (`PixelStorei` + `ReadPixels` hash) is split off the last frame and compared exactly unless one run ended earlier; (4) `book_gui_tip` draws the enchantment glint on the wall clock (as vanilla; the scene file
masks it): `TexCoord*` args and the read-back hash are not compared there. Different driver (vendor/renderer/version/extensions in the header) is refused.
**Evidence** (GCP VM, Xvfb 1280x1024x24 + llvmpipe `LIBGL_ALWAYS_SOFTWARE=1`, 40 scenes): determinism: four recordings of the 40 scenes (A, B, C, and D from the final code), all six pairs `GLTRACE OK 40/40`.
Unit tests: `test_gltrace.py` 56 passed, `cargo test -p render-gl --features gl-trace` 24 passed; mutants of trace.rs (`tests/mutants/vk2.py`, 40): 30 killed, 3 do not compile, 7 survive: `init()` (needs GL + env, covered by the runs), `Tracer::new` id/capacity, `w <= 0` (equivalent). Sensitivity: `font.rs:266` Color4f g*0.99 -> FAILED naming `Color4f` frame 0 call 70; `gui.rs draw_texture` v+1 -> FAILED (DrawArrays hash) 3 of 4 scenes
(the 4th does not draw it); `gui.rs fill` Color4f and `game.rs:2279` are not executed by the default scenes (not detected, correctly). Traces are ~1-7 MB/scene (0.0-0.4 MB gz).
**Measured** (`gltrace.py stats`, 40 scenes, calls per frame, mean / screenshot frame / max): hud_hotbar 916/1062/13304; plains 992/2028/65744; forest
935/2086/71138 (peak = a frame that compiles many section lists); ents_hostile 1889/3543/19058; ents_names 2188/4516/18855; ench_gui_15 2246/3327/15972;
inv_creative_tab 2490/3765/16707; sign_edit 3758/9708/22992; occl_zoo 2706/7950/30747; occl_open 8067/31501/47778. Mean over the scenes' screenshot frame: 3470 calls;
top: Enable/DisableClientState 515 each, Translatef 267, Color4f 167, CallList 154, Vertex/Texcoord/Normal/ColorPointer + DrawArrays ~130 each, Rotatef 122 (these are the
inventory's "per frame" estimates, replaced: the 100-mob 10-15 k and the F3 30 k estimates were not exercised by a scene).
**VM setup** (GCP, done once, sudo): `apt install xvfb libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libxinerama1 libxcb-xkb1 libgl1`; the 40 scenes' goldens
(`world`, `chunks.txt`, ...) were copied PC -> VM into `~/mc-rs/oracle/golden/screens/` (no Java oracle capture on the VM). Run: `xvfb-run -a -s "-screen 0 1280x1024x24"
python3 -I tools/scripts/gltrace.py record --exe <target>/release/mc-client --out DIR` (build `-p client --features gl-trace`); traces stay at `~/mcwt/gltrace/{A,B,C}`.
**Alternatives.** Hashing only (no renaming) in Rust - rejected, names depend on the driver. Exact stream + cut compile spans (the S0 brief) - the frame *count* is the
nondeterminism, so it was not enough. **Main-vs-build diff:** the client sources are unchanged, so "main" with the trace layer is this build; later slices diff against
`~/mcwt/gltrace/A`-style baselines recorded from main. **Not covered:** radial fog (`GL_NV_fog_distance`) only on the PC's NVIDIA driver.
