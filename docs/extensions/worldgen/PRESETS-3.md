# World gen presets 3: taller mountains with valleys, new lands, cave worlds (WG-PRESETS-C, 2026-11-12)

The user (2026-11-12): the presets so far are cool, but the terrain's noise is too uniform to look like Minecraft. This slice adds eleven
presets (all in the Studio's preset list and the Create World "World Gen:" button, names below), built as data on the layers model of
PRESETS-2 with one small engine addition: a **domain warp** on noise layers (`warp` blocks on `LayerKind::Noise` and `CurveSource::Noise`;
absent = the same node and the same chunks as before). Rules kept: no vanilla draw moves, chunk independent, vanilla hash and every frozen row
untouched, extension off = vanilla, 1.6.4 blocks only. Decisions: `docs/decisions/pending/wg-presets-c.md`. Code:
`crates/mc-worldgen-config/src/presets/{peaks,lands}.rs`, `caves.rs` (the cave presets), `presets.rs` (the list).

Finding a place: `mc-world-studio --survey <preset id> <seed>` prints, for a seed, the massif nearest the origin and the nearest cell of each new
biome (headless); the Studio's rarity simulator shows the same. Pictures: `U:/mcwt/reports/presets3/` (contact sheet `contact.png`), made by
`tools/scripts/presets3_shots.py` with the cross-built game on this PC.

## Against uniform noise (what every preset here does)

- **A dome, not a noise.** The massifs' bulk is a curve on the region's radial distance (crest at the centre, easing to nothing at the rim);
  noise only dresses it. Every belt of a massif reads the same dome and the same trough noise (same salts), so the ground runs on across the
  biome edges.
- **Warped ridged crags.** The crags are ridged noise (sharp crests) whose sampling position is pushed about by two more noises (40-60 blocks):
  ridges bend, no two look alike, no even lanes. They are masked to the upper part of the dome, so the lower slopes stay smooth.
- **Erosion-like valleys.** Two kinds: the region's `rivers: valley` lets the vanilla rivers cut gradual valleys with banks through all three
  belts (a river leads you into the mountains), and **glacial troughs** (a U-shaped curve on a warped noise: flat floor, steep sides) cut the
  massif itself, fading out at the rim.
- **Terraces only where natural.** Benches on the meadows only where the slope is gentle (moraine-like), rock steps on Stony Peaks only on the
  mid slopes.
- **Surface by height and slope.** Bare rock on faces steeper than about 50 degrees, gravel scree on the slopes below them, bare rock and
  gravel patches above a ragged grass line, snow above a ragged dithered snow line, glacier ice on the highest summits (Jagged Peaks).

## The presets

| id | title | what | where it spawns / how to find it |
|---|---|---|---|
| `jagged-peaks` (+ `-tall`) | Jagged Peaks | a rare cold massif: Jagged Peaks core, Snowy Slopes belt with spruce groves, Alpine Meadow rim; Jagged Snowfield band above the snow line | region, about one per 15-20 km^2 of land, any climate; `--survey jagged-peaks <seed>` |
| `stony-peaks` (+ `-tall`) | Stony Peaks | a rare temperate massif: bare banded rock summits, rock steps, Highland Moor with shrubs and boulders, Highland Meadow with lakes; a snow dusting on the tall one's top | region, temperate land; `--survey stony-peaks <seed>` |
| `peaks-and-valleys` (+ `-tall`) | Peaks+Valleys | both massifs (512 blocks apart) and the three New Lands | as above |
| `new-lands` | New Lands | Sandstone Canyons, Atoll, Highland Lochs | rare variants: 1 in 4 desert cells, 1 in 7 ocean cells (an island in the open sea), 1 in 5 taiga / extreme hills cells |
| `winding-caverns` | Winding Caverns | spaghetti tunnels joining small rooms; plain stone (simple) | everywhere underground, y 8-72; vanilla caves a little rarer |
| `cheese-hollows` | Cheese Hollows | big chambers with pillars y 14-58, noodle passages between them, gravel on some floors (simple) | everywhere underground |
| `underground-rivers` | Underground Rivers | round tunnels at y 22-46 whose low parts fill with water: rivers and lakes to boat through, sand / clay / gravel beds (experimental) | everywhere; the water level is y 29-31 |
| `cathedral-halls` | Cathedral Halls | tall narrow halls (a y-stretched ridge noise) in some regions only, with rare light wells to the sky (experimental) | regions a few hundred blocks wide, y 12-64 |

Heights (normal world / tall world): Jagged Peaks crest 118 / 290 blocks over the ground (summits about y 240 / 470), snow from y 158 / 245,
ice from y 212 / 335, tree line y 128 / 185. Stony Peaks crest 105 / 255 (summits about y 225 / 430), no snow except the tall one's top (y 370+),
tree line y 122 / 190. The tall massifs are also wider (radius 950-1200 / 900-1100 blocks against 720-900 / 680-860).

### Jagged Peaks (`jagged_peaks`, `snowy_slopes`, `alpine_meadow`, `jagged_snowfield`)

- Idea: 1.18's jagged / frozen peaks with the groves and meadows on the approach, grander. The core is 0-40 % of the radius, the slopes 40-72 %,
  the meadow the rest (the ring edges wobble). Rivers run through every belt in wide valleys (floor 6 above the sea, slopes over 220 / 300
  blocks).
- Peaks: dome + crags (ridged, scale 150 / 200, amplitude 0.48 crest, warp 40 / 56, from 0.32 crest up) + troughs (0.3 crest deep, scale
  420 / 560, warp 0.32 scale). Surface: ice (79 over snow) above the ice line on gentle ground, snow blocks + snow layer above the snow line,
  stone on slopes >= 1.25, gravel 0.65-1.25 above sea + 34, bare stone with gravel patches above 0.62 crest. Spruce / pine thin out to the
  tree line.
- Snowy Slopes: dome + billow rolling slopes (warp 36) + shoulders (ridged, Max blend, high up) + troughs. Snow line 12 lower than the peaks'.
  Spruce groves by a density noise (mega spruce 2 in 10), ferns; sheep and wolves.
- Alpine Meadow: dome + knolls + benches (terraces where slope < 0.32) + shallow troughs; grass 16, roses and dandelions, lone big oaks, spruce
  clumps, lakes 1 in 3, stone boulders, horses.
- Jagged Snowfield: a band biome above the snow line of the peaks and slopes (snow falls, alpine mobs).

### Stony Peaks (`stony_peaks`, `highland_moor`, `highland_meadow`, tall: `stony_snowcap`)

- Idea: 1.18's stony peaks: warm, bare, banded. The faces show strata of stone, gravel and light-grey stained clay (`159:8`), tilted 4 per 100
  blocks and waving; rock steps (terraces of 8) only where the slope is 0.28-1.1 and the ground is above 0.3 crest.
- Highland Moor: hummocks (billow, warp 28), bare dirt patches, mossy boulders, oak shrubs (jungle bush shape with oak wood), lone pines,
  ferns, sheep, cows.
- Highland Meadow: the meadow builder, warmer colours.

### New Lands (`new-lands`)

- **Sandstone Canyons** (1 in 4 desert cells): a tableland (base 0.7) with scarps (cliffs layer), erosion gullies (warped ridged, -9), ledges
  only on gentle ground; strata of sandstone with thin orange / yellow / brown seams (`159:1`, `159:4`, `159:12`); rivers drop into slot canyons
  (`canyon` rivers, walls 22 wide, floor 7 below the sea) with a gravel bed; bare sandstone on slopes >= 0.8, stone in the deepest walls; dead
  bushes and a few cacti.
- **Atoll** (1 in 7 ocean cells): the cell sits at base -0.3; a curve on the interior distance makes a sand rim 2-3 blocks over the sea 30-65
  blocks in from the edge and a lagoon 7-8 deep inside, with sandbars and islets (billow, warp 12); clay patches on the lagoon floor, gravel down
  the drop-off; jungle bushes and a few jungle trees on the sand, reeds; no river crosses it. Turquoise water.
- **Highland Lochs** (1 in 5 taiga / extreme hills cells): hummocks (warp 26) and basins (a curve on a warped noise, to 20 below the ground)
  that fill with water below the sea level; shingle (gravel) round the water line, dirt patches, lone spruces, ferns, mossy boulders, sheep.

### Cave worlds

All four keep the vanilla caves and ravines (the two simple ones make them a little rarer) and use no special blocks (gravel; the rivers sand
and clay). The Deep page gets the same presets with deep-band numbers.

## Pictures (`U:/mcwt/reports/presets3/`, contact sheet `contact.png` + `contact.txt` with the tile order)

Game pictures (`presets3_shots.py`, cross-built client and server, Vulkan, render distance 16-20, the HUD is on):
`jagged-approach.png` (seed 0, from the meadow belt south of the massif centre 1623,1708 looking north), `jagged-core.png` (over the
centre looking west: snow, ice, crags, troughs), `stony-approach.png` (seed 0, centre 1633,1727), `jagged-tall.png` (the tall world, centre
4640,1673), `atoll.png` (seed 101, about 950,-520), `canyons.png` (about -560,-150), `lochs.png` (about 700,-500). Studio pictures (`try1/`):
`studio-jagged-map.png` / `stony-map.png` (the ring layout and the river web of the first try), `jagged-3d-3.png` (the massif in the Studio's
3D view after the river fix), `jagged-side-3.png` (the cut through the core), `atoll-3d.png`, `canyons-3d.png`, and the cave cuts
`cut-<preset>.png` (side view at seed 7, z 0: the carved air is dark).

What the pictures showed and what changed because of them: the first try flattened the massifs (region-level river valleys over a dense river
web: decision 3), the atoll's rim was under the sea (now 2-4 blocks over it), the `--survey` biome cell lies up to ~100 blocks off the
Studio map's edge of the biome (decision 7).

Second pass (same day, after the coordinator's look): the atoll's ring is now a thin reef rim 15-50 blocks in from the cell edge with
islets only in the lagoon (`pass2/atoll.png`); the lochs' basins are 260-scale and up to 28 deep (`pass2/lochs.png`); the canyon bands
start 20 below the sea and every face steeper than 0.5 is bare sandstone, scarps 14 high (`pass2/canyons.png`); the cathedral halls are
thinner (x/z scale 26, threshold 0.86, gain 6) and read as tall slots in the game (`pass2/caves/cathedral-a.png`). Inside views of all four
cave worlds: `pass2/caves/<preset>-a|b.png` (night vision, seed 7 near the origin). Contact sheet of the pass: `contact2.png` + `contact2.txt`.

Open after the second pass: in-game pictures *inside* the tall massifs stay washed out (the snowfield band's pale sky colour 0xC8D8F0,
inherited from the Grand Range's alpine_snowfield, plus the vanilla fog: everything beyond ~60 blocks fades into the sky); the massifs
are best judged in the Studio's 3D view and the aerial pictures. The tall massif at radial 0.35 is already above y 330 (crest 290 + crags),
and a few water pockets appear high in the tall peaks (`pass2/jagged-tall-approach.png`): to check (springs / lakes at height?).
