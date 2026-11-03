## D-pending: VK-L2 - client relight off the main thread: not built (the cost is paid only by a default-off fallback)

**Measured** (Azure VM, release, seed-3 terrain, 169 chunks in row order through `chunks::apply_chunk`, 3 rounds, stable to 1 %;
bench `client_light::cost_bench::vk_l2_cost`, run with `MC_VKL2_BENCH=1`; it panics on purpose to print the numbers, and does nothing without the variable):
- `client_relight` OFF (the default): 0.062 ms a chunk for everything `apply_chunk` does (decode + `update_chunk` + the hook, which returns at once). The hook costs nothing.
- `client_relight` ON: 1.13 ms a chunk, so about 1.07 ms of overlay light per arriving chunk. Rehooking an already filled world (all neighbours loaded, the dearest case): 2.91 ms.
- The 3.6 ms in `vk-l-relight.md` included the packet decode, which HZ-1/2/4 moved off the frame; the light alone is about 1.1 ms (2.9 ms worst), still above 0.5 ms.

**Why it was not moved to a worker.** `client_relight` is a registry row with `off` as default, `Shown::FileOnly` (no checkbox since P7-14), kept only as a fallback for
servers without `server-relight` (QUEUE P7-14: the server relight replaces it). A player on the defaults pays 0 ms, so the "slowing down when loading new areas" in
playtests does not come from this path; with the option off the main-thread chunk cost is 0.06 ms a chunk plus the mesh notification (`chunk_notify`) and the meshing.
A worker version (per-column generation counters, meshes held until their light is final, byte-identical test against the main-thread path) is a sizeable change
to code that nobody runs by default, and a new default-on row would change nothing while `client_relight` itself stays off. If the user wants the overlay as a default
feature, redo this item then; the worker design: copy the 3x3 `LightChunk` window (as `mesh_ahead` already does with `LightMap::window`), run `chunk_loaded` on the copy,
merge by `rev` at the end of the frame, drop the result of a column whose `rev` moved (an edit won), mark sections dirty only at the merge.

**Light from beyond the loaded edge**: not done and not natural here (the overlay knows only loaded chunks; light from an unloaded chunk would need the server's light
or the generator). Unchanged: the outer 15 blocks are dimmer until the neighbour arrives and then the light flows in (`client_light.rs` header).

**Open**: where the real load-in hitch comes from with defaults (probably `chunk_notify` + mesh upload, see `chunk-insert-off-frame.md`); `tools/scripts/chunk_insert_bench.py` is the tool.
