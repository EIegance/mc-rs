# Villager looks: hats, faces and level badges (A5-8)

You draw three kinds of 64 x 64 PNG; the game lays them over the villager as boxes of their own. Every file is optional: a villager without
a file for a layer shows nothing for it (the plain profession texture). Setting: **Villager Looks** (`vox_looks`, Gameplay > Villagers, on, live).
Only villagers of the overhaul wear looks.

## 1. Make the templates
`python -I tools/scripts/vox_templates.py` writes six pictures into `.gib/Textures/Villagers/templates/` (rerun it any time; `--out DIR` changes the
folder, `--no-base` leaves out the faint copy of the villager skin):

| template | 64 x 64 (paint over it) and 512 x 512 (`_x8`, labelled, with a pixel grid) |
|---|---|
| `hat_template.png` | the hat box: yellow TOP, orange BOTTOM, red RIGHT, **green FRONT**, blue LEFT, purple BACK (at 32,0; grey = the plain head at 0,0) |
| `face_template.png` | the head (0,0) and the nose (24,0); the FRONT (8,8 - 16,18) is the face |
| `badge_template.png` | the robe box (0,38); FRONT (6,44) is the chest, dashes mark a badge spot |

The coloured boxes are the only texels the game reads; paint outside them and it is ignored. Transparent texels show the villager; partly
transparent ones blend. Save your art without the guides (hide the outline layer).

## 2. Where the files go
In `.gib/Textures/Villagers/` (the `vendor-private/textures/Villagers/` folder of the game), next to `templates/`:

| file | layer | one per |
|---|---|---|
| `hat_<profession>.png` | the head box inflated 0.5 | profession: `farmer fisherman shepherd fletcher librarian cartographer cleric armorer weaponsmith toolsmith butcher leatherworker mason nitwit consul` (an unemployed villager and guards have none) |
| `badge_<level>.png` | the robe box inflated 0.55 | level `1` to `5` (a badge for level 1 is drawn too, leave the file out for none) |
| `face_<name>.png` | the head and nose inflated 0.02, alpha-blended | any name of letters, digits, `-` `_`: each villager gets one of the pool, the same one every time it is drawn |

A development run reads that folder directly (the game's `vendor-private/backports/..` sibling); `package_personal.py` copies the `hat_`, `badge_`
and `face_` files into `vendor-private/backports/textures/entity/villager/vox/` of the build (that folder wins when both have a file). The folders are
read once, when the first villager is drawn: restart the game after adding a file. A file that is not a PNG is skipped.

## 3. Notes
- Layers draw badge, face, hat (the hat last, over the face). A helmet will hide the hat when the guard look (A5-2) lands; guards have no hat file.
- The face of a villager is picked by its entity id (stable while it is loaded, not across restarts) until the server sends a look number.
- Brims (the 1.14 hat rim plane at 30,47) are not part of this slice; a wide hat is a 64 x 64 texture inside the 8 x 10 x 8 + 0.5 box.
