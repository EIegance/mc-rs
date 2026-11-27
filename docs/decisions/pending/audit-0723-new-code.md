# AUDIT-0723: correctness of the code new in build 0.7.23 (crash / hang / leak / data loss / wrong draw)

Scope: `git diff 9c119d78 83a028f8e -- crates/` limited to LOD F1-F3 + PT22 KEEP (mc-lod colplane/colmesh/codec/mip/mesh/section/store, client
lod_render/lod_mesh_cache/lod_order/lod_draw/lod_client, lod.wgsl colq path, render-vk look.rs, mc-core lod_seed columns + overworld lod_tiles),
PT22-RAG (mc-net ragdoll_channel, mc-server ragdoll mod/phys, client limp.rs), PT22-HDR (client hdr/hdr_screen, render-vk hdr.rs/hdr.wgsl/frame.rs),
B1 (mc-core net_smooth) and B2 (gfx_options translucent_sort). Read-only; nothing run. No crash or hang found; the findings are disk-cache
robustness (months of play) and malformed-input wrong draws.

## Findings (most severe first)

**F1 (medium, leak) Write failure creates one empty pack file per mesh put, forever.** `client/src/lod_mesh_cache.rs:385-398`: when
`write_all` fails (disk full, a scanner or sync tool holding the file) `cur = None`; the next put sees `full`, opens `pack-<max+1>.msh` (creation of a
0-byte file still works on a full NTFS volume), the write fails again, and so on: one new file per mesh miss (hundreds a minute while moving). Each is
`packs.insert(id, 0)`: never trimmed (it adds 0 to `total`), re-opened by every later `scan`. Repro: put with a dir whose files reject writes. Fix: a
`write_failed` latch in `Inner` (no more puts this session once a write fails), remove the empty file just created, and in `scan` delete 0-length
packs. Size S.

**F2 (medium, persistent extra work) A damaged record is never replaced.** `lod_mesh_cache.rs:322-339` + `:355-360`: a payload that fails the
checksum / decode is counted `stale` but its entry stays in the index; the put that follows finds it as `same` (header sum and length match the
fresh, deterministic zstd output) and returns "the record is there" (or writes an alias to the damaged payload). That key misses and re-meshes on
every visit until its pack is trimmed. Not a wrong draw (the checksum holds). Fix: on a failed read/checksum/decode, remove that entry and every
entry of the key with the same `(pack, off)` from the index. Size S.

**F3 (low-medium, crash on low-commit systems) Every disk hit reserves 64 MB.** `lod_mesh_cache.rs:329`: `zstd::bulk::decompress(&buf, MAX_RAW)`;
zstd 0.13.3 without the `experimental` feature (client/Cargo.toml:65, `default-features = false`) has no frame bound and does
`Vec::with_capacity(capacity)`: 64 MB committed per hit and per mesh worker at once (Windows commits, Rust aborts on an allocation failure). Fix: size
from the frame header: `zstd::zstd_safe::get_frame_content_size(&buf)` (bulk::compress writes the content size), reject `None` / `> MAX_RAW`, then
decompress with that capacity. Size S.

**F4 (low, leak) A new pack per session.** `scan` never sets `cur`, so the first put of every LodView (every world join) starts
`pack-<max+1>.msh`; over months that is hundreds of small packs, each kept open in `readers` once read (no cap). Harmless on Windows, an fd-limit
risk on Linux. Fix: at the end of `scan` reopen the newest pack in append mode as `cur` when its valid length is `< PACK_MAX`; cap `readers`
(drop the oldest handle past 64). Size S.

**F5 (low, wrong draw, collision) A disk hit is matched by a 32-bit hash only.** `lod_mesh_cache.rs:299` matches `version == made_from &&
flags`; the seven `parts` the record holds are not compared, so a `made_version` collision (`lod_render.rs:1912`) draws another neighbourhood's
mesh, persistently (on disk). ~4 x 2^-32 per lookup: rare, but the fix is one condition: `&& e.parts == *parts` (parts are already passed in).
Size XS.

**F6 (low, wrong draw on malformed data) Column heights are not bounded by the section.** `mc-lod/src/colplane.rs:150-172` checks only
`top > bottom`; `codec.rs:236` does not know a height limit either. A plane from disk corruption or a server store of another build with format 8
that holds `top > 32 << level` reaches `colmesh.rs:184` `q(top) >= 1024`: `pack_up`/`pack_side` (`:72`, `:80`) only `debug_assert`, so the
high bits spill into the face and flag bits (wrong face, a skirt or cut flag) in release. Fix: `codec::decode` rejects a plane with any
`top > 32 << key.level()` (`BadColumns`), and `mesh_columns` clamps `top`/`bottom` to `full` before `q`. Size S.

**F7 (low, desync) A collapse with an out-of-range seed is dropped entirely.** `mc-net/src/ragdoll_channel.rs:89-96` returns `None` for a 90-byte
collapse whose speed is `>= 8` or an angle `>= 7` (client `limp.rs:133` sends `pos - prev`, which jumps after a teleport / respawn / pearl in the
same tick); the server logs "not understood" (`mc-server/src/ragdoll/mod.rs:188`) and nothing happens; the client has already set
`ragdoll_moves_down`. Fix: decode such a message as plain `Up::Collapse` (the server then uses its own speed through `seed_vel`), keeping `None`
only for wrong lengths/versions. Size XS.

**F8 (low, budget) Live `lod_cache_mb` change does not move the mesh share.** `lod_client.rs:866` calls `store.set_budget`; the mesh cache keeps the
budget from `open_mesh_disk` (`lod_render.rs:1891-1898`) and the store keeps the old `reserved`: lowering the setting leaves up to the old quarter
over it until the next world join. Fix: `MeshCache::set_budget(share_of(new))` + `store.reserve(..)` from the same place (trim runs under the lock). Size S.

## Checked, no finding (file:line, verdict)
| Site | What | Verdict |
|---|---|---|
| lod_mesh_cache.rs:449-494 scan_pack | header/len bounds, alias target `<= valid`, torn tail cut | ok |
| lod_mesh_cache.rs:514-531, 572-625 get_rle/decode | ns/nw checked_mul vs len, rle `> expect` early out, trailing bytes rejected | ok |
| lod_mesh_cache.rs:251-276 trim | removes index entries (aliases too) of the deleted pack, keeps `cur`; open handles: std shares DELETE | ok |
| lod_mesh_cache.rs:197-209 open | scan thread takes the lock before `open` returns; `stats()` (debug lines only) is the one frame-thread caller | ok |
| lod_render.rs:1309-1383 hand_over | `made` removed on every `versions` removal path (1228/1239/1372/1472/1592, clear 910); unchanged path re-requests | ok |
| lod_render.rs:1515-1566 deferred | entries leave when unwanted / resident / after DEFER_MAX: bounded | ok |
| colmesh.rs:196-301 | `16 >> level` only with `level <= CUT_MAX_LEVEL (4)`; rows/x < 32; w <= 32 (u distinct); SKIRT_MAX per side | ok |
| colplane.rs:185-219 normalize | step 3 `unwrap` on a non-empty range; heights u16 (32 << MAX_LEVEL 7 = 4096) | ok |
| colplane.rs:298-334 mip | child octant = `child_index`; `up()` clamps to u16 | ok |
| codec.rs:225-239 | column length split checked (Truncated), plane decode exact length | ok |
| lod_seed/columns.rs:85-110 | rows below 0 get no ground run -> empty plane -> derived from voxels (the Deep keeps its voxels); 512-high rows cut per row | ok |
| overworld.rs:798-821 lod_tiles | tile cache capped at 6; window indices within `side` for margin >= 0 | ok |
| lod.wgsl colq | bits 28-31 uses guarded (water top, cut, surf `0x70000000 == 0x40000000`, biome, leaf, AO returns 1) | ok |
| ragdoll phys.rs:606-661 | NaN -> broken, MAX_SPEED clamp, posed parts need finite `< 7` angles, `last_lv` len n | ok |
| ragdoll mod.rs seed_vel / biped_angles | non-finite -> 0, clamps; a mob head yaw past 7 rad falls back to the rest pose of that part | ok |
| hdr.rs sane / hdr.wgsl to_nits | calib dropped unless finite and > 0; `max(c, 0)` before `pow`; NaN/inf screened | ok |
| hdr_screen.rs | Drop + `removed` clear the pattern; sliders clamp; save on close | ok |
| net_smooth.rs:96-140 | lift <= 0.05 once per tick, only for a floor below the centre | ok |
| gfx_options translucent_sorted | process-wide atomic (`bp_ext::render::BITS`), same on mesher and renderer threads | ok |

## Fix packages (disjoint files; LOD-PT22-WATER owns lod.wgsl, mc-lod mip.rs, mesh.rs: none of these touch them)

**P1 `AUDIT-0723-MESHCACHE`** (builder, Sonnet). Files: `crates/client/src/lod_mesh_cache.rs`, `crates/client/src/lod_render.rs`
(`open_mesh_disk` keeps the share callable), `crates/client/src/lod_client.rs` (:866). Do F1, F2, F3, F4, F5, F8 as written above; keep the
format (no MESHER_VERSION bump needed). Tests in `lod_mesh_cache.rs` tests: (a) a dir made read-only after open (or a `cur` handle swapped
for a read-only one through a `#[cfg(test)]` hook): 50 puts leave at most one new file; (b) flip one payload byte of a stored record: `get`
misses, the next `put` writes a full record, `get` hits; (c) reopen twice with puts between: still one pack (< PACK_MAX); (d) a record with
the same version and flags but other `parts` is a miss; (e) `set_budget` smaller trims to it. `preland.py --quick`.

**P2 `AUDIT-0723-COLBOUNDS`** (builder, Haiku is enough). Files: `crates/mc-lod/src/codec.rs`, `crates/mc-lod/src/colmesh.rs`
(and `colplane.rs` for a `max_top()` helper if wanted). F6. Tests: codec: a level-3 plane with `top = 257` decodes to `BadColumns`, `top = 256`
is ok; colmesh: a section whose stored plane has `top = 4000` (built with `with_seed_columns`) meshes to quads that all `unpack` with
`face <= 5`, `top <= 512` units and `is_column`. `preland.py --quick`.

**P3 `AUDIT-0723-RAGSEED`** (builder, Haiku). File: `crates/mc-net/src/ragdoll_channel.rs` only. F7: a 90-byte collapse whose numbers fail the
range check decodes as `Up::Collapse`; wrong length / version stay `None`. Update the existing round-trip test (the NaN and the 50.0 speed cases
now expect `Some(Up::Collapse)`). `preland.py --quick`.
