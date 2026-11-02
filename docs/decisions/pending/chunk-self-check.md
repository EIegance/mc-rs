# Chunk Self-Check (chunk_audit), 2026-11-01

User (2026-11-01, changed the "no setting" decision of fps-regression-0626.md): the always-on RENDER-AUDIT becomes a setting.

## What it is
- Registry row `chunk_audit`, label "Chunk Self-Check", Performance > Renderer, Vulkan only, live apply, cost tag Low cost.
  Choices Off / Light / Full, default Light. Env `MC_GFX_CHUNK_AUDIT` (also `MC_OPT_CHUNK_AUDIT`). File order: right after `vk_early_alpha`.
- Light = today's behaviour: the listed ids judged every pass; 16 table slots every 4th frame; graph audit every 3rd frame.
- Full = the whole table over 64 frames (`ceil(slots/64)` slots every frame, at least one); graph audit every frame.
- Off = no audit work: the listed-id judge, the book scan, the stuck-upload check and the graph audit do not run.

## Decisions taken here (not in the brief)
- The client graph audit is part of the same self-check (it is the same RENDER-AUDIT: it heals nothing itself but turns the graph off when it finds a hidden
  section). It follows the switch: Light every 3rd frame (as before), Full every frame, Off none.
- Vulkan only. Under OpenGL `chunk_audit()` reports Light, so the GL graph audit keeps today's cadence whatever the row says.
- Off also stops the healing: a lost section (listed id with no draw, or a book fault) is no longer meshed again. This follows "no audit work at all";
  if the user wants Off to keep the heal and drop only the scans, that is a change of `Mode::Off` in `audit_listed` / `audit_frame`.
- Cost tag: the row carries one tag, so it says Low cost (the default's). Full costs more: the hint says so. Measured A/B for Full not done here.
- Full's slice is `ceil(slots/64)`; the earlier 1/64-every-frame cost (0.4 ms on a 6000-slot book, see fps-regression-0626.md) is what Full brings back.

## Tests
- render-vk `terrain::audit`: Light cadence (frames 0, 4, 8, 12) and slice 16; Full every frame, 64-frame pass covering every slot once, slice <= ceil(slots/64);
  Off never steps and has slice 0; the mode set/read round trip.
- client `gfx_options`: the parse / file / env / warning path, file order, entries; `graph_audit_due` per mode (Off never, Light 3/6/9, Full always).

## Open
- Not measured on the PC (no GPU A/B asked for). Light's cost is unchanged by construction (same cadence and slice as before).
