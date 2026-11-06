# EASEL-SHAPES (branch worktree-agent-a1a585dc3935a5c8a): decisions

User 2026-11-06: more sizes, a transparent canvas type, a crop mode for the Easel. No new setting (all of it is part of the Custom Art feature, `ca-enabled`).

- **COMPAT 18 -> 19** (as briefed): `WritePainting` and `AddCustomPainting` each gained a flags byte (bit 0 = transparent; any other value is malformed, so a
  mismatched client and server refuse each other's message instead of misreading it), and the painting tag a `Clear` field.
- **Sizes**: `custom_art::SIZES` has 11 entries now: the old eight plus 3x1, 1x3, 3x3 (3x1 was cheap). Odd sizes hang centred on the clicked block (the vanilla
  `position_offset` rule already gives that); the wall + space checks are vanilla's `hanging_can_survive_among`, unchanged. Dye cost: 1 up to 4 blocks of area, else 2
  (so 3x1 and 1x3 cost 1, 3x3 costs 2).
- **Overlap**: 1.6.4's own hanging-overlap test never fires - the thin axis of a hanging entity's box is inverted (min above max), so `intersectsWith` is always
  false and vanilla paintings overlap freely (kept as is, bug for bug). For a **Custom Painting** only, placement also refuses when any other hanging entity
  (painting, frame, Custom Painting; also a client's `others`) covers part of its wall area (`World::hanging_overlaps`, the boxes turned the right way round).
  The user asked for "no overlap with other hanging entities"; the vanilla path is untouched.
- **Transparent canvas** = the Canvas button's third choice (White / Black / Clear; the label is "Clear", "Transparent" did not fit the 90 px button). The picture keeps
  its alpha as a **cutout**: colours are averaged weighted by alpha (no dark fringes), a target pixel is kept (alpha 255) when at least half of its area is opaque
  source, else it is fully clear with RGB 0 (`CLEAR_ALPHA`). No half-transparent pixels, so the world draws it with the entity batch's plain alpha test and nearest
  filtering, in both renderers, no new GL state. Letterbox bars and any part the picture does not cover are clear. The map palette still applies to kept pixels.
- **Rendering**: a transparent painting draws only its front quads (no sides, no back tile, not even the blank front while the picture downloads). It is still a
  full-size hanging entity for punching and survival. Easel preview: checkerboard behind it and no frame rim.
- **Crop mode** = the existing "Shape: Crop" (Fit::Fill); Fit and Stretch ignore it. A drag on the picture in the preview pans it (it follows the cursor), the wheel
  over the preview zooms around the cursor (12 % a notch, 1x..8x). The window never leaves the picture on an opaque canvas (zoom held at >= 1, pan clamped). On a
  transparent canvas zoom may go down to 0.25x: the picture then shrinks into the middle of the painting, the rest is clear; while the window is larger than the
  picture it stays centred (no pan on that axis). Switching the Canvas back to an opaque colour clamps the view. A new file resets pan and zoom; size changes keep them.
- Live preview: each change re-renders on a worker; changes that arrive while a render runs are merged into one more round with the newest options, so a drag of a
  big picture does not pile up threads.
- Also: `--menu` scene `menu=easel` (`picture=`, `size=3x3`, `canvas=`, `zoom=`, `pan=x:y`) and the world scene entity `custompainting` for screenshots.
- Not done: drag-drop of a file onto the Easel, a numeric zoom control, a hint line about drag / wheel (extension text stays off by default).
