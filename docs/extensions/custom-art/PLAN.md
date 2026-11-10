# CUSTOM-ART: custom paintings and music discs (plan)

User roadmap, 2026-11-03: "Custom Music Discs and Paintings can be uploaded to server and managed in game using placeholder
blocks. A easel where you can create painting, picking your size, uploading your image, then downsampling filter. Then some
type of music disk rewriting block where you can upload a sound file to play (all files hosted on the server)."

Status: **A1 done** (branch worktree-agent-a7033c9057b4d8eed: ids, blocks, items, recipes, NBT, creative entries, comparator, strip, `ca_enabled`; decisions in
`docs/decisions/pending/custom-art-a1.md`). **A2 done** (branch worktree-agent-a317176f80afa430a: `MCRS|Art` channel + Hello with `ca-enabled`, server store by sha256 in the world folder, quotas, validation thread, client cache + resumable up/downloader, COMPAT 13; `docs/decisions/pending/custom-art-a2.md`). **A5 + A6 done** (branch worktree-agent-a158fa5976331bb82, user 2026-11-04 "custom discs first"; renamed **Disc Lathe** the same day): the lathe's window 14 (input: blank / custom / vanilla disc, take-only output), file picker (`rfd`), the `mc-disc-audio` pipeline (symphonia decode, sinc resample to 44.1 kHz, EBU R128 to -16 LUFS, cut at `ca-max-disc-secs` with a fade, vorbis_rs encode), upload + `WriteDisc`, `PlayDisc` / `StopDisc` with mid-song join (answer 9), download on demand, COMPAT 15; `docs/decisions/pending/custom-art-discs.md`. **A3 + A4 done** (branch worktree-agent-a5c3ea9000b3de6dc, user 2026-11-05 "now paintings"): the Easel's window 13 and screen (picture from the player's PC through `rfd`, the `mc-art-image` pipeline: crop / fit / stretch, 16 px per block box filter by default, nearest, map palette + dither, preview, title, size picker, 1 Painting + `dye_cost` dye), upload + `WritePainting`, the Custom Painting entity (`HangingKind::CustomPainting`, placed like a vanilla painting with the vanilla wall and space checks, saved, dropped with its tag, `AddCustomPainting`), the picture downloaded on demand and drawn as the front texture (`ca:<hash>`, both renderers; blank back until loaded), COMPAT 16, server key `ca-max-px`; `docs/decisions/pending/custom-art-paintings.md`. **EASEL-SHAPES done** (user 2026-11-06): sizes 3x1, 1x3, 3x3, a transparent canvas (cutout, no frame), crop pan / zoom in the preview, COMPAT 19; `docs/decisions/pending/easel-shapes.md`. A7, A8 todo. The user's answers (end of this file, 2026-11-03) override the recommended defaults assumed below.

## 1. What exists today

| Piece | Where | What we reuse |
|---|---|---|
| Paintings | `mc-core/src/entity.rs` `MOTIVES` (26 motives, up to 4x4 blocks), `HangingKind::Painting { motive }`; `world/hanging.rs` (placement picks a random motive that fits, `onValidSurface`, drops) | Hanging entity, survival check, facing, drop path |
| Painting spawn | `mc-net/src/packets.rs` `AddPainting` (25): id, x, y, z, facing, motive name | The client builds the entity size from the motive name, so custom art needs its own spawn message |
| Jukebox + records | `block_entity.rs` (`RecordItem` NBT), `world/block_use.rs`; client `game/audio.rs` (`RECORDS`, world event 1005, data = item id 2256..2267, 0 = stop) | Insert / eject, the "Now playing" overlay, the event's 64-block range |
| Sound engine | `client/src/sound.rs` (`Kind::Record` streams, lewton Ogg Vorbis decode, cpal output, linear falloff to 64), `sound_category.rs` (EXT-SND `Jukebox/Note Blocks` level) | A custom disc is a `Kind::Record` stream with gain `0.5 * sound * Jukebox * Master`, as `set_stream_gains` already does |
| Plugin channels | `mc-net/src/skin_channel.rs` (`MCRS|Skin`, raw RGBA, `REGISTER` convention, length is the validation), `ext_channel.rs`, `proto2.rs` | The new `MCRS|Art` channel follows the same convention; packet 250 data is at most 32767 bytes |
| HTTP host | `server-manager/src/build_host.rs` (port 25580, `/files/<sha256>`, Range, hex-only names, no path joins) | Optional mirror (slice A8); its "a name is only 64 hex digits" rule is the model for our blob store |
| New ids | `mc-backports/src/ids.rs`: blocks 200..=231, items 2300..=2399, window 12 | We reserve our own ranges next to them (section 3) |
| Version gate | `mc_update::COMPAT` = 10 on main | Bump to 11 with the first wire change (A2) |
| File picker | `rfd` 0.17.2 (launcher, server-manager, studio, installer) | Added to the client for the Easel / Disc Lathe |

## 2. The player's view

- **Easel** (block). Right-click opens the Easel screen: an input slot (a vanilla Painting item = the canvas, the cost), a
  size picker (width x height in blocks, 1x1 .. 4x4), "Choose image..." (native file picker; dropping a file on the game window
  works too), a crop / fit choice, the filter choices, a live preview drawn as the painting will look on a wall, a title
  field (32 characters, `§` codes stripped), and "Paint". The output slot then holds a **Custom Painting** item (NBT: art hash,
  width, height, title, author). A "My art" tab lists the player's earlier uploads to paint another copy without uploading again.
- **Custom Painting** (item). Placed like a painting, but it hangs exactly its art (no random motive); if the art does not
  fit the wall it is not placed. Breaking it drops the same item (NBT kept). Tooltip: title, author, size.
- **Disc Lathe** (block). Input slot: a Blank Disc (new item) or a Custom Disc to rewrite. "Choose sound file...", title field,
  a trim (start / end seconds), "Normalise loudness" (on), a comparator signal 1..15 (default 1), a preview play button,
  then "Write". Output: a **Custom Disc** (NBT: audio hash, title, author, seconds, signal).
- **Jukebox** with a Custom Disc: plays it with the record falloff, the Jukebox slider and "Now playing: <title>".
- Admins manage everything with `/art` commands and on a Server Manager page (section 7).

## 3. Ids and content (`mc-backports/src/ids.rs` style, a new `custom_art` module in mc-core)

| Kind | Reserved | Used |
|---|---|---|
| Blocks | 232..=239 | 232 easel (meta = facing 0-3), 233 disc lathe (meta = facing) |
| Items | 2400..=2419 | 2400 custom painting, 2401 blank disc, 2402 custom disc |
| Window types (packet 100) | 13, 14 | 13 easel, 14 disc lathe |

The mod system's per-world allocator (M5) must skip these ranges too (one line in its brief, as for the backports).
**Pitfall**: 1.6.4 writes a slot's NBT only when the item is damageable or `getShareTag()`; all three items share their tag.

Recipes (shaped, survival; question 7):
- Easel: ` S ` / `SWS` / `S S` (S stick, W any wool) -> 1.
- Disc Lathe: ` N ` / `IJI` / `PPP` (N note block, I iron ingot, J jukebox, P planks) -> 1.
- Blank Disc: ` C ` / `CFC` / ` C ` (C coal, F flint) -> 1. Rewriting a Custom Disc costs nothing more.
- Custom painting cost: one vanilla Painting item per painting, any size.

Jukebox comparator output (1.6.4: `record id + 1 - 2256`): a custom disc returns its stored signal (1..15), never the raw id.
Strip (extension off, or a world exported for vanilla): custom painting entities -> removed, a vanilla Painting item dropped;
custom discs -> record 13; easel / disc lathe -> crafting table / jukebox; blank disc -> removed.

## 4. Storage (server side, `mc-server/src/custom_art/`)

- **Content-addressed**: a blob is named by the sha256 (64 lowercase hex) of its canonical bytes; the name is the only thing
  ever taken from the network, checked as 64 hex digits, never joined as a path otherwise (the build host's rule).
- **Where**: `<world>/custom_art/blobs/<hh>/<sha256>.{png,ogg}` + `<world>/custom_art/index.json` (question 5). The world
  folder is recommended: items and entities referencing art travel with the world (backup, copy, LAN).
- **Index rows**: hash, kind (painting / disc), uploader name, created, bytes, width x height x px-per-block or seconds,
  title, state (live / pending / removed). Written atomically (temp + rename), loaded at start, owned by the server thread.
- **Canonical formats**: paintings are PNG RGBA (server re-encodes what it decoded, so the hash covers clean bytes);
  discs are Ogg Vorbis, stereo or mono, 44.1 or 48 kHz, kept as uploaded after validation (re-encoding costs CPU).
- **Quotas** per player: bytes (64 MB) and count (100 paintings, 20 discs); dedup means re-uploading the same file is free.
  Ops have no quota. Counted from the index, so deleting frees quota.
- **Removal** never touches entities or items: a removed hash serves a "removed" placeholder (a blank canvas / silence), so
  nothing in a chest or a far chunk breaks. No automatic garbage collection (items hide in unloaded chunks); an offline
  "Prune unreferenced" in the Server Manager scans the region files with the server stopped.
- Integrated server (singleplayer / LAN host): the same code, the same world folder, over the in-process connection.

## 5. Transfer: the `MCRS|Art` channel (packet 250), `mc-net/src/art_channel.rs`

Recommended v1: everything over the game connection (question 3). It works for singleplayer, LAN and dedicated servers with
no second port, no firewall prompt, and the server already knows who the player is. The Manager's HTTP host is an optional
mirror (A8) because it runs only where the Manager runs.

| Dir | Message | Payload |
|---|---|---|
| C->S | `REGISTER` | lists `MCRS|Art` |
| S->C | `Hello` | VERSION, limits (max size, px per block, seconds, bytes), may-upload flag, quota left |
| C->S | `UploadBegin` | kind, total bytes, sha256, metadata (title, size / seconds, signal), the easel / writer window id |
| C->S | `UploadChunk` | sha256, offset, bytes (<= 30000) |
| S->C | `UploadResult` | sha256, ok / error code (quota, too big, invalid, banned, pending approval) |
| C->S | `Want` | up to 16 hashes, highest priority first |
| S->C | `Chunk` | sha256, total, offset, bytes; `Missing` / `Removed` for unknown or removed hashes |
| S->C | `AddCustomPainting` | entity id, x, y, z, facing, width, height, sha256 (replaces packet 25 for these entities) |
| S->C | `PlayDisc` | x, y, z, sha256, seconds, title (sent with world event 1005 to the same players; data 0 still stops) |

- **Upload**: the client sends the final, processed file only. If the sha256 is already stored, `UploadBegin` is answered at
  once (no bytes sent). Chunks are accepted in order per player; one upload per player at a time; an idle upload is dropped
  after 60 s; the reassembly buffer is capped at the declared size, which is checked against the limit before any byte.
- **Download**: on demand, when a custom painting spawns, a disc starts, or an item with art shows up. The server sends at
  most `ca_rate_kbps` per client (default 512 KB/s), a few chunks per tick behind the game packets, so terrain and entities
  are never starved. Resume by offset; the client verifies the sha256 before it decodes anything.
- **Client cache**: `<game dir>/cache/custom_art/<sha256>.<ext>`, verified on read, LRU by bytes (`ca_cache_mb`, 512 MB).
  Shared between servers (content addressed), so the same file from two servers downloads once.

## 6. Pipelines

**Image (client, Easel)**: `image` crate (PNG, JPEG, GIF first frame, BMP, WebP) with `Limits` (max 8192 x 8192, 256 MB
alloc), on a worker thread. Crop / fit: Fill (crop, draggable crop rectangle at the target aspect), Fit (letterbox,
transparent or a colour), Stretch. Downsample to `w*N x h*N` with N = 16 (default), 32 or 64 (server cap `ca_max_px`):
Nearest, Box (area average) and Lanczos3, the last two in linear light (sRGB -> linear -> sRGB) so dark edges do not halo.
Optional palette: Off (default), "Map colours" (1.6.4's map palette, 36 base x 4 shades), "Dye colours" (16 wool). Dithering
with a palette: None, Floyd-Steinberg, Bayer 4x4. Alpha: opaque by default (flatten on the canvas colour), "Keep transparency"
cuts out at alpha < 128. Everything is deterministic (tests compare bytes). Result: PNG, a few to 256 KB at 4x4 x 64.

**Audio (client, Disc Lathe)**: `symphonia` (pure Rust: Ogg Vorbis, MP3, FLAC, WAV, AAC/M4A) decode on a worker thread,
stopping at the length limit + trim (never decodes a whole 2-hour file); `rubato` resample to 44.1 kHz; mono or stereo (down-mix
above 2 channels); optional loudness normalisation (`ebur128`: -16 LUFS integrated, true peak <= -1 dBTP, never a gain over
+12 dB); encode Ogg Vorbis with `vorbis_rs` (libvorbis, BSD, built by `cc`; q 0.4, about 1 MB a minute stereo). Vorbis is
recommended over Opus because the game already decodes it (lewton) everywhere; Opus would add a C decoder to every client.
Limits: input file <= 200 MB, output <= `ca_max_disc_secs` (default 360 s) and <= 12 MB.
**LATHE-VIDEO** (user 2026-11-06): the picker also takes video files (MP4 / M4V / MOV / MKV / WebM; the first decodable audio track, AAC / MP3 / Vorbis /
FLAC / PCM through symphonia, Opus through `unsafe-libopus`, files up to 16 GiB); a sound longer than the disc shows its whole length with the window of the
allowed length (drag the edges or slide the window); an encoded disc over the byte limit is made smaller (quality steps, then mono; "Compressed to fit"); reading
shows progress and "Cancel" stops it. `docs/decisions/pending/lathe-video.md`.

**Server validation** (never decodes the user's original file, only our canonical formats):
- PNG: the `png` crate with limits; the size must equal the declared `w*N x h*N`, w, h within the cap; re-encoded, hashed.
- Ogg: lewton decodes the whole stream on a background thread with a sample cap (seconds x rate x channels + 1 s) and a
  2 s CPU budget; rejects other rates, > 2 channels, errors, or a duration differing from the declared one by > 1 s.
- Nothing is decoded on the tick thread; validation results come back through a channel to the server loop.

## 7. Moderation and permissions

- Who may upload (`ca_uploads`): everyone (default), ops only, nobody. `/art ban <player>` / `/art unban` (stored in the index).
- Approval mode (`ca_approval`, default off): new uploads are `pending`; other players see a placeholder until an op runs
  `/art approve <hash>`; the uploader sees it at once.
- Commands (ops): `/art list [player] [paintings|discs]`, `/art info <hash prefix>`, `/art remove <hash prefix>` (placeholder
  from then on, quota freed), `/art restore`, `/art quota <player> <mb>`. Players: `/art mine`.
- Server Manager: a "Custom Art" page per world: thumbnails and audio preview, uploader, size, date, Remove / Ban / Approve
  buttons (sent as console commands while the server runs, so the server stays the only writer of the index; direct file
  edits only while it is stopped), quota table, "Prune unreferenced" (stopped server only).
- Client option `ca_show` (default on): off shows every custom painting as a blank canvas and plays no custom disc, and
  downloads nothing.

## 8. Rendering and playback (client)

- **Entity**: `HangingKind::CustomPainting { art: ArtRef { hash, w, h } }`; width / height in pixels = w*16, h*16, so the
  vanilla bounding box, survival check and placement centring work unchanged. NBT: `CustomArt { Hash, W, H, Title, Author }`
  next to the hanging fields; packet: `AddCustomPainting` (section 5).
- **Textures**: one "custom art" atlas, 2048 x 2048 pages, shelf-packed, both renderers (render-vk, render-gl), nearest
  filtering, no mips (the vanilla painting has none). A page is uploaded when an art finishes downloading (off the frame
  path, `chunk-insert-off-frame` style); LRU eviction of arts not drawn for 5 minutes. Until then the face shows the vanilla
  back texture (a blank canvas). The front face samples the art; sides and back stay vanilla `kz.png` sprites.
- **Items**: the vanilla painting / record icons tinted (custom painting / disc), a blank disc icon; a thumbnail icon of the
  art in the inventory is a later option.
- **Disc playback**: `PlayDisc` -> `SoundEngine::play_custom_record(hash, pos)`: a `Kind::Record` stream that decodes the cached
  Ogg progressively (it can start before the download completes once 2 s are buffered), the jukebox's linear falloff to 64,
  the gain path of `set_stream_gains`, the "Now playing" overlay with the title. A player who arrives after the disc started joins at
  the current position (user answer 9; `PlayDisc.at_ms`, the server's start tick per jukebox). Done in A6 without progressive streaming (whole-file decode first).

## 9. Safety

- Untrusted bytes: the uploader's own file is decoded only on the uploader's PC; the server and other clients decode only PNG
  (`png`) and Ogg Vorbis (`lewton`), both pure Rust, with size, sample and time caps, after the sha256 check.
- Network input never names a path; titles are limited, control and `§` characters removed; every count / offset / length is
  checked before allocation; a peer sending bad data gets an error code, never a panic (fuzz targets for the channel decoder,
  the PNG and the Ogg validators).
- New crates (all permissive): `image`, `symphonia`, `rubato`, `ebur128`, `vorbis_rs` (C, built by `cc`; Windows MSVC and the
  Linux VMs), `rfd` (client).

## 10. Settings (`crates/mc-settings`, page Extensions > Custom Art; defaults proposed, the user decides)

| Key | Side | Kind | Default |
|---|---|---|---|
| `ca_enabled` "Custom Art" | server (integrated) | toggle | on (off: no recipes, blocks inert, nothing served) |
| `ca_uploads` "Who Can Upload" | server | Everyone / Ops / Nobody | Everyone |
| `ca_approval` "Approve Uploads" | server | toggle | off |
| `ca_max_size` "Largest Painting" | server | 2x2 / 4x4 / 8x8 | 4x4 |
| `ca_max_px` "Pixels per Block" | server | 16 / 32 / 64 | 64 |
| `ca_max_disc_secs` "Longest Disc" | server | 60..900 s | 360 |
| `ca_quota_mb` "Space per Player" | server | 8..1024 MB | 64 |
| `ca_rate_kbps` "Art Download Speed" | server | 64..4096 KB/s | 512 |
| `ca_show` "Show Custom Art" | client | toggle | on |
| `ca_cache_mb` "Art Cache" | client | 64..4096 MB | 512 |

## 11. Slices

| Id | Content | Size |
|---|---|---|
| A1 | Ids, items (share tag), blocks, recipes, NBT, creative tab, comparator, strip; settings rows | M |
| A2 | `MCRS|Art` channel + server store (index, blobs, quotas, permissions, validation thread) + client cache and downloader; COMPAT 11 | L |
| A3 | Custom painting entity: placement, drop, NBT, `AddCustomPainting`; one texture per picture in both renderers (no atlas); blank canvas fallback (done) | M-L |
| A4 | Easel: container window 13, screen, file picker, crop / fit, filters, palette, dither, preview (done; drag-drop and "My art" left) | L |
| A5 | Disc Lathe: window 14, screen, symphonia / rubato / ebur128 / vorbis pipeline, trim, preview play | L |
| A6 | Custom disc playback: `PlayDisc`, progressive streaming, falloff, Jukebox slider, overlay | M |
| A7 | Moderation: `/art` commands, approval, bans, Server Manager page (thumbnails, audio, quotas, prune) | M-L |
| A8 | Optional: HTTP mirror of the blobs on the Manager host (`/files/<sha256>`), inventory thumbnails | S-M |

Order: A1 -> A2 -> A3 -> A4 (paintings playable end to end), then A5 -> A6, then A7. Builder agents, `preland --quick`.

## 12. Tests

- Unit: each filter and the quantiser / dithers on small fixed images (byte-exact expected output), linear-light round trip,
  crop / fit geometry, canonical PNG + sha256, channel encode / decode of every message and every refusal, chunk reassembly
  (out of order, resume, overflow), quota accounting, index atomic write, NBT round trip, placement fits / does not fit, the
  comparator signal, the strip routine.
- Audio: a generated sine WAV -> pipeline -> lewton decode: length, rate, peak, loudness within 0.5 LU.
- Hostile input: truncated / huge-header PNG, bogus Ogg, wrong declared size, path-like names: refused without panic (proptest).
- Live (`mc-server/tests/`, 127.0.0.1): client A uploads at an easel, client B sees the painting entity and downloads the
  blob; dedup upload sends no bytes; a removed hash serves the placeholder; with `ca_enabled` off the recipes are absent.
- Screenshots: one easel screen and one wall of custom paintings in the build gate (`land.py --full`).

## Questions for the user

1. **"Managed in game using placeholder blocks" means?** (a) The Easel and Disc Lathe are those blocks: you create and
   manage your uploads there (recommended); (b) plus a "Canvas" block you place to mark a wall area, then pick any server art
   for it; (c) a placeholder item / block that stays blank until its file downloads (just the loading look).
2. **Largest painting size?** (a) 4x4 blocks, like vanilla (recommended); (b) up to 8x8; (c) up to 16x16.
3. **How do files travel?** (a) Over the game connection, works everywhere (recommended); (b) HTTP from the Server Manager
   (port 25580), dedicated servers only; (c) both, HTTP when available.
4. **Who may upload by default?** (a) Everyone, with a quota (recommended); (b) ops only; (c) everyone, ops approve first.
5. **Where are the files stored?** (a) In the world folder, they travel with the world (recommended); (b) in the server folder,
   shared by all its worlds.
6. **Longest custom disc?** (a) 6 minutes (recommended); (b) 3 minutes; (c) 15 minutes.
7. **Survival cost?** (a) Recipes as in section 3, one vanilla Painting per custom painting (recommended); (b) creative / ops only;
   (c) free in survival (no input item).
8. **Default look of the Easel's downsample?** (a) Box filter, no palette (recommended); (b) map-colour palette with
   Floyd-Steinberg dither (more "Minecraft"); (c) nearest neighbour.
9. **A player who walks up to a playing custom disc?** (a) Hears nothing until the next play, as vanilla (recommended);
   (b) joins in at the current position.
10. **Default for "Custom Art" (`ca_enabled`)?** (a) On (recommended); (b) off.

## User answers (2026-11-03)
1. The placeholder blocks are the Easel and the Disc Lathe: basic 16x16 blocks with placeholder textures until the user makes the textures.
2. Painting sizes: all the vanilla painting sizes (1x1, 2x1, 1x2, 2x2, 4x2, 4x3, 4x4) plus 3x2.
3. Files travel over the game connection.
4. Everyone may upload, with a per-player quota.
5. Stored in the world folder.
6. Longest custom disc: 6 minutes.
7. Survival cost: one vanilla Painting plus 1-2 dye of any kind per custom painting (discs: a blank/any music disc per custom disc as planned).
8. Downsample: "closest to the way Minecraft paintings do it" - vanilla paintings are 16 px per block pixel art: downsample to 16 px per block with a box filter (area average), no dithering, alpha flattened; offer nearest and palette+dither as options.
9. A player who walks up to a playing custom disc joins in at the current position (mid-song).
10. Custom Art (`ca_enabled`) on by default.

## User answers (2026-11-06): the look of a Custom Disc and the screens' inventory
- **DISC-LOOK-VANILLA.** "I specifically want the discs to just look like the vanilla discs but you can select the patterns (based off the existing ones) then just
  select different colors" / "when I say color I only mean changing the color of the middle colored pixels of the vanilla discs". A Custom Disc is the vanilla
  record sprite, pixel-identical outside the label. The pattern is the label design of one of the twelve vanilla records (13, cat, blocks, chirp, far, mall,
  mellohi, stal, strad, ward, 11, wait), taken at runtime from the loaded `record_<name>` textures (`client/src/disc_texture.rs`); colours A and B recolour only
  the label's coloured middle pixels, keeping its shading. The five invented patterns of LATHE-COLORS are gone. The tag has `LookV` 2 with `Pattern` (0..12, the
  order above), `ColorA`, `ColorB`; a disc without `LookV` is an old one: its colours stay, its label is "13" (see `docs/decisions/pending/disc-look-vanilla.md`).
- **ART-UI-VANILLA.** "I like what you've done with the easel and lathe UI but the inventory and hot bar section needs to match and look the same as the
  inventory and hot bar of the vanilla game." The Easel and the Disc Lathe draw their panel from vanilla's `generic_54.png` (rounded corners, bevels, slot
  frames of the player's inventory and hotbar, 18 px spacing, the 4 px hotbar gap, the "Inventory" label at vanilla's place and colour);
  `container_screens/art_panel.rs`. Their top parts (canvas, pickers) are as before; both panels are now 240 tall (vanilla's 96 rows below a 144 row top part).
