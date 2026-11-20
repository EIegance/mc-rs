# lod-cache-fix: choices not in the audit (lod-cache-audit-1120.md)

- H1: `too_coarse` judges by `base focal x min(frame factor, plan factor)` everywhere on screen, not only inside the plan's view cone (the renderer has no cone, only
  the plan's factor in `Selection::plan_factor`, sent through the free lane `sel.w`). A base leaf outside the cone that comes into view while the head turns under
  a zoom is hidden until the next plan (<= 0.5 s), as it was before this fix with the frame's factor; sending the cone's direction is the follow-up if it shows.
- M1: the slack is one constant `COARSE_SLACK` = 32 blocks (2 x REPLAN_BLOCKS), on the distance and on the cover gap, Rust and WGSL.
- M2: `duplicate` and `restore` delete `mcrs-world-id.txt` and `lod/uid.txt` after copying (not a skip list: `copy_tree` skips by bare name anywhere in the tree).
  Backups still hold the files; the restore removes them. Not changed: profile import / profile clone (`profiles.rs`), which copy a server folder from outside.
- M3: the lock is `<cache folder>/lock` (`File::try_lock`), taken by `LodIngest::open*` and held by the store's `Core`. A locked folder: the open retries for 2 s (the
  previous ingest of the same process may still be closing), then takes `<root>-2`, `-3`, `-4` (persistent, reused by the next second client), else the open fails
  as before ("could not be opened", no LOD for the session). The launcher's Delete refuses a locked folder ("in use by a running game"); Delete all and the prune skip it.
- L5: `coverage` says Partial for any column with a seed row of another stamp (also with a pure seed bottom row); `put_node` removes such rows without `prune`.
- L6: the opening thread stores the world64 of its wire; the build closure puts it in `keyed_lineage`.
- L7: without a writable `lod-world-id.txt` the id is an FNV hash of the canonical save path and the seed (no file times: a save rewrites level.dat).
