# CULL-ASYNC: the occlusion proofs of `be_cheap_culling` on a worker thread

Branch worktree-agent-a377ccc1bfcfe78b8. User 2026-11-08: "whatever is the cleanest and best culling, and if it runs on the cpu it should always be off the main thread".

Decisions (nothing in the spec settled these, closest to the spec picked):

- No new setting. It is the same option (`be_cheap_culling`; the Vulkan renderer's). `MC_CULL_ASYNC=0` is the bench A/B switch (proofs on the main thread as
  before); `MC_CULL_ASYNC=wait` is the gates' mode (a question without a verdict waits for the worker, so pictures are made with every verdict and
  `MC_BE_MEMO_CHECK=1` proves each of them again on the main thread and compares).
- The GL renderer and `be_cheap_culling=off` keep the synchronous full proofs (the async path needs the kept verdicts: eye cell, window epoch, section versions).
- Mirror, not borrow: `WorldRenderer.occ` holds `Arc<FaceMasks>` now; the renderer sends the worker `(section, Arc, version)` whenever what `Source::masks`
  answers for a section (or its version) changes, plus the window rectangle (`window_chunks`) when the window epoch moves. The worker starts on the first
  frame that wants it (with a full resync) and stops when the option goes off.
- Pure verdicts: every verdict is a function of (eye cell, window epoch, box, budget, the sections it read with their versions). The main thread uses it only
  while the window epoch and those versions are still current, so a worker that is behind never gives a wrong answer, only a late one (drawn meanwhile).
- The 12 exact proofs per frame of moving mobs (`EXACT_PER_FRAME`) is the worker's budget per batch now, so the answer does not depend on question order. The
  exact verdict of a mob that moved is ready a frame late and its bits are new by then, so it only pays for mobs that stand still; moving mobs rely on the
  coarse (0.5 grid) box, which is kept across frames.
- Prefetch: the cells the eye heads into (one step along each moving axis, x and z first, at most 2 cells) are proven for the frame's objects (coarse boxes
  only), sent when the cell or the direction of travel changes. Thresholds for "moving": 0.01 block per frame on x and z, 0.04 on y (a bobbing eye is not a
  moving one). The first version also proved the diagonal cell: too much for a loaded machine, the worker fell behind.
- The frame never wakes the worker: a channel's `send` is a futex call on the frame's thread (measured 100-800 us per frame on the busy VM). The inbox is a
  mutex-guarded list the worker takes whole; the worker naps 1 ms (4 ms after 100 ms without work) between looks, so a verdict can be up to a few ms later.
- Up to 8 eye cells' tables are kept (LRU), so crossing a cell edge back and forth does not start over.
- Not done: the GL renderer's block entities (full proof every frame, `occlusion_culling`); the SOD-9 graph rule stays on the main thread (a few slot reads).
