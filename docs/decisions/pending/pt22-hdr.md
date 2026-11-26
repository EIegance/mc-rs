# PT22-HDR: base picture + calibration screen (decisions)

User note on 0.7.22: the HDR base picture is washed out and lacks contrast; wants a calibration screen.

## Cause (found by reading the pass, not measured on an HDR screen)
The maths of the pass is right (checked: PQ points, BT.709 -> BT.2020 matrix columns, scRGB = nits / 80, no double gamma, paper white applied
in linear light). What made it look flat is the **decode of the SDR picture**: the piecewise sRGB EOTF, which is 1.4x lighter than a gamma 2.2
monitor at code 32/255 and 5x lighter at code 8. The SDR game was always seen on 2.2-ish monitors, so with sRGB the shadows rise, black is no longer
black on an HDR panel (raised HDR black level) and the contrast drops. Not provable here: HDR display not available to the agent.

## Decisions
- New setting `hdr_gamma` (Graphics > Shine, choice `2.2` | `srgb`, default **2.2**, live, needs `hdr`, env `MC_GFX_HDR_GAMMA`): the SDR range is decoded with
  the pure 2.2 power by default. `srgb` is the old curve. HDR off is untouched (the pass does not run).
- The SDR range (all channels <= 1) is never rolled off any more (before: paper white 400 with max brightness 400 was rolled off at the knee).
- New row `hdr_calibrate` "Calibrate HDR..." (editor row, needs `hdr`): `client/src/hdr_screen.rs`, three pages, values go to the existing
  `hdr_max_nits` / `hdr_paper_white` / `hdr_gamma` rows through `gfx_options::edit_many` (live).
  1. Max Brightness: a disc at the slider's nits inside a 10000-nit field, drawn by the HDR pass itself in absolute nits (push block grew 16 -> 36 bytes:
     rect + nits; bit 8 of the mode word = 2.2 decode). Modelled on the clip-point test of the Windows "HDR Calibration" app (pattern vanishes at the
     display's limit); no code or assets copied. Disc darker than the field below the clip point, gone at it.
  2. Paper White: white panel + vanilla grey panel next to game colours and a 16-step grey ramp; Paper White slider and the SDR Gamma button.
  3. Shadows: eight near-black squares (codes 2..32 of 255); SDR Gamma button.
- The pattern reaches the renderer through a static in `render_vk::hdr` (`set_calibration`), set every frame by the open screen and cleared on close.
- Auto Max Brightness shows as 1000 on the slider; a slider left alone keeps Auto, the Auto button restores it.
- Not done: reading the display's peak (DXGI) for Auto; a black-level slider (shadows page is a visual test only).
