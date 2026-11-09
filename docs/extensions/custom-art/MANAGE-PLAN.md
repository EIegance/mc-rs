# ART-MANAGE: managing uploaded art (plan, for the user to decide)

Requests: queue row 2026-11-07 ("a screen where players manage the images / audio they uploaded: usage vs limit, delete; how art
already in the world behaves when its file is deleted") and the user 2026-11-08 ("server owners manage different users' uploaded
content, likely in the Players tab of the Server Manager, what they've uploaded and their limits, and fallbacks too").
This plan covers the management half of slice A7 of `PLAN.md` (commands, Server Manager page, quotas, bans, prune). Approval mode
(`ca_approval`) stays a separate later slice. Nothing here changes vanilla behaviour; all of it sits behind `ca_enabled`.

## 1. What exists today (code as of 79edfad8e)

- **Store** (`mc-server/src/art_store.rs`): per world, `<world>/custom_art/blobs/<hh>/<sha256>.{png,ogg}` + `index.json`
  (`{"files":[row...]}`, temp + rename, owned by the server thread). Row: hash, kind/meta (painting w,h,px / disc seconds,signal),
  `uploader` (one name), `created`, `bytes`, `title`, `state` = live / pending / removed. `set_state` exists; no command calls it.
  Nothing ever deletes a blob.
- **Ownership**: the first uploader only. A second player uploading the same bytes gets `Ok` at once (dedup) and is **not**
  charged and **not** recorded, so the file is in nobody's list but the first uploader's. `easel_write` / `disc_lathe_write`
  accept any live hash of the right kind and size, not only the writer's own (a modified client could copy any art it saw).
- **Limits** (`art_net.rs` `ArtConfig`): `ca-uploads` (everyone / ops / nobody), `ca-quota-mb` 64 (bytes, both kinds together),
  `ca-rate-kbps`, `ca-max-px`, `ca-max-disc-secs` (server.properties, Restart). Constants: 100 paintings, 20 discs per player,
  painting PNG <= 1 MiB, disc <= 12 MiB. Ops have no quota at all (single player / LAN with cheats: everyone is op). No global cap,
  no per-player override, no ban list, no `/art` command.
- **Wire** (`mc-net/src/art_channel.rs`, VERSION 1, `mc_update::COMPAT` = 21): `Hello` (limits, may-upload, quota, used bytes,
  one total), `Begin`/`Chunk`/`Result` (codes Ok..Mismatch), `Want` -> `Chunk` / `Missing` / `Removed`, `WritePainting`,
  `WriteDisc`, `AddCustomPainting`, `PlayDisc`/`StopDisc`.
- **Clients fetch** on demand (`art_client.rs`): `want()` serves the **shared content-addressed cache first**
  (`<game>/cache/custom_art/`, 512 MB LRU) and asks the server only on a miss. `Missing`/`Removed` put the hash in a per-connection
  `gone` set (never asked again this session). There is no fetch timeout.
- **A missing file today**: index row without blob -> `Missing`; removed row -> `Removed`. Painting: the blank back (canvas) stays
  on the front (`custom_painting.rs`). Disc: the waiting `PlayDisc` is dropped: silence, no "Now playing" (`custom_disc.rs`). The
  item / entity NBT (`CustomArt`: Hash, Title, Author, W/H or Seconds/Signal/Look) is never touched, so nothing in the world breaks.
- **Hole**: a client that already has the file cached keeps drawing / playing it after an operator removes it (the cache answers
  first and the server is never asked). Removal must be pushed to clients (section 5).
- **Server Manager**: the Players tab (`ui_misc.rs` `players_tab`) = players online (+ Op/Whitelist/Kick/Ban buttons) and the
  four list files. Its channel to a running server is the console: `Action::Send` writes a command to the server's stdin
  (`console.rs`), then the file is re-read (`lists.rs`: the server owns the files while it runs; edited directly while stopped).
  The Manager has `png` but no audio decoder or output.

## 2. Owner side: Server Manager, Players tab

New section **Uploads** under "Players online" (or a sub-tab "Players | Uploads" if the tab gets long):
- **Players table**: every name with an upload, an override or a ban (online or not): paintings n / limit, discs n / limit, MB used /
  limit per kind, "Uploads off" mark. A meter for the whole store against the global cap. Filter box.
- **Player detail** (click a row): the uploads, newest first: thumbnail (decoded with `png`, cached egui texture) or a Play / Stop
  button for discs (lewton + cpal, both already in the lock), title, kind, size (w x h blocks / seconds), bytes, date, state,
  co-owners, **uses** (section 2b). Buttons: **Delete** (to the trash, shows the fallback), **Restore** (from the trash),
  **Show instead...** (another stored file of the same kind, and size for paintings; default: the fallback), **Purge now**.
- **Limits for this player**: "Server default" or an override per kind (count, MB, or Unlimited); **May upload** toggle (ban).
- **Server defaults and fallbacks** (same section, or the Extensions > Custom Art page): the limit rows of section 5 and the
  fallback editor of section 3. Trash: count, size, "Empty trash".
- **2b. Uses** (lazy, never on open): "Find uses" runs a scan of the saved world: every region file of every dimension, `players/*.dat`
  and `level.dat`, walked as NBT for any `CustomArt.Hash` (custom painting entities, items in chests, inventories, ender chests,
  item frames, dropped items, jukeboxes). Result `custom_art/uses.json`: per hash, entity count + item count + the first 5
  positions, with the scan time. Running server: `art scan` saves first (as `save-all`) and scans on a worker thread (a chunk being
  rewritten at that moment is counted "unreadable", so the count is approximate and says so). Stopped: `mc_serve --art-scan
  <world>` (as `--upgrade-world`). Loaded custom paintings are counted live and cheaply in addition.
- **How it talks to the server**: as the lists do. Running: console commands (`art remove|restore|purge|instead|limit|ban|unban|
  fallback|reload|scan ...`); the server writes its files atomically and prints `[art] saved`; the Manager re-reads `index.json`,
  `players.json`, `uses.json`. Stopped: the Manager edits those files itself (same format, temp + rename) and the server reads them
  at start. A server started outside the Manager while it edits is not guarded (as the lists today).

## 3. Fallbacks (set by the owner, sent to clients in `Hello`)

| Case | Painting | Disc |
|---|---|---|
| Deleted / missing (server says `Removed`/`Missing`) | **Blank canvas** (today) / placeholder texture (canvas + a small "?" mark) / a vanilla motive of the same size (picked by hash; sizes vanilla lacks, 3x1 1x3 3x2 3x3, fall back to the canvas) / an owner image (one stored PNG, cropped to the painting's aspect, nearest) | **Silence that keeps the name** ("Now playing: <title>", comparator and eject unchanged) / a chosen vanilla record (cut at the disc's seconds) / an owner sound (one stored Ogg, cut at the disc's seconds) |
| Cannot fetch (no complete file after `ca-fetch-timeout`, or `Damaged`) | the same fallback; the real picture replaces it the moment it arrives; a retry after 60 s | the same fallback; the real disc joins mid-song when it arrives (as today) |
| Loading (before the timeout) | blank canvas (today) | "Now playing" at once, music when ready |

- Per file, "Show instead" overrides the fallback (sent with the removal).
- Transparent (Clear) paintings use the same fallback, so a removed one stays findable on the wall.
- **No world change ever**: entities and items keep their hash; delete flips the index state; Restore (or putting the blob back)
  sends `Restored` and every client fetches it again. Fully reversible until the trash is purged; after a purge the art stays on its
  fallback forever (re-uploading the same file brings it back, content addressed).
- The fallback image / sound are stored blobs owned by `#server` (no player quota), chosen in the Manager (image: PNG; sound: an
  `.ogg` file, checked with the server's validator, since the Manager has no encoder).

## 4. Player side in game

- **My Art** screen: vanilla look (dirt background list like the server list, vanilla buttons, `generic_54` style only where a
  panel is needed). Two bars: "Paintings 12 / 100 - 3.1 / 32 MB", "Discs 2 / 20 - 9.8 / 128 MB". A list: thumbnail (from the
  cache) or a play button, title, size, date, "Shared" if co-owned. **Delete** with a confirm screen in vanilla wording ("Delete
  'Sunset'? Paintings of it in the world will show a blank canvas."), plus the use count when a scan exists.
- Opened from a "My Art" button on the Easel and Disc Lathe screens (they also list these files to paint / write again, the "My
  art" reuse planned in A4) and by `/art mine`. Single player works the same (the integrated server).
- A player's delete = removes them from the owners; the file goes to the trash only when no owner is left (others' paintings of
  the same bytes keep working).

## 5. Data, protocol, settings, migration

- **index.json v2**: `"version": 2`; a row gains `owners` (list; `uploader` still written as the first owner so older builds still
  read the file), `removed_at`, `removed_by`, `instead`. New files: `custom_art/players.json` (per name, case-insensitive:
  overrides per kind, `uploads_off`, note), `custom_art/fallbacks.json` (painting mode + hash, disc mode + record / hash),
  `custom_art/uses.json` (scan output), `custom_art/trash/<hh>/` (blobs moved there on delete; purged after `ca-trash-days`).
  Migration on open: v1 rows -> owners = [uploader]; written back only on the next change.
- **Wire, `MCRS|Art` VERSION 2, COMPAT 21 -> next free** (a v1 client gets no v2 messages; our own builds only):
  - `Hello` v2: per kind count + MB limit and usage, the painting / disc fallback (mode, hash or record id), the fetch timeout.
  - S->C `Revoked { list of (hash, instead?) }`: at join (the removed set, paged, 32 bytes a hash) and broadcast on each removal.
    The client drops the cache file and texture, stops a playing disc and shows the fallback / the instead file.
  - S->C `Restored(hash)`: forget `gone`, want it again.
  - C->S `ListMine` -> S->C `MyList { usage, limits, rows: hash, kind, meta, title, bytes, created, shared, uses? }` (paged).
  - C->S `DeleteMine(hash)` -> `Result`. New code `ServerFull` (10): the global cap is reached.
  - `WritePainting` / `WriteDisc` require the writer to be an owner (or op).
- **Settings rows** (`mc-settings`, page CustomArtServer; server.properties; applied by `art reload`, which the Manager sends
  after saving, so no restart): `ca-max-paintings` 100, `ca-paintings-mb` 32, `ca-max-discs` 20, `ca-discs-mb` 128 (replace
  `ca-quota-mb`: an explicit old value is copied into both MB keys), `ca-total-mb` 2048 (global cap), `ca-ops-unlimited` on,
  `ca-trash-days` 30, `ca-fetch-timeout` 20 s, `ca-fallback-painting` canvas, `ca-fallback-disc` silent. Each also gets its
  single-player switch where it applies (SP: everyone op, so limits only matter with `ca-ops-unlimited` off).

## 6. Slices (builder agents, `preland --quick`)

| Id | Content | Size |
|---|---|---|
| M1 | Store v2: owners (co-owner on dedup upload, charged), per-kind limits, `players.json` overrides + upload ban, global cap, trash + purge, migration; settings rows; `art` console commands + `[art] saved`; `art reload` | M |
| M2 | Protocol v2 + client: `Hello` v2, `Revoked` / `Restored`, cache drop, painting and disc fallbacks (all modes), fetch timeout + retry, owner check on write; COMPAT bump | M-L |
| M3 | In-game My Art screen: `ListMine` / `MyList` / `DeleteMine`, usage bars, delete confirm, Easel / Lathe button, `/art mine` | M |
| M4 | Server Manager Uploads section: players table, detail with thumbnails and audio, delete / restore / instead / purge, limits and ban editor, fallback editor, store meter; running = commands, stopped = files | L |
| M5 | Uses scan: `art scan`, `mc_serve --art-scan`, `uses.json`, shown in M3 and M4; "Prune unreferenced" built on it | S-M |

Order: M1 -> M2 -> (M3, M4 in parallel) -> M5.
Tests: store unit tests (co-owners, per-kind quota, override, ban, cap, trash restore / purge, v1 -> v2 migration, an old build
reading a v2 index); encode / decode / truncate every new message; client: revoke drops the cache and shows each fallback mode,
restore re-fetches, timeout -> fallback -> real art; live (`mc-server/tests/`, 127.0.0.1): A uploads, B sees it, op `art remove`
-> B and A get the fallback, `art restore` -> back, A's `DeleteMine` of a co-owned file keeps it live for B; scan finds a
painting entity, an item in a chest and one in a player file; Manager: file edits while stopped round-trip with the server.

## 7. Decisions

**Decided (user 2026-11-08: "Yes, all ten"): option (a) of every item below.** Build M1 -> M5 with these.

The options as they were put to the user (recommendation first):

1. **Limits per player**: (a) paintings 100 / 32 MB, discs 20 / 128 MB, global cap 2 GB, ops unlimited (rec.); (b) keep today's
   64 MB for both kinds together; (c) other numbers.
2. **Painting fallback default**: (a) blank canvas, as today (rec.); (b) placeholder canvas with a "?" mark; (c) a vanilla motive
   of the same size; (d) an owner image (set in the Manager).
3. **Disc fallback default**: (a) silence that keeps the name and "Now playing" (rec.); (b) a vanilla record (which?); (c) an owner
   sound.
4. **Delete while used**: (a) always allowed, the art shows the fallback, the confirm shows the use count when known (rec.); (b)
   refused while a scan finds a use; (c) players may not delete used files, only owners.
5. **What delete does**: (a) to the trash, restorable by the owner for 30 days, then purged (rec.); (b) purged at once.
6. **Same file uploaded by two players**: (a) both co-own it and both are charged; it stays until the last owner deletes it (rec.);
   (b) the first uploader owns it alone (today).
7. **Removed art on clients that cached it**: (a) the server pushes the removal; the client deletes its cached copy (rec.);
   (b) hide it on this server only, keep the cached file.
8. **Who sees others' uploads**: (a) players see only their own; ops use the Manager and `/art list` (rec.); (b) every player can
   browse everyone's uploads on the server (a gallery).
9. **Where the player screen opens**: (a) a "My Art" button on the Easel / Disc Lathe + `/art mine` (rec.); (b) also a pause-menu
   button.
10. **Fetch timeout**: (a) 20 s, then the fallback until it arrives (rec.); (b) never time out (blank while loading, as today).
