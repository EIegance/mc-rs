## D-pending: backports of modern features - the shared design (plan 2026-10-28, `docs/extensions/backports/PLAN.md`)

- **Fixed ids, not per world**: backport blocks take ids 200..=231 (below 256: no `Add` nibble, `block_table::INDEX` already spans
  them), and non-block items take 2300..=2399. They are built-in content in one table (`crates/mc-backports`). The mod system's per-world
  allocator (M5) skips both ranges. Each world records the ids it uses in `<world>/mcrs/backports.json`, so a later renumbering can remap.
- **Launcher-only settings**: a new `Shown::Launcher`. The game lists only `Everywhere` rows; the launcher calls
  `launcher_page_settings`, which also lists `Launcher` rows. Only Modern Debug Screen and Modern Stats Screen are in game too.
- **mc-core defaults stay vanilla**: `Backports::default()` is all off. The settings default to on (the user's choice) only in
  `mc-settings`, so the oracle tests and the faithful core keep running 1.6.4.
- **Client follows server**: `MCRS|Ext` VERSION 2 = `[2][u32 flags]`. A client predicts vanilla for every bit its server leaves unset.
- **Assets**: a committed TSV manifest (dest, source jar/index/file, version, path, sha1, vanilla fallback, setting). The tool
  `backport_assets.py` extracts exactly those files to `vendor-private/backports/`, and only `package_personal.py` ships them. Atlas
  sprites are added only while their setting is on, as EXT-CTM does.
- **Behaviour reference**: the 1.21.7 client jar, decompiled with Mojang's published mappings into `reference/modern/1.21.7/` (never
  committed). Tests are unit tests of formulas and constants, each citing a reference line. No modern oracle captures.
- **Setting off with content in the world**: blocks stay and keep working; the switch stops recipes, creative entries and natural
  sources (pending the user's answer, plan question 12).
