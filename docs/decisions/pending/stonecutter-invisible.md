# STONECUTTER-INVISIBLE (builder, 2026-11-06)

User: the stonecutter is sometimes invisible until a block update; not seen with the other new blocks.

## Cause
The stonecutter (id 200) is the one backport id that 1.6.4's loader erases (`Chunk` / `Section::validate_block_counters` erases ids without a block, and
id 200 lies inside the range the oracle probes feed it), so `bp_ext::blocks::survives_load(200)` keeps it only while the process-wide switch
`KEEP_ON_LOAD` is on. The client decodes every chunk packet with that same loader (`recount_blocks`), and the switch is set by the server's `MCRS|Ext`
announcement, which the server sends only after the client's `REGISTER`: the first chunks of a join (the spawn area) arrive before it. A client process
that had not played a world with backports on before (the switch lingers across games) erased the stonecutters of those chunks: the block was not drawn
and not solid, and a block update from the server put it back. Depends on timing and on what was played before: "sometimes". The ids 201.. are always
kept, so the other new blocks were not hit.
Not the cause (tested): the mesher draws every non-vanilla id (200..205, 232, 233) where it is exposed, at chunk / section corners, with neighbour chunks
loaded or not, with the backports on or off, and meshes the same whatever order the chunks arrive in (`render_world::tests`).

## Fix
- `Section::recount_blocks_from_server`: a section a server sent keeps every id the game has a block for, whatever the switch says (the server already
  decided what exists). The client's chunk decode (`net_client/chunks.rs`) and the band sections of proto2 use it. The loader of the server and of region
  files is unchanged (the switch and the world's stamp still decide there, oracle probes unaffected).
- The mesher's switches (`bp_ext::render`, set by the announcement) have a generation counter; the client meshes every section again when it changes
  (`reload_renderers`): sections meshed before the announcement were meshed with no backport on (stained glass CTM, the pane post, the floor buttons stayed
  as drawn until a block update: the same class).
- The far-terrain tables (`lod_tables`) and the mesh cost model asked the vanilla render table only: they ask `backport_blocks::render` now (a stonecutter
  was nothing in the distant LOD).

## Open
- `COMPAT` not bumped: no new id, packet or format; an older client keeps the bug until it updates.
- A world that is loaded by an integrated server with every backport off and no stamp still loses stonecutters on the server (1.6.4's loader; unchanged).
