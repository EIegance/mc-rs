# bp-ice-dirt: packed ice (219) and coarse dirt (3:1), BP-15 (2026-11-16)

Two modern blocks, mainly for World Studio / world generation. Settings `bp_packed_ice` and `bp_coarse_dirt` (launcher Backports > New Blocks, default on, flag bits 24 / 25).

## Decisions (nothing in the spec settled these; the nearest option was taken)
1. **Packed ice material = dirt's** (`Material::Dirt`), not `Material::Ice`: 1.6.4's ice material is translucent (not a normal cube: torches, redstone, spawning
   differ) and 1.8 packed ice is a normal opaque cube. The pickaxe speeds are ice's (`tools::tool_rules_block(219) = 79`), the map colour is ice's (override in
   `world/maps.rs`), sounds are ice's (glass), hardness 0.5, blast resistance as ice (2.5 in 1.6.4 units), slipperiness 0.98.
2. **Fallback look without the 1.12.2 files**: `tint:light_blue:ice` / `sprite:dirt`. The atlas stays vanilla (the sprite name is an alias), so the tint is not applied:
   packed ice draws as the translucent-looking ice sprite in the opaque pass, coarse dirt as dirt. `backport_assets.py` brings the real files into personal builds.
3. **Coarse dirt is the metadata 1 of dirt** (item damage 1; item 3 gets subtypes only while the switch is on, like the wet sponge). Hoe: coarse -> dirt (3:0) only with
   air above and not from below, the hoe wears by 1. Switch off: everything is 1.6.4 (a dirt block with metadata 1 spreads grass, tills to farmland, drops plain dirt).
4. **Packed ice stand-in for a client below COMPAT 39 is ice (79)**; COMPAT 38 -> 39 (new block id, new flag bits).
5. **Studio**: block fields are numeric ids with a name label (no list picker exists). The label knows the backport names ("Packed Ice") and, where a metadata field
   sits beside the id (surface rule top / filler, formation block, strata, formation top), "Coarse Dirt" for 3:1. Formation "Dress the top" gained metadata fields
   (it had none, so coarse dirt could not be its top). The 3D preview draws packed ice as the ice tile as an opaque cube and coarse dirt as the dirt tile (flat colour greyer).
6. Not done (needs a user call): the structure foundation block whitelist (`mc-content` `valid_foundation_block`, vanilla ids only) and the custom tree soil / log / leaf
   fields still accept only what they accepted; both blocks are generatable everywhere the config validator's `is_generatable_block` is used.
