# settings-fix-1122 (audit U:/mcwt/reports/settings-audit-1122.md, P1-P3)

- P1 defaults version: each parameter file (`villagers.properties`, `enchanting-rework.properties`, `mob-difficulty.properties`) carries
  `# defaults-version=N` (new files: right after the header, N = 2; a migrated old file gets the line at its END so its text stays as it was). A file without the line counts as version 1. On load, after the file parses,
  every key listed in `OLD_DEFAULTS` (`(key, old default, version that introduced the new one)`) whose value still equals the old default
  (numeric compare, `0.40` = `0.4`) becomes the new default and the version line is stamped. Values the user changed stay. An invalid file is
  refused with its own line numbers and left untouched (the stamp is written only after a good parse). Unknown-key notes now count the stamped line.
  Table: VOX has guard.go-home-health 0.4->0.25, rank.aura-retreat 0.25->0.15, growth.baby-ticks 48000->54000; enchanting and DMD tables are
  empty (no default of theirs changed; the version line is there for the next change). To change a default later: edit the schema, add a row,
  raise `DEFAULTS_VERSION`. A value the user deliberately set to an old default cannot be told from an untouched one (accepted).
- P2: the render-scale (`world`) and MSAA targets are retired through `Device::retire` after `TAAU_IDLE_FRAMES` (120) frames in a row without
  being wanted (same delay as the TAAU history), never while the frame being recorded used them. Not instant, so a quick off/on toggle does not
  re-allocate. No GPU run here (VM only): the idle counting is unit-tested, the release path mirrors the TAAU one.
- P3: `smooth_skies` in REMOVED_KEYS. "Applies to the next world" compares against the words of the last world or connection opened in this run
  (`settings_screens::world_applied`, called by `host_config` and the connection start; a no-op in unit tests); restart rows still compare against
  the start. `.needs(...)` on the split/Deep mob caps, light overlay, sorting, mouse tweaks and orbit sub-rows (greys only).
- `craft-shift-into-grid` (audit #7): NOT added as a registry row. SETTINGS-C (user 2026-11-16) made Shift-Click to Grid the player's own
  choice with no server key, and `settings_registry_tests::the_client_choice_and_the_worlds_choice_are_routed_apart` pins "no server switch".
  The hidden server read (`settings.rs`, `craft-shift-into-grid=false` opts a dedicated server out) is unchanged. If the user wants it gone
  (always serve) or shown in the Server Manager, say so: either is a few lines plus that test and `settings.rs:844`.
- Villager sound sliders read `effective()`, so `MC_OPT_SOUND_VILLAGER_*` overrides work.
- Not touched: `vox_looks` row (waiting for the user).
