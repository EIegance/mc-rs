# Observer: whole-model turn of the textures (BP-13 fix, playtest v0.6.25)

Status: implemented on this branch, behind `bp_observer`. Vanilla blocks untouched.

## What changed
- `backport_blocks::OBSERVER_TURNS`: per facing and world face, the model face the modern
  `blockstates/observer.json` turn carries there and the turn in degrees (clockwise seen from outside).
- Textures: model north = front, south = back (lit while pulsing), up / down = top, east / west = side.
- The mesher's turn codes (1 = 90, 2 = 270, 3 = 180 degrees) are the same on every face (checked by a script
  that transcribes `tesselate_*_face`), so one mapping serves all six faces.
- `tesselate_observer` sets `east_face_rotation` for the west face and `west_face_rotation` for the east face,
  as vanilla 1.6.4 reads them (`tesselate_west_face` reads `east_face_rotation`).

## Decisions (not settled by the brief)
1. The arrow is the image's up direction (the top texture's arrow points up in the file). The turn matches the
   up vector; the mesher's codes 1 and 2 are transposed (mirror) frames on every face, so the right edge of those
   textures is mirrored versus the modern model. An arrow and the front / back art are left-right symmetric, so
   nothing visible should change. If the playtest shows a mirrored arrow, revisit the codes, not the table.
2. Stray facings (6, 7) are unturned and take the north look (before: east).
3. The item and 3D hand look (`OBSERVER_BLOCK_GUI`) is unchanged: it does not turn.
