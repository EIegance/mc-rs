# compat-a (audit 1116 slice A: items 1, 2, 7, 8, 9)
- Invite-only: `Invite` byte in the village NBT, written only when on; a missing key is off. No VILLAGES_VERSION bump, no COMPAT bump.
- Seed-LOD stamp: hashes `WorldgenConfig::hash_input()` (the save-file hash text) instead of Debug. SAMPLER_VERSION stays 2 (already bumped on the
  LOD stack); the stamp value changes once on this branch (one last purge), then survives new default+skip config fields.
- VOX record that fails to parse (any reason) is kept raw in `vox_raw` and written back; `vox_adopt_loaded` still upgrades it when it parses later.
- Voice settings: a file of a newer format or unreadable is never overwritten (choices stay in memory for the run, one log line). Empty file is fine.
- Deep guard: `the_default_deep_and_cave_builder_are_pinned` pins JSON of `GenConfig::default().deep` (incl. its carvers) and `.carvers`.
- Item 8 (refuse-newer-world) unchanged, per the user's decision.
