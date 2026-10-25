## D-pending: EXT-SORT-2 - the click planner (`inv_sort/plan.rs`)

**What.** `plan(inv, menu, section, target, opts) -> Result<Plan, PlanError>`: window clicks (left click mode 0, hotbar
swap mode 2, double-click collect mode 6; as Packet102 carries them) that turn a section (window slot ids) into a target
layout, cursor empty at the end. Every click is applied to clones with the real `Menu::click`, so an `Ok` plan has been
simulated to the target, nothing outside the section changed, no item dropped. `Step` = slot, button, mode and the slot /
cursor contents before the click (for the executor). `PlanStats` splits the clicks into pre / merge / permute / fix-up.
`section_stacks` gives the input of `merged_multiset` / `layout` (the section plus the cursor stack).

**Where it differs from the design text (7.4 / 7.5).**
- Phase B is a permutation of the moving slots with **empty as a kind**; a cycle holding an empty slot is a set of cursor
  paths (cost = nodes), one without is a cursor cycle (nodes + 1), a cycle that touches the hotbar of the player part and
  has no chest slot is done with swaps (nodes - 1). The design joined components by shared kinds and kept hotbar
  components as they were; that is not minimal: splitting a joined hotbar component into two that both reach the hotbar
  saves a click (cur `[.,.,.,A,A,B]` -> `[.,.,A,B,.,A]`: 3 clicks joined, 2 split). The planner does steepest descent over
  source exchanges of same-kind targets (join = merge two cycles, split = one cycle into two), plus 8 seeded random
  restarts when a hotbar slot is in play.
- **Pivots:** a hotbar slot that is already right (same kind and count) can be taken into a cycle as its pivot, turning a
  cursor cycle (k + 1) into a swap cycle (k): `[A,B]` swap with an A in the hotbar costs 2, not 3. Only inside swap cycles
  (a pivot in a cursor cycle would be a no-op click); the cost function rules that out.
- The cursor pre-step fills the fullest non-full stack of its kind, repeatedly, then the first empty slot; none -> `CursorStuck`.
- Stacks over their item's limit -> `Oversized` (left clicks cannot split). A target that is not the merged multiset ->
  `TargetMismatch`. The collect (G) merge is tried for kinds with >= 3 non-full stacks and total <= max when it is cheaper
  than the left-click merge, and kept only if the simulation shows nothing outside the section was taken.

**Evidence.** `crates/mc-core/tests/inv_sort_plan.rs` (12 tests): 20 000 seeded cases (6 windows, 4 orders, random targets,
holes = locked slots, damaged / enchanted / unstackable kinds, cursor stack) replayed independently; exact cost on
permutation-only cases; BFS over left clicks + hotbar swaps: the planner's length is the minimum on **all 64 985 instances of
6 slots and 3 kinds (+ empty) in each of 9 window/slot patterns** (hotbar first / last / interleaved / none, chest-only,
chest + hotbar); the G restriction; phase C costs 3; never merged: damaged, enchanted, singles. Measured over the 20 000
cases, clicks per changed slot (merging, cursor stacks and partial stacks included): window 0 main + hotbar 1.29,
chest 27 1.42, chest 54 1.47.

**Open.** Mixed sections with a hotbar swap cycle are minimal only as far as the descent finds it (the BFS covers 6 slots).
Phase C (3 clicks) could be avoided for a partial stack sitting in a fixed slot by a merge-swap (cursor full onto the
partial), not done. The executor (EXT-SORT-3) must treat mode 6 as optional (`use_collect: false` on a server that refuses).
