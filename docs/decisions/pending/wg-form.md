# WG-FORM decisions (rock formations, PRESETS-2 3.5, slice 6)

- **Where the list lives.** Top-level `formations: [...]` of the gen config (not on a biome), because the filter names biomes itself and sea stacks
  stand in vanilla ocean biomes. Skipped when empty, so the document and the hash (vanilla `15e51225ee32624c`) are unchanged.
- **Order in the raw pass.** The spec said "before surfaces". Implemented AFTER the surface rules and BEFORE the strata: the surface pass would
  dress a stone stack with the biome's top block (grass on a sea stack, sand patches on a spire). A formation carries its own `top` dressing
  instead; a stone body in a strata biome still gets the biome's bands (strata run after). Only air and water cells are written, solid ground stays.
- **Ground and slope** come from the density grid of the chunk that holds the (4-block snapped) centre: highest solid block of the corner column,
  slope = largest step to the in-grid neighbour columns. Pure per candidate, cached; not exactly the final surface, so every body reaches `foot`
  blocks below the centre ground and fills only air/water (no floating pillars on cliffs unless the drop exceeds `foot`).
- **Filters** use `DistRange {min,max}` (like surface rules v2) rather than `[a,b]`. Sea stacks need the distance to LAND (they stand in water, ocean
  distance is 0), so the filter has `distance: [{to, min, max}]` besides `ocean_distance`; "near a cliff biome" = `to: {ids: [cliff]}`.
- **Boulders.** No `boulder` tree kind exists on main (WG-TREES has none), so boulders are a formation kind only (mossy cobble 48 default).
- **Strata material** is its own `Strata` value inside the formation (bands by world y, tilt, wobble, seeded shuffle), not a reference to a biome's.
- **Not done:** arches are simple (two legs and an elliptic bridge); no `exactness_fuzz` draw for formations (rush mode); no rarity-simulator row.
- No COMPAT bump: no block id, packet or world format change (config key only, server side).
