# DISC-NAME, LATHE-UI, LATHE-COLORS (branch worktree-agent-a14ebf53a3020c332)

Decisions made where the brief did not settle them (change freely):

- **Name**: a Custom Disc with a title is named after it (white, no italics; an anvil name still wins). The tooltip drops the title line (it is the name) and
  keeps "by <author>" and "m:ss". An untitled disc keeps "Custom Disc".
- **Colours**: stored in the disc's `CustomArt` NBT as `Pattern` (0..4), `ColorA`, `ColorB` (dye damage values 0..15 = `ItemDye` colours, 0 ink black ..
  15 bone meal white). A disc without them (made before) reads as the default look: pattern 0 (label), A light blue, B white. Out-of-range values are clamped.
  Patterns (`client/src/disc_texture.rs`, drawn in code to the vanilla record's outline: round, rim, hole): Label, Rings, Grooves, Halves, Stripe.
- **Rendering**: two generated 16 x 16 layers per pattern in the items atlas (10 extra sprites; `Atlas::stitch_items_game`, the vanilla `stitch_items` and its
  captured-layout test are untouched, but the game's items atlas now has these sprites, so the vanilla sprites sit at other atlas coordinates), drawn as a
  layered item tinted by the two dyes (like leather armour): inventory, hand, dropped items and frames, both renderers. The vinyl is the A layer's dark
  grey, so it takes a faint tint of colour A.
- **Wire**: `WriteDisc` got 3 bytes (pattern, A, B) after the signal: COMPAT 18. The look reaches other clients inside the item's NBT (normal slot packets).
- **Crop**: the file is read once for its waveform (a peak per 10 ms, at most the first 30 minutes of a longer file); the chosen part is decoded again for the
  preview and the write, so a 30 minute file is never held decoded. Range minimum 1 s, maximum the server's `ca-max-disc-secs`; a handle stops where the range
  would be too long (the other handle does not move). A press on the waveform takes the nearer handle. 10 ms fades at a cut edge (no click).
- **Preview** plays the converted Ogg exactly as it would be written (so it needs the conversion time first), through the record stream: it replaces a
  playing jukebox disc, uses the Custom Disc gain (half the Sound slider times the Jukebox and Master levels, so silent at Jukebox 0) and stops when the screen
  closes. The Ogg is a temp file `mcrs-disc-preview-<pid>.ogg`, deleted on close.
- **Panel**: own 212 x 274 panel drawn with fills in the vanilla bevel (no texture file), vanilla buttons / field / font.
