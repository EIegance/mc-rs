# Ruins are World Studio worldgen options, not server settings (user 2026-11-15)

- The settings `surface_ruins` / `deep_ruins` (server.properties `surface-ruins`, `deep-ruins`, in-game, Server Manager, single-player switch) are
  removed. Old files that still hold the keys load without a notice (ignored; `rust-extensions.txt` keeps the line verbatim like any unknown key).
- The flags live in the world gen config: `structures.surface_ruins` (new) and `deep.ruins` (existing), both default false = no ruins in a plain world
  (vanilla, or Deep / Tall without a pack). Studio: a checkbox on the Structures page and on the Deep page (schema rows; the rarity stays in the
  ruin's own data, there were no config knobs).
- Identity: `structures.surface_ruins: false` is stripped from the hash input and from `version_file_json` (like `deep.ruins: false`), so no
  fingerprint changes and a 0.7.12 build still opens the world. A version that enables a flag hashes apart; its ruins are made only in chunks it
  generates (stamp -> active config); frontier / blend untouched. Existing chunks are never changed.
- Per set, not per ruin type: one checkbox each for the surface set and the deep set (decision: closest to the spec's "per ruin type or per set"
  with the least new config surface; per-type flags can follow as `structures.ruin_*` keys with the same strip rule).
- BEHAVIOUR CHANGE for existing worlds: until 0.7.13 both settings defaulted ON server-wide, so the server MinecraftU generated ruins in new chunks.
  Now new chunks get them only if the active worldgen version enables them. Tell the user: Studio, open the world, Structures > "Surface ruins",
  Deep > "Deep ruins", publish; only chunks generated afterwards get them. Worlds whose first config already holds `deep.ruins: true` (made with the
  old default on) keep their Deep ruins: that is part of their version.
- Edge: with the flag off a saved ruin start whose pieces were not placed yet (a neighbouring chunk not generated) still finishes (the feature stays
  bound once it exists); a world loaded fresh under a ruin-less active version drops such pending starts (the Custom feature is not made).
- `tools/scripts/ruins_shots.py` no longer sets the keys; its world needs a config with the flags (a Studio version) to show ruins.
- `mc_update::COMPAT` not bumped: no packet / block / format change (an optional config key).
