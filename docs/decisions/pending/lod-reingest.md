# lod-reingest: the idle "one chunk per tick" of a settled LOD

Cause: not a cache-key, source-swap or freshness bug. The chunks near the player (the rig's view 4 = 81 chunks) are the server's own freshly
generated ones, and their blocks keep changing for minutes: cave lava and water settling (flowing -> stationary, 16-19k cell changes in the
first 1000 ticks, ~270 in the 9th), leaf decay and vine growth. Every change is real (`block_changed` -> snapshot after EDIT_QUIET ->
`commit_l0` finds the voxels different), the rate decays towards zero (submits 1100 / 1000 ticks at the start, 210 at tick 8000-9000). Light
(170) and bands / chunk packets are negligible. Expected, documented, no change there.

Real waste found on the way: each L0 note re-meshed the section AND its six neighbours (`request_with_neighbors`), and re-uploaded them (a
neighbour's mesh version hashes the section's version): 6.8 mesh jobs and 6.8 uploads per L0 note, nearly all for neighbours whose boundary
layers did not change (the lava is deep inside the section).

Fix: `commit_l0` compares the old and the new voxels and gives each written section a reach mask (`mc_lod::mesh::neighbor_reach`: the faces a
changed voxel lies within NEIGHBOR_REACH = LEAF_DEPTH_MAX + 1 = 5 layers of; mips, removals, seed and server sections = all faces). The mask
travels with the key (`take_changed_reach` -> `LodView::note_reach`) and `request_with_neighbors` meshes only those neighbours. A property test runs the real
mesher (cut walls, occupancy apron, leaf depth, skirts) on random sections and checks that a neighbour on a face the mask excludes meshes identically.
Decision: reach 5 layers (the mesher reads at most 4 into a neighbour, +1 margin).

Numbers (FO forest rig, creative world, 9000 ticks, ticks 3000-9000, same exe otherwise, A = before, B = after):
L0 notes 2704 / 2710; mesh jobs 19398 -> 8030 (-59 %); uploads 18426 -> 7370 (-60 %); mesh worker wall 29.7 s -> 12.7 s (-57 %).
Pictures at tick 8990 equal but for animated water / decaying leaves (3894 px).
Left: ~3 mesh jobs per note (the borders really are reached sometimes; the own section's mesh often does not change: a mesh-content hash could skip those uploads).
