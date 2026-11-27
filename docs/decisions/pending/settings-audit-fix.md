# settings-audit-fix (user answers 2026-11-27; audit: settings-audit-1127.md)

- F1 light overlay: NO default change (red at 0, source Block). User: "users can use the slider to set the light level higher if a server is
  that way". Recorded in `docs/extensions/mob-caps-and-spawn-light.md` (last section). The hint stays.
- F7: `sound_voice` -> "Voice Volume" (also the test-only `Category::Voice` label), `sky_path` -> "Sky Path". Music stays. Both labels are no
  longer than the old ones, so no button width change. Not added: a test that no two shown rows share a label (many legitimate
  repeats across pages, "Voice Chat" in section headers, "Guards" pair); left out of scope.
- F2 (FP-A): `extension_rows` skips `Shown::FileOnly` rows; `find()` therefore no longer knows `sonar-block` (the Manager editor leaves an
  existing `sonar-block=` line alone as an unknown key). The coverage test exempts hidden keys.
- F4 (FP-B): server clamps ragdoll odds 0..10000 and max-pending-per-ip 0..100 (registry ranges). Tests: two named cases, not the
  table test over every slider row (the low-notch / file_div rows make a generic one fragile).
- F3 (FP-C): the generator learned `.ext/.store/.parent/.part_of`, and leaves `FileOnly` rows out of SETTINGS.md (a note names the count).
  `gen_settings_doc.py --check` runs in every preland mode as step `settings-doc` (pure Python, <1 s). A branch that changes the registry
  without regenerating the file now fails its preland; two branches that both regenerate conflict in SETTINGS.md (regenerate at the merge).
  PLAYER-GUIDE: dropped Chunk Fade-In, Fade Time (chunk), Terrain Fade-In, Uncapped FPS, Far Block Chips, Potion Swirls; sound table says
  Voice Volume. Not re-derived table by table from the registry.
- F9: tick_limit_to_view hint fixed. F5, F8: no action (audit).
