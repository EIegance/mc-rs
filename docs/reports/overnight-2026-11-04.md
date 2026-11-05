# Overnight / day report 2026-11-04 → 11-05

**Build 0.6.32** (0129f8e8, COMPAT 15) shipped from `dist/` (gate: verify OK, no screens at the user's request; one earlier gate run died on a full disk and was rerun).
Publish via Server Manager > Builds. Everyone must update (COMPAT 15).

## In 0.6.32
- **Custom music discs**: Disc Lathe (block 233) - Blank Disc / any record in, pick an audio file (ogg/mp3/wav/flac), title, Write; converted on the player's PC (Ogg Vorbis), uploaded over the game connection, server writes a Custom Disc (title, author, length; max 6 min, `ca-max-disc-secs`). Jukebox playback for everyone within 64 blocks, join mid-song, download on demand, eject stops for all.
- **Dispensers put discs into jukeboxes** (`bp_dispenser_jukebox`, on): any record incl. custom; full jukebox = normal dispense.
- **Voice**: pop at talk start fixed (stream fades, DC block, encoder/decoder reset); V3 Voice Chat screen (mic select + meter, per-player volume/mute, speaking icons, HUD); V4 groups (normal/isolated, password) + whisper (8 blocks, no default key); keys: PTT V, orbit camera F4, deposit G.
- **Rendering**: translucent sort (`translucent_sort`, on: stained glass/water/ice sorted back to front, back faces culled); stained panes one sheet; ice + water OK; no outlines of air pockets under the water surface (only water's up faces mirrored).
- **Fixes**: lone iron bars / panes select and collide as the post only (`bp_pane_post`); air bubbles stay until full; content packs: a pack's Deep applies to old chunks, packs carry their stamps, "Upgrade to deep & tall" keeps the pack config, pack rows say "(in use)" + "Switch off/on", blending status line + "Re-take blend frontier".
- **Perf / diagnostics**: 1 ms Windows timer at startup (lead for the 15 ms frames: Windows' 15.6 ms timer tick); flight recorder `== frame stages ==` per-frame breakdown (F3+R).
- LOD L2-L4 (singleplayer ingest, first drawing, GPU-driven selection; **off by default**), custom art upload/storage (A1/A2).

## Landed after 0.6.32 (next build, COMPAT 16)
- BEDROCK-TNT-2: blasts damage all bedrock in reach, shielded by bedrock in between (1 / 0.3 / 0.1 / 0; `shield.one`, `shield.two` in bedrock-tnt.properties).
- BED-WOOD: beds use wood sounds and break fast with an axe (`bp_bed_wood`, on).
- DEEP-CAP (landing): separate Deep mob caps (70/10/15/5), Deep spawns only near players in the Deep, surface only near players above.

## Running
- Custom paintings (Easel: size incl. 3x2, image -> 16 px/block box filter, place, download on demand).
- COMMANDS: names instead of ids for /give /effect /enchant, /summon, /locate, more.

## For the user
1. Re-export "gib deep" from World Studio, Add it again in the Server Manager, restart (the old file lacks the cave stamps). Already dug Deep sections keep their blocks.
2. If frames hit ~15 ms again: F3+R and send the record (it now shows the stages).
3. Not yet seen in game: Disc Lathe screen, disc playback, voice pop fix, translucent sort, Voice screen.

## Infra
- Nightly gate 2026-11-05 skipped (69.6 GB free < 100 GB) - main was gated by the 0.6.32 full verify instead.
- Lesson recorded: free >= 200 GB before a --full gate while agents build.
