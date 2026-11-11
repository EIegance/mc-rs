# E2 GPU entity pose (branch worktree-agent-a19032c66fb38441e)

Plan: `docs/extensions/perf/E2-GPU-POSE-PLAN.md`. Option `vk_gpu_pose` ("GPU Model Pose", Advanced Performance > Vulkan Optimisations, Live, needs
`emu_thread`, default ON since user decision 2026-11-10 (0 differing pixels in the 9 shot scenes)). Env `MC_GFX_VK_GPU_POSE`; bench override `MC_EMU_GPU_POSE=0|1`; check mode
`MC_GFX_VK_GPU_POSE_CHECK=1`.

Decisions made (spec silent):
- Tape literals: a push at the root track starts a new chain from a literal copy of the CPU root matrix (columns, 14 words) instead of chaining from the
  region base. Chains stay short (typ. <= 6 ops) and the written-back matrix stays the CPU's bits. Chain longer than 32 ops: evaluated on the CPU, untagged.
- Literal / tape storage is column-major (3 columns x vec3 + translation), not rows as the plan said (cheaper to write from `Mat4`).
- E2-3 (exact rows) cost nothing: `build.rs` already had the `NoContraction` post-pass for `terrain`; `entity_pose` was added to it. Check mode on the
  PC's RTX reports the real max ulp (see the report).
- Normals in f32 on every GPU (plan Q4).
- Setting sits on the Advanced page (every row there is in the same-picture list of `mc-settings` tests), though the picture is "nearly" the same.
- No `COMPAT` bump: no packet, block, item or world change.
- `--vm gcp` refused `remote.py test` (disk guard, 14.9 GB free), so tests/clippy ran on the `oracle` VM.

E2-0 (PC, RTX 4060 Ti, 1280x720, `par_near_150`, ENT-BAKE off, profile on, per frame): 1432 parts, 3959 matrix ops (9.7 % rotate-cache misses);
matrix math 0.078 ms + record build 0.049 ms (normals 0.011 ms of it) + record write 0.039 ms = 0.166 ms = ~11 % of the render thread's 1.56 ms -> GO (>= 10 %).
Chain lengths (ops after the last literal): 0:906 1:8 2:121 3:262 4:66, never above 4; MAX_CHAIN 32 is generous.
A/B (5 interleaved rounds, medians, render thread ms `off -> on`): ENT-BAKE off: 50 mobs 0.758 -> 0.769, 150 mobs 1.373 -> 1.159, 400 mobs 1.590 -> 1.504
(rt CPU 1.152 -> 1.063); ENT-BAKE on (default): 150 1.298 -> 1.255, 400 1.841 -> 1.747. GPU: `#gpu_us` unchanged (0.143 / 0.221 ms), pose pass 0.005-0.008 ms.
Check mode on the RTX (par_near_150, ents_hurt, ents_glint, ents_horses, ents_players): rows 0 ulp (bit-exact: E2-3 works), normals <= 4.8e-7, 0 unexpanded.

Open: E2-4 compact jobs (only if `inst_write_ticks` matters, see numbers); the measured win decides landing default-on.

Default flipped to ON (user 2026-11-10), stays on the Advanced page: registry, VK_GPU_POSE_DEFAULT, gfx_options tests, rust-graphics-sample.txt (now `off`), SETTINGS.md regenerated.
