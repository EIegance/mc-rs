# WG-A3: crate mc-worldgen-config (decisions)

- `GenConfig` and all its parts MOVED into `crates/mc-worldgen-config/src/types.rs` (serde derives, `deny_unknown_fields`); mc-core's
  `gen_config` re-exports them (`pub use mc_worldgen_config::*`), so existing paths work. Two things stay in mc-core because they need
  its types: `impl From<WorldGeneratorType> for BaseKind` and the free fn `gen_config::for_world(type)` (was `GenConfig::for_world`;
  callers in server.rs and mc-server host.rs updated). `GenConfig::vanilla` / `LayerConfig::vanilla` take `impl Into<BaseKind>`.
- `BiomeKind` moved too (`decorator_table.rs` and its generator script now `pub use` it). The crate keeps its own copy of the 23
  vanilla decorator rows (`vanilla.rs`); an mc-core unit test compares it with the oracle-checked `DECORATORS`.
- `BaseKind` = `vanilla-default` | `vanilla-large-biomes` | `vanilla-1-1` (plan names the first two; the third is the old 1.1 table).
- Document = `{format, name, base, <GenConfig keys>}`. Loading: migrate -> base preset as JSON -> lay the file over it (objects merge,
  lists replace, EXCEPT `decorators`, which merges by `biome` id) -> typed parse (unknown keys refused with serde's message) ->
  `validate`. `format` is required (a missing one is an error, not "current"); newer than 1 is refused.
- Hash = first 16 hex of SHA-256 over canonical compact JSON of `{format, generation keys}`; `name` and `base` are NOT hashed (the
  document is fully expanded, so they change no block). Hand-written SHA-256 (no new dependency). Vanilla pinned: `15e51225ee32624c`.
  Canonical: keys sorted by bytes, shortest round-trip floats (f32 fields print as f32), `-0.0` written `0.0`; serde_json
  `float_roundtrip` on. NaN / inf serialise as `null` and are refused by `validate` (validate before saving).
- Migrations: `MIGRATIONS: &[fn(&mut Map)]` empty (v1 is the first format); `from_value_with_migrations(value, first, table)` is tested
  with a fake v0.
- Validation ranges are mine (the spec lists examples only): everything that would hit `nextInt(0)`, an empty table, NaN or an
  absurd cost (zoom <= 10, octaves <= 32, attempts <= 10000, ore size <= 128). Linear ores need `min_y < max_y`; for the
  triangular ore (lapis) `min_y` is the centre and `max_y` the spread, so only `max_y >= 1` applies. All 23 vanilla ids need a
  decorator entry. Custom biome ids (>= 40) are accepted only via `Context.custom_biomes` (A4 fills it from `biome_ids.json`).
- Presets: `vanilla`, `vanilla-large-biomes`, `more-mountains` (extreme hills weight 4), `rare-diamonds` (size 4, y < 12),
  `wild-caves` (cave rarity 3). The plan names none; these are examples.
- Not done (A4): world folder, versions, server wiring, biome registry, Create World UI.
