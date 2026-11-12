# Save / data-loss audit (2026-11-11, read-only, Opus)

Scope: region + chunk NBT, player data, level.dat, data/*.dat, server lists, extension stores, shutdown paths, backups, ENOSPC.
Key fact for all findings: region files live **in memory** (`MemFile`) and reach disk only as whole files on the 900-tick
autosave flush, `save-all`/`stop`, or when >256 regions are open (storage.rs:95-142, 190-227, 825-839). Vanilla writes each chunk
into its `RandomAccessFile` at once, so a killed vanilla process keeps every *unloaded* chunk; ours loses them.

## Findings (most severe first)
1. **HIGH - no signal / console-close handler on the dedicated server** (conf. high). No `ctrlc`/`SetConsoleCtrlHandler` anywhere;
   mc_serve.rs:392-483 only stops on `stop`. Vanilla saves from a shutdown hook (MinecraftServer.java:571). Ctrl+C, closing the
   console window, `systemctl stop`/SIGTERM, VM shutdown -> everything since the last autosave flush is gone, including chunks that
   were unloaded (in-memory regions), players, level.dat. Fix: `ctrlc` crate (`termination` feature) sets `stop_requested`; the loop
   saves as for `stop`; a second signal exits hard. Windows CTRL_CLOSE gives ~5 s: save players + flush regions first.
2. **HIGH (single player) - the client exits without stopping the integrated server** (conf. high). Vulkan frame errors
   `process::exit(1)` (vk_backend.rs:981, 990, 1010; device lost / TDR on weak iGPUs) and a main-thread panic exits in
   `client_panicked` (main.rs:5042-5064) without `stop_integrated()`. SP loses up to 45 s plus all unloaded-chunk edits. Fix: one
   `exit_saving(code)` helper: if the server thread is alive, `stop_integrated()` with a timeout (e.g. 20 s), then exit.
3. **HIGH/MED - session.lock is written but never enforced** (conf. high). host.rs:657/761 and world_load.rs:219 only touch it;
   only the upgrade tools/Studio read it. Two processes on one world (SP + launcher local server, a second client, a server-manager
   server on the same folder) each rewrite **whole** region files from their own memory: last writer erases the other's chunks in
   every shared region (vanilla's per-sector writes + `checkSessionLock` abort limit this). Fix: hold an OS lock (LockFileEx /
   flock, e.g. `fs4`) on session.lock for the session; refuse to open a held world with a clear message.
4. **MED - a chunk compressing to >= 1 MiB (256 sectors) is silently not saved** (region.rs:384-387; vanilla bug, kept). Tall/Deep
   chunks have up to 40 sections, and a chest wall of written books (the classic "book ban") passes 1 MiB: the region keeps the old
   copy -> silent rollback on reload, and item dupes (player file has the items, the chest gets them back). No log line. Fix (format
   changes are allowed): log it, and store oversize chunks in a side file (`c.X.Z.mcc`, flag in the sector byte) like modern MC.
5. **MED - stops/backups that do not wait for the save** (conf. high). Launcher `on_exit` sends `stop`, waits 5 s, then kills
   (launcher/main.rs:620-628). Server Manager backup sends `save-off`+`save-all`, sleeps a fixed 4 s, then zips
   (server-manager/main.rs:425-431). A save rewrites + fsyncs every touched region file (tens of MB with tall chunks), which can take
   longer: killed mid-save (level.dat/players vs chunks inconsistent) or a backup of a half-saved world. Fix: wait for process exit
   up to 60-90 s (as server-manager's `stop_blocking`), and have the backup wait for the "Saved the world" line / an admin-socket ack.
6. **MED - player file: delete, then rename** (lib.rs:1126-1131). If the rename fails (AV/indexer holding the .tmp on Windows) or
   the process dies in between, `NAME.dat` is gone; the next login starts empty and its save overwrites the .tmp: inventory lost.
   Failures are not even logged. `std::fs::rename` already replaces on Windows: drop the `remove_file`, log errors, fsync. Also a
   player file that fails to decode (lib.rs:1840) gives a fresh player whose next save overwrites it: rename it to `.corrupt` first.
7. **MED - small critical files written in place** (`std::fs::write` truncates first; ENOSPC/crash -> empty or partial file):
   ops/white-list/bans (commands/admin.rs:329, 384: bans vanish, white-list empties), server.properties (properties.rs:391: next start
   falls back to `level-name=world` and generates a NEW world), `data/idcounts.dat` (world/maps.rs:321: counter resets -> new maps
   overwrite map_0..), client world rename of level.dat (client/worlds.rs:99), options.txt (client/options.rs:494), session.lock.
   Fix: one shared `atomic_write(path, bytes)` (tmp + write + sync_all + rename, + parent-dir fsync on Unix) - storage.rs:169 is it.
8. **MED/LOW - corrupt data is replaced silently** (conf. high). A chunk whose stream/decompression fails reads as absent
   (storage.rs:463-464 `.ok()`, region chunk_stream `None`) -> regenerated and saved over the old bytes, no log. A damaged region file
   (storage.rs:111-118) is never overwritten (good) but every chunk in it is regenerated and never saved: builds there vanish on unload
   with one eprintln per write (157-159). Fix: log; copy the damaged file to `region/corrupt/` once, then salvage readable chunks into
   a fresh region file.
9. **LOW/MED - one panic aborts the whole crash-time save** (host.rs:795-801 wraps all of `write_world`, host.rs:833-868). A failed
   File IO Thread panics again in `check_io` (storage.rs:409, 628), and `expect`s in chunk encode do too: the Nether/End, villages,
   maps, structures and level.dat are then skipped. Fix: `catch_unwind` per step / per dimension.
10. **LOW/MED - ENOSPC on region flush**: correct (tmp removed, old file kept, region stays dirty, retried; storage.rs:169-226), but
   it needs free space for the whole region file (vanilla: the sectors), dirty regions stay pinned in memory, and with >=256 open each
   new region retries writing all of them (storage.rs:98-99, 126-142): IO storm + memory growth, only stderr says so. Fix: back off,
   warn ops in chat ("disk full - world not saved"), check free space before a flush.
11. **LOW - durability on power loss / VM reset**: no parent-dir fsync after any rename (storage.rs:179); level.dat, player, villages,
   scoreboard, maps, structures, art index are renamed without `sync_all` (host.rs:880-891, 909-996; art_store.rs:456). On ext4 the
   player save's delete-first defeats auto_da_alloc -> zero-length NAME.dat is possible. Same fix as 7.
12. **LOW - Server Manager backups/restore** (server-manager/worlds.rs): backup name has 1 s resolution, `File::create` truncates a
   same-name zip and a failure then deletes it (84-91); no read-back verify (unlike worldgen_upgrade.rs:206-277); a failed restore
   deletes the partial copy but leaves the original renamed `.before-restore-*` (156-180), so the next start makes a fresh world. Fix:
   `-n` suffix, write `.tmp` + rename, verify, rename the original back on failure.
13. **LOW - vanilla-kept**: `save_structures` clears dirty before the write succeeds (host.rs:975, 994); `std::fs::copy` to
   level.dat_old can leave it truncated on ENOSPC (host.rs:885); `level.dat_new` partial left behind (harmless).
14. **LOW - offline names**: players/NAME.dat is case-sensitive on Linux (lib.rs:1127, 1826) and keyed by name, so a renamed or
   re-cased account starts empty (data orphaned, not deleted). SP owner is safe (level.dat `Player`). Fix: case-insensitive lookup
   fallback; an op command to move a player file.

## Handled well
- Region flush: tmp + write_all + sync_all + rename, old file kept on any error, failed regions stay dirty (storage.rs:144-226), tested.
- An unreadable (not missing) region file stops the server instead of becoming an empty region (storage.rs:89-110).
- Async IO: reads see queued chunks, flush only after the queue drains, generation-checked dirty set, disk mutex vs close (storage.rs).
- Chunk format: newer `MCRS.Format` refused, not truncated (chunk.rs:1884-1890); unparsed band blobs kept verbatim (chunk.rs:1217).
  A chunk that fails to load panics (crash + save) rather than being regenerated over.
- level.dat never missing mid-save (host.rs:875-891); loaders fall back to level.dat_old (level.rs:194-212, world_load.rs:286).
- Panic in the tick: crash report, then players + worlds saved (host.rs:785-805; integrated.rs:832-858).
- Art store: blobs fsync + rename, index refuses a newer version and never overwrites a bad index (art_store.rs:198-243).
  inv_sort and mc-settings write tmp + rename; inv_sort never writes back a newer format.
- Worldgen upgrade/enable: byte-verified zip backup with unique name, rollback of `worldgen/` on failure (worldgen_upgrade.rs).
- LOD store: append-only log, torn tail cut, pure cache (mc-lod/src/store.rs:1-9). Server Manager waits 90 s / 60 s before kill.
