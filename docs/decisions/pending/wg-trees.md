# WG-TREES decisions (slice 7 of PRESETS-2)

- **Custom trees live beside the mix**: `decoration.custom_trees[]` (name, base, weight, parameters). Each joins the biome's tree mix with
  its `weight` after the vanilla `trees` entries (one `nextInt(total)` draw); a tree rule can name one (`tree`). Chosen over a name field
  on `TreeWeight` so no existing struct literal or document changes.
- **Defaults = vanilla**: absent parameter = the generator's own number. `mc-core/src/tree_custom.rs` is a parametrised copy of `tree.rs`
  (the vanilla generators are untouched except `LargeOakTreeFeature::custom` + visibility); `tests/wg_trees.rs` compares block-for-block and
  Random state over 10 000 seeds per base.
- **Big oak**: a custom big oak is a fresh instance per tree (vanilla keeps one per biome and with it the first tree's height); the
  vanilla `big_oak` entry keeps the quirk. Height capped at 5..16 so the branches stay inside the loaded population area.
- **Height of jungle / giant**: `height` is the total range; the generator picks `min..=max-2` first and adds 0..2 (vanilla's two draws).
- **Soil list**: replaces the grass/dirt test and keeps the ground block (vanilla turns it into dirt).
- **Tree line**: `min_y` / `max_y` (inclusive) judge the finished placement (ground a tree/patch stands on, or the attempt height); they drop
  attempts and never change the Random stream. `y_blend` = blocks inside the limit where the chance falls 100 % -> 0 at the limit (pure hash
  per column and world seed); `y_jitter` shifts both limits by value noise * amplitude. WG-SURF2 (`y_jitter` on surface rules) had not
  landed when this was written, so the rule uses the same `NoiseTerm` type and the same meaning; add `y_blend` there with this semantics.
- **Density noise**, **biomes**, **slope_max** (ground two blocks away on each side), **on** (block under the placement): pure conditions.
- **Cave floor**: `place: cave_floor` draws a height in `y` (default 5..60) for every feature, scans down at most 24 blocks to the first air
  over a solid block, requires ground surface >= 3 above, optional `lava_gap`. Allowed for trees, huge mushrooms, plants, mushrooms,
  pumpkins, melons, dead bushes. `region_core` of the spec waits for WG-REGION.
- **New shapes**: mega spruce, fallen log, dead tree are written for this slice (no vanilla twin, no oracle). Tall birch = birch with
  `height [8,12]`; shrub = `jungle_bush` with oak/spruce log and leaf blocks.
- **Melon** added as `FeatureKind::Melon`. **Boulder** is left out: it needs the 3.5 blob of WG-FORM.
- No COMPAT bump: config only, no block ids, packets or world format.
