# worldgen blend audit 1115: decisions (fixes #1-#8; #9 is on branch worktree-agent-a2a7015dc132a7fe9)

- **#5a (coordinator decision, user asleep): the Deep is pinned per chunk.** A stamped chunk's Deep always follows its stamp's version (the
  stamp is the pin); an UNSTAMPED old chunk gets `MCRS.DeepCfg` (`{V:1, Config:<version name hash>}`) the first time it is loaded in a world
  with stamps (the active version then) and its pristine Deep is made from that version's `deep` section for good. Older saves load (no key =
  pin on next load). New chunks use the active config through their stamp. A pin whose version cannot be run (unknown engine, version file
  missing) falls back to the active config.
- #5b: `ChunkSource` has its own `ConfigLoader` (set by `WorldGenSetup::apply` / `apply_blend`), so a stamped chunk's Deep no longer falls back to
  the active config when the blend context is `None` (frontier missing). Not done: blending of tunnels in the Deep (#5c), per the audit.
- #1: a chunk next to a TALLER old config is generated as tall as the old terrain needs (`blend_extent`, capped by the world top); the
  new config's own grid is extended upwards with its last row (air). A chunk that turns out not to blend is cut back to the plain height
  (blocks and meta plane), so far chunks stay byte-identical to the plain generator.
- #2: `BlendSummary::from_chunk` starts above the real height map for chunks with bands; `read_chunk_from_disk` parses the high band. The
  blend side-file format is 3 (old caches are rebuilt).
- #3: `add_version` and `publish_worldgen` compare by identity (`matches_stored_hash`), not by today's hash only.
- #4: the lock's `applied_worldgen` now holds the pack's world gen CONFIG hash (a file sha written by an older build is still accepted).
  Removing a pack (not disabling it: disabling is how the earlier pack comes back, 2026-11-14 wish) marks the new source as applied when
  nothing was pending. An update that leaves the world gen part unchanged is no longer pending.
- #7: activating a version on a world without chunks writes `frontier/vNNNN.none`; status `NothingOlder` is fine (no "re-take" warning, no
  forced save on publish) and `ensure_frontier` skips it (the chunks the version made itself are not old ones). `retake_frontier` still works.
- #6: `ChunkSource.map_features` keeps the level flag; `switch_config` sets `place_structures = map_features && !beta`. The Nether's fortress
  flag (set when the Nether source is made) is not re-set by a live swap away from Beta: restart does it.
- #8: the Studio's blend mirror copies `stamps/` and `bounds.txt` and sets the world bounds (generator top). The live-server (admin socket)
  mirror still has no bounds: the protocol does not send them.
- `mc_update::COMPAT` not bumped: server-side data only (an optional chunk key and a marker file), no client/packet/block change.
