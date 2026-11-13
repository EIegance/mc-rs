# Memory-growth audit (client + server, long sessions) - 2026-11-11

Read-only bug-class audit at df9e93ada: caches with no eviction, id-keyed maps never pruned, per-player state kept after a disconnect.
Nothing was run (no cargo, no VM). Rates are estimates. The findings are ranked by likely impact in regular play.

## Findings

1. **GL textures leaked on replace (HIGH, confidence high).** `render_gl::Texture` (render-gl/src/lib.rs:549) has no `Drop`; only
   `delete()` frees it (main.rs:808 drains the map with explicit deletes, so the handling is manual). Two sites drop the handle
   without deleting it:
   - container_screens/easel.rs:223 `ctx.textures.remove(&old)`: every Easel preview render. The crop drag and the zoom re-render
     in a loop (custom_painting.rs:326 `view_changed`, "a drag fires this every frame"). A 4x4 painting at 64 px is a 256x256 RGBA
     texture, 256 KB of VRAM per render, so a 10 s drag at about 30 renders/s leaks about 75 MB.
   - main.rs:507 `set_remote_skin`: 8 KB per skin update from another player.
   Fix: `if let Some(t) = ctx.textures.remove(&k) { t.delete() }` at both sites; consider a `Drop` (or a `#[must_use]`) on `Texture`.
2. **Custom-art and content textures never evicted (MED, confidence high; rate medium).** main.rs:533-562 caches `ca:<hash>`,
   `ca:fb/i/<tag>/..` and `content:<key>` GL textures in `Ctx.textures`. They are freed only by a resource reload (main.rs:808), not by
   `custom_painting::new_connection` (custom_painting.rs:770), which clears only the CPU side. `PICTURES.by_hash`
   (custom_painting.rs:478) also keeps a decoded `GlImage` for every picture seen during the connection, with no LRU. Each
   distinct painting costs up to 256 KB of RAM plus 256 KB of VRAM. A gallery server with 500 pictures, or several servers in one
   client run, comes to hundreds of MB. Fix: delete the `ca:`/`content:` textures on a new connection; evict the ones not bound for
   N minutes; drop the CPU image after the upload (rebuild it from the disk cache on demand).
3. **`RenderWorld::sec_ver` never pruned within a dimension (MED, confidence medium).** render_world.rs:749. It gains an entry
   whenever a section's layer-0 list comes or goes (1163, 1399), and a section unload goes through `replace(key, None)`, which adds
   one too. It is cleared only in `clear_world` (1049, a dimension change). The worker's mirror `ver` (cull_async.rs:670, insert
   855, clear only 860) grows the same way. `occlusion_source_for` walks all of `sec_ver` on each activation (render_world.rs:1291),
   so CPU time grows with it. Rate: about 8-16 sections per new column; at about 10 new columns/s in flight that is about 300 k
   entries/h, roughly 10-15 MB/h per map. Fix: when a section is removed and it is outside the window, remove the entry and send
   the worker a removal. `next_mask_epoch` is global and monotonic, so a returning section still gets a fresh version. First check
   that no verdict cache compares against the `unwrap_or(0)` default.
4. **LOD store keeps every touched region loaded (MED, confidence medium).** mc-lod/src/store.rs:51/139/157. A region opened
   once stays in `regions` (its full per-section `HashMap` index plus an open `File`) until the byte budget evicts it or a
   compaction rewrites it. Nothing unloads regions far from the players. The server budget is 4 GiB
   (mc-server/src/lod_service.rs:57), which means an index resident for up to 4 GiB of sections (about 40 B/entry, roughly
   50-150 MB) and thousands of handles. The client is bounded by its own `cache_mb` (lod_client.rs:325). Fix: close regions
   untouched for N minutes (keep their `FileInfo`) and cap the number of open regions (for example 256).
5. **Remote skins: a hard cap that never resets (LOW-MED, confidence high).** skins.rs:127/149. `RemoteSkins` is created once
   (main.rs:4850) and is never cleared on a reconnect. After 256 distinct names in one client run, every new player's shared skin is
   silently refused. Memory stays bounded (about 2 MB plus 256 textures). Fix: clear it (and delete the textures) on a new
   connection; use LRU instead of refusing.
6. **`LodView::answered` never pruned (LOW, confidence medium-high).** lod_render.rs:152, insert 203. It is not even reset by
   `clear()` (283-305), so it holds every node the server ever answered for the view's lifetime (lod_draw.rs:184). Stale entries
   after a `clear()` may also mark nodes as answered that were never re-sent (a possible correctness issue). Fix: clear it in
   `clear()`; keep only the wanted nodes when a plan is applied (line 449, as `landed` already does).
7. **Leaked interned names with a linear scan (LOW, confidence high).** mc-core/src/world/hazards.rs:114 calls `Box::leak` and
   scans a `Vec`. The callers are every player attack with a renamed held item (combat.rs:149), team-decorated display names
   (hazards.rs:164, 488) and custom mob names. Each distinct string leaks for the process lifetime (integrated restarts included),
   and the scan gets slower as the list grows. Minigame servers that change team prefixes grow it steadily. Fix: a `HashSet` lookup
   (as in variants.rs:34), or `Arc<str>` instead of `&'static str`.
8. **Small id-keyed maps never pruned (LOW, each well under 1 MB/day).**
   - `Net::former_eids` (mc-server/src/lib.rs:396; insert respawn.rs:128): +1 per respawn, never removed.
   - `World::player_names` (mc-core/src/world.rs:1020; tick.rs:206): +1 per player entity id (each login and respawn).
   - `achievement_records` (lib.rs:508): one entry per player name, kept after the disconnect.
   - voice `fails` (mc-voice/src/group.rs:41, 109): a connection whose group join failed is kept after it leaves.
   - horse `TRACKS` (client/src/entity_render.rs:1502): never cleared across servers, so a reused id inherits a stale animation.
   - `BEACONS` / `BEAM_SEGMENTS` (block_entity_render.rs:1194-1196): one per beacon position ever drawn.
   - `EXTRUDED` (item_sink.rs:60): its mesh handles are never released when an atlas or resource-pack change makes new keys.
   Fix: remove on disconnect / entity removal / reload as each case needs.

## Vanilla-faithful (leave as is)
- Chat sent-line history `recent` (client/src/chat.rs:126) is unbounded, like vanilla `sentMessages`.

## Checked and bounded (no action needed)
sound_mixer SFX cache (by file, cleared on reload, 742-750); records/music are decoded per play, not cached. Launcher log
(launcher/src/game.rs:449, 5000 lines). Server Manager console (20 000 lines). netio `MAX_PENDING_SEND` 2 MB per connection.
`departed` is reaped (netio.rs:241, integrated.rs:535). The packet log `sent` is only kept outside net mode (tests). Voice relay
and voice_net clean up per connection (voice_net.rs:278). far_ring `sent`/`absent` are retained by the ring (far_ring.rs:387-398).
proto2 `sent`. shared_chunks `CAP_BYTES`. removed_*/ghost rings (`REMOVED_LIMIT`/`GHOST_LIMIT`). Worldgen region/formation/beta caches
(16 k/4 k clears). art_net `partial`/`links` retain. query `clean_up`. lod_service `seen`/`done` retain. mesh_queue `state`/`ringed` retain
on unload. GL-emu descriptor sets (`free_sets`). Pose descriptor sets (keyed by ring chunks, which only grow). perf pool `discarded`.
Studio farfield (400 k cap) and profile cache (keyed by biome and term). Flight `DETAILS` (cleared on each detail frame). Debug-only
growth (`MC_FRAME_LOG` rows, `MC_EMU_SYNC_TRACE`, `MC_TRACE_SRV_AT`) is excluded.

## Suggested order
1 (two-line fix, clear user impact), then 2 and 5 together (connection-scoped texture cleanup), then 3, then 4, then 6. Items 7-8 can
go into one cleanup slice. Each fix can get a unit test of the "N inserts, then unload/disconnect, then the size is back to baseline"
kind.
