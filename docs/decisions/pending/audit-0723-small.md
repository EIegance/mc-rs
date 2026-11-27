# AUDIT-0723-SMALL (packages P2 COLBOUNDS, P3 RAGSEED)

Source: `docs/decisions/pending/audit-0723-new-code.md` (findings F6, F7, branch worktree-agent-ac1db6acc31b12666).

## P2 COLBOUNDS (F6)
- `codec::decode` now rejects a column plane with any `top > 32 << key.level()` (`BadColumns`).
- `mesh_columns` clamps heights to the section (`h.min(full)`) inside `q`, so a plane from a neighbour or the
  server (not from `decode`) cannot push a quad past 512 units into the face bits. Clamping happens in `q`, so there is no extra copy on the meshing path.
- Added `ColumnPlane::max_top()` (helper for the codec check).
- No format version bump: a correct build never writes such a plane; a damaged one becomes `BadColumns` and re-meshes.

## P3 RAGSEED (F7)
- Path deviation: the brief named `crates/client ragdoll_channel.rs`, which does not exist. The real file is `crates/mc-net/src/ragdoll_channel.rs` (the audit names it too); that is what changed.
- A 90-byte collapse whose seed fails the range check (NaN, speed >= 8, angle >= 7) now decodes as `Up::Collapse`. Wrong length and wrong version stay `None`. The server collapses with its own speed.
