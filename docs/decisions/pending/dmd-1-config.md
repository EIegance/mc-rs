## D-pending: DMD-1 - Dynamic Mob Difficulty config, curves, file and plumbing (inert)

**What.** `mc_core::dmd_ext` (`config.rs`: `DmdConfig`, the `KEYS` table of 46 documented keys, `parse_report`, `to_text`,
validation; `curve.rs`: `Curve`, `bonus`, `Unlocks::for_level`; `state.rs`: `DmdWorld`), `World.dmd: Option<Box<DmdWorld>>`
(None = vanilla), `Server::set_mob_difficulty`, `HostConfig.mob_difficulty`, the `mob-difficulty` server property (read only when
the file has it, never written back: an off server's `server.properties` stays byte-identical, as `enchanting-rework`),
`mc_server::dmd_config_file` (`load_or_create`, `read_only`, `set_key_line`), the single-player `mob_difficulty` extension option
and the registry row. Nothing reads the config yet (DMD-2 attaches it to mobs).

**Why / choices.**
- The curve is the design's `max * x / (x + half)`, IEEE `+ - * /` only.
- The file is written with a comment above every key (`KEYS` is the single source: comment lines, tooltip = first line, default).
  Missing keys are appended WITH their comment; `set_key_line` rewrites only the last `key=` line (temp file + rename).
- Registry: ONE row, Gameplay `mob_difficulty` with `.integrated("mob-difficulty")`, like `enchanting_rework`. The design's second,
  dedicated Server row would repeat the server key `mob-difficulty` and fail `dependencies_and_server_keys_are_consistent`
  (server keys are unique), so `server_keys()` already lists it through the integrated row; the Server Manager reads that row's hint.
  `server-manager/props.rs` gets the matching `ext("mob-difficulty", ...)` row (its registry-sync test requires it).
- Floats print in Rust's shortest form, so `damage.max` is `0.5` (design: `0.50`) and the block distances print `16.0`, `32.0`, `0.0`.

**Design table typos found (the formula governs, tests pin the formula).** Detection at level 45 is +8.9 blocks (table 7.9) and at
200 is +14.4 (table 14.5); the damage gain per level at 60 is 0.183 % (text 0.19 %).

**Alternatives.** A second Server-page row (above, rejected); writing `mob-difficulty=false` into `server.properties` (design 1.2
says "written with its default"; rejected for the byte-identical-off rule and the ENCH precedent).

**Evidence.** `dmd_ext` unit tests (defaults golden `crates/mc-core/tests/dmd_config_defaults.properties`, round trips, comment above
every key, tooltip rules, bad values with line numbers, curve bits, monotonic and `< max` up to 10^6, unlocks at 19/20 ... 44/45),
`dmd_config_file` tests (create, append-with-comments, invalid, byte-preserving `set_key_line`), settings and registry tests.
