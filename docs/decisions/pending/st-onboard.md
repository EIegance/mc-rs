# ST-ONBOARD decisions (2026-11-02)

- **Tool keys.** M / V / R are taken (map, 3D view, 3D frame-again), so the click tools are **I** Probe, **P** Place (the plan's "Region place"),
  **L** Ruler (plan: "Measure", M). A second press or Esc goes back to Look. They sit in the tools strip under the viewport buttons.
- **Tools act on the map and the 3D view.** The map takes a click as the tool's when a tool is on (no 3D pick then); the 3D view raycasts the
  surface. Side / Builder / Structures tabs ignore them. Probe answers on the UI thread (one generator build per click, tens of ms).
- **Probe layer numbers are an estimate**: the stack evaluated for a column deep inside its biome (same context as the Layers panel pictures),
  seeded with the world seed. Biome, region, ground and water heights come from the same generator the map uses (tested equal).
- **Place = a Studio-only config field**: `LayerConfig::test_regions` (`#[serde(skip)]`, like `test_bed`): forced `(definition, x, z)` regions,
  chance / land / climate / not-within tests skipped, the definition's own radius / shape / interior kept. Never serialised, not in the hash. The
  views get a clone with it forced in and a hash with a tag. Up to 8 stay; a new document clears them.
- **Region outlines** come from a new `mc_core::overworld::region_grid` (one pass, <= ~9000 points) drawn as cell-edge segments (stair-stepped at
  4-8 px) plus the name at the centre (`region_footprints`). Rebuilt at most every 150 ms while panning. Box "Regions" on the map (on by default).
- **Advanced fold**: `Spec.adv` (new schema flag, `.adv()` builder). 68 rows marked (terrain noise maths, surface noise, height spans / offsets,
  decoration y-ranges, zooms, gaps). The fold opens by itself when a row inside changed, has a problem or is a search hit; its tooltip adds
  "Setting: <path>". Only the generated `Fields` sections fold; list editors are unchanged. Layer panels already had their own Advanced.
- **Label audit**: labels were already plain; 28 tips that were only "Vanilla N." or "See the base" now say what the row does; two labels renamed
  (kernel -> neighbour). `schema::tests::labels_are_plain_tips_say_something_and_jargon_is_advanced` keeps it so.
- **Knob strips**: a `?` after the label of a number in a terrain layer; hover shows lower / now / higher (half / double the value, clamped to the
  range) as 3 pictures of what the layer adds, on a shared grey range, cached. Cave layers and non-layer rows have none (cheap version).
- **Problems**: detectors region rarer than 1 per 1000 km^2 (fix: chance), mask that hides everything (min > max, noise threshold > 1; fix: remove
  it), layer strength 0, every layer hidden, steep biome without a surface rule (fix: bare stone on slopes >= 0.9). Shown under the validator's
  issues in the Problems tab; the tab count includes them; the status bar badge still counts only validator issues.
- **Tour**: 6 steps, card at the lower right, state saved under `studio-tour`; starts only on a first start by hand (nothing saved and the start
  screen opened by the studio itself, never in MC_STUDIO_* runs). Help > Tour restarts. Picking a preset on step 1 moves on.
- Not built: F1-on-hover for the strip (F1 stays the shortcuts list), tool state in the saved layout, the Measure tool's section-cut hookup.
