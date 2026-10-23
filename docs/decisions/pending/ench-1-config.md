## D-pending: ENCH-1: enchanting-rework configuration (inert plumbing)

What: `mc_core::ench_ext::config` (`EnchConfig`: 110 keys, `Default` = design section 7, `parse` / `parse_report` / `to_text` / `validate`),
`server.properties` key `enchanting-rework` (default off), `enchanting-rework.properties` (`mc_server::ench_config_file`), `HostConfig.enchanting_rework`
/ `Net.ench_config` (`Option<Arc<EnchConfig>>`, None = off), mc_serve + integrated plumbing, the Extensions row `enchanting_rework` (client
Single-Player World group, launcher row and file line, server manager Extensions tab). Nothing reads the config yet (ENCH-2..).

Decisions:
- Like every other extension key (`announce-achievements`, `share-skins`), `enchanting-rework` is read only when server.properties has it and is NOT
  written back, so the file an off server writes stays byte-identical to vanilla's (design 1.2 said "written with its default"; the off gate wins).
- `enchanting-rework.properties` is read / created only when the switch is on (an off server never creates the file). Missing file: written with a
  `#` header and every default. Existing file: its text is kept, missing keys are appended with their defaults. Unknown key: console note, ignored.
  Invalid value: all problems listed as `<file>: line N: key: reason`, mc_serve exits 1; the Rust client shows a message screen and does not open the world.
- Text form: canonical `to_text` = every key, sorted, `\n`, floats via Rust `{:?}` (shortest round trip, `2.0`); `bonus.eligible` in enchantment-id order.
  Parser is Java-properties-like (`=` or `:`, `#` / `!` comments, trimmed, last duplicate wins); no escapes or continuations (not needed).
- Ranges beyond design section 7 (chosen, all configurable later): ints in sane bounds (costs 0..1000, lapis 0..64, K 1..16, exponents 1..8, weights
  0..1e6), floats finite and <= 1e6 (growth bases in (1, 10]); cross rules: cost.min <= cost.max, bias.full-level > start-level, plus1 + plus2 <= 10000,
  every item class (helmet .. bow) keeps a positive weight total. Probabilities 0..10000 as specified.
- The defaults golden `crates/mc-core/tests/ench_config_defaults.properties` is pinned by the Rust test `defaults_text_is_the_golden` and compared
  with `tools/scripts/ench_sim.DEFAULTS` by `test_ench_sim.py::ConfigGoldenTest` (the iron/gold materials map to `iron_ingot` / `gold_ingot`).
- Client row text: the in-game ext file key `enchanting_rework` (on/off), When::NextWorld; the file for single player is `<game dir>/enchanting-rework.properties`.
  The launcher sample (`rust-extensions-sample.txt`) now has `enchanting_rework=on`.

Evidence: 21 new unit tests (config round trip / golden / unknown / invalid / cross rules, file create / append / refuse, settings, ext sample, rows).
