# CUSTOM-ART paintings A3 + A4 (branch worktree-agent-a5c3ea9000b3de6dc): decisions

Slices A3 (Custom Painting entity) + A4 (Easel) in one go (user 2026-11-05: paintings after the discs). Discs untouched.

- **COMPAT 15 -> 16** (new messages on `MCRS|Art`, a new window type, a new entity kind in worlds). Take the next free number at merge.
- **Image pipeline** in a new crate `mc-art-image` (client only): `image` 0.25 decoders (PNG, JPEG, WebP, GIF first frame, BMP; EXIF orientation applied; 8192 px and
  64 MB caps), then crop/letterbox/stretch, area-average (box) or nearest downsample to 16 px per block (user answer 8), optional 1.6.4 map palette (12 colours at 3
  shades) with Floyd-Steinberg dither, canonical 8-bit RGBA PNG. Averages are in gamma space with IEEE `f64` `+ - * /` only, dither in integers: the same picture and
  options give the same bytes (dedup by sha256 works). The plan's Lanczos, linear-light averaging and the "dye colours" palette are not done.
- **Easel layout** (placeholder look, plain fills, 200 x 226): live preview, five cycle buttons (size, detail 16/32/64 up to the server's `ca-max-px`, crop/fit/stretch,
  look = smooth/crisp/map/map dither, canvas white/black for transparency and letterbox bars), "Choose Image..." (`rfd`), a 32 character title, Painting + dye slots,
  "Paint", the output slot. Sizes are `custom_art::SIZES` (vanilla's seven + 3x2). Dye cost: `dye_cost` (1 up to 4 blocks of area, else 2). Not done: drag and drop of a
  file onto the window, the crop rectangle drag, the plan's "My art" tab.
- **Creative**: a creative player pays nothing and needs no input items (like creative crafting); the size/output checks stay.
- **Wire**: `WritePainting` (client -> server, kind 20) mirrors `WriteDisc`; `AddCustomPainting` (server -> client, kind 8) replaces packet 25 for these entities (entity
  id, wall block, facing, w, h, hash). The ordinary `RemoveEntities` removes it. The server sends it to every tracked player, registered or not (an unregistered client
  ignores an unknown channel and never sees the painting).
- **Entity**: `HangingKind::CustomPainting { art: PaintingTag }` (title and author ride along for the drop). Width/height = `w*16`, `h*16`, so the vanilla survival check
  (solid wall behind every block, no collision, no other hanging entity) is the placement check; no Random is drawn, no motive is chosen. Saved as a `Painting` with a
  `CustomArt` compound instead of `Motive` (a tag that fails its checks loses the entity on load). Breaking drops the Custom Painting item with its tag (creative: nothing).
  Creative middle-click pick returns nothing for it (the pick carries no tag).
- **Rendering**: not an atlas. Each picture is its own texture named `ca:<hash>` through the existing named-texture path (`Ctx::bind`), so it works unchanged in the GL and
  the Vulkan renderer. The frame (sides, back) is the vanilla sheet laid out exactly as `render_painting`; the front is one quad per block cell over the whole picture,
  nearest filtering. Until the picture is downloaded (or if the server lacks it / it was removed / the file is bad) the front shows the sheet's blank back tile. No
  mipmaps: the Vulkan emulation has one level and vanilla paintings have none. Textures of pictures no longer shown are kept (no LRU eviction yet).
- **Settings**: only `ca-max-px` (server, 16/32/64, default 64 = the old constant, page Custom Art). `ca_show` and `ca_cache_mb` stay for a later slice.
- **Not done**: `/art` commands, approval, bans, Server Manager page (A7); inventory thumbnails (A8); a pending (unapproved) picture shows as written (A7).
