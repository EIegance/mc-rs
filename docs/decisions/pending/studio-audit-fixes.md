# studio-audit-fixes (Studio audit 1125: M1, M2, S1-S8)

Decisions where the audit left a choice:

- M1: "generation per page" = the page's content fingerprint (what `dirty()` already compares). A publish / apply carries the fingerprints taken
  at send time (`live::Gens`, `Out::Published(Gens)`, `PackPage::start_apply(.., Some(gens))`); on success `base_fp` is set to them, so any later
  edit (or a revert to the sent state) is decided by the same compare. The pack id a build fixes is part of the sent fingerprint
  (`PackPage::fingerprint_as`), and is now assigned when an Apply is sent (before: when its answer came).
- M2: the draft stores which pages owned their section (`owns`, structures/entities/loot/atmosphere); restore sets `from_pack` to that, not true.
  A draft file without the key owns nothing (safe). The pages' own `load_from_world` still sets `from_pack = true` (loading from a world is the
  user's choice there).
- S1: the draft keeps items one by one (`draft_entries`): an invalid item is left out alone (a half-typed entity itself is NOT in the draft: the
  pack format cannot hold an invalid item). A page set that holds items but no valid one, or a failed build, keeps the last good `pages.mcsp`.
- S2: Ctrl+Z / Ctrl+Y do nothing on Pack, Structures, Loot, Entities, Spawns, Textures, Stamps (message says so); Atmosphere keeps its own.
- S3: while the pack worker runs: no apply (menu, strip, Ctrl+S), no Activate previous, no Enable, Restore previous / Up / Down / On-Off /
  Remove of the world's packs are disabled.
- S4: `Live::send` returns false on a lost connection; callers say "Not connected" / "Not published"; `can_save` needs `Connected`.
- S5: the simulator stops after 300 ms (`SIM_BUDGET`) and says "Stopped after N of M rolls" (a worker with progress would be the bigger fix).
- S6: `checks.rs` keeps the apply / enable answers for 1 s per world folder (thread-local; cleared by every Studio write to the world).
- S7: `parse_seed` follows the game: no trim, `0` = none (the game makes a random seed), a note under the field for `0`.
- S8: when the connection comes up and the document has unsaved edits, the document stays (source becomes the server) and the "discard?" question
  offers the server's active version (`Action::LoadVersion`). No new App field.
