## D-pending: entity path after N2/N3 (EP): what is left, cheaper state switches, no reordering

**What.** Profiled what entity drawing still costs in the Vulkan emulator (`MC_EMU_PROFILE`, the `perf-probe` sampler) and made the
generic switch path cheaper, all byte-identical by construction:
- `glEnable` / `glDisable` of a capability already in that state (not `GL_COLOR_MATERIAL`, which copies the colour each time), the same
  `glBlendFunc` / `glDepthFunc` / `glAlphaFunc` (clamped reference) / `glDepthMask`, and `glActiveTexture` keep the emulator's epoch
  (`Emu::call_set`, `Inner::enable_is_noop`); inside a display list every command still counts. Test `setting_what_is_set_already_...`.
- `FrameState::bind_uniform` keeps the block before the last one: parts / shadow / name tag alternation re-binds it instead of writing a copy.
- The last instance and uniform descriptor sets are kept; `ubo_sets` / `inst_sets` are `FxMap`; an instance is one 128-byte copy; merged
  quads expand without allocating the index vector.
- Profile: tags `shadows` and `name_tags`, the number of part-state builds per frame. Rust-only bench scene `ep_shadows` (64 mobs, 32 items
  in shadow range, `golden=occl_open`).
**Why / what was learnt.** occl_open (500 mobs): 3242 of 3248 entity draws are already instanced parts; the cost is per part (~150 ns:
instance, normal matrix, batch) and per state switch (~1.5-2.5 us: Prep / uniform build, binds). Shadows, spider eyes, name tags and sign
text each end a batch because their state differs; merging them would reorder blended draws (a later translucent fragment over a shadow,
8-bit rounding of additive eyes, a board between a sign's text and its board): not byte-identical, not done.
**Alternatives tried and dropped (measured).** Indirect draws by default for batches of 4+ runs: emulator recording 0.28 -> 0.17 ms/frame,
frame CPU unchanged (occl_open 7 interleaved rounds: direct 1.524, indirect 1.511, base 1.531 ms) -> kept off. A cache of the normal
matrix by the 3x3 bits: 56 % hits but 23 ns per lookup vs 12 ns to compute (micro-bench) -> removed.
**Evidence.** Look gate (PC RTX 4060 Ti, main build vs this, Vulkan defaults, PNG bytes): 115 / 116 entity / GUI / block-entity / view
scenes identical; `book_gui_tip` differs by itself (time-driven glint, as in N2). Frame CPU ms (MC_FRAME_LOG, 5 interleaved rounds, idle
PC, GL / main / this): occl_open 1.226 / 1.825 / 1.808; n1_mobs 1.059 / 1.535 / 1.418; ep_shadows 0.711 / 0.879 / 0.942; sign_rows_a
0.595 / 0.738 / 0.731 -> within run-to-run noise (+-0.06). Tests (aws, lavapipe): render-vk + render-gl + client + launcher (vulkan) 1454
passed. clippy OK.
**Open.** The remaining gap to GL (~0.5 ms for 500 mobs) is the emulator doing its work on the main thread under one mutex: recording on a
worker thread (the main thread only queues the GL calls; calls with results synchronise) is the lever left. N4 has no share of its own
(block entities are N1 parts and N2 glyphs). `NOT_PORTED`: none.
