# WG-D1 height audit - decisions (2026-10-27)

- **Granularity:** one site = one source line (patterns that hit it are listed, the first sets the suggested change). 590 lines in 152
  files, 415 outside tests; PLAN section 0 estimated 200-300 "sites", which counts a multi-line construct once (a `y < 0 || y >= 256`
  guard is one site there, one line here, but `tree.rs` has ~12 near-identical guards).
- **Key:** (file, normalised code snippet, n-th occurrence), not the line number. `--check` fails only on NEW sites (and on a site in no
  category); a site that disappeared (fixed) is reported, never fails. Regenerate the file in the slice that fixes sites.
- **Scope:** `crates/**/*.rs` and `.wgsl`. Not scanned: Java probes, Python tools, `docs/`. The shaders have no height literals today.
- **What is deliberately NOT a site:** `y & 15` / `y << 4` (section-local index, correct for signed y), `sy * 16` (section to block y),
  colour channels, texture sizes, block / item ids, 2D pixel coordinates, the per-section 2048 / 4096 nibble and block arrays,
  16x16 column arrays (biomes, 256-entry xz tables; only their VALUE type is a site when it is u8).
- **Lower bounds:** `y < 0`, `y > 0`, `y >= 1` count (negative y becomes legal), including the many `while y > 0` scans.
- **Categories by path** (first rule in `CATEGORY_RULES`); `#[cfg(test)]` code, `tests/`, `examples/`, `bin/` and `*_tests.rs` are
  "tools / tests"; `packet-mask` is always "network protocol". Dragon / dimension / portal code is "game logic".
- **Allowlist** `HEIGHT_ALLOW.txt`: 42 rules, each read against the lines it removes (whole crates with no world y: mc-jvm, mc-golden,
  launcher; the GL emulation layer; icons; Perlin tables; map-item pixels).
- **False-positive rate:** hand-reviewed all non-test lines of generation, game logic, lighting, accessors, storage, protocol, client and
  renderer plus a random 8 per category (64 total): 3 not real sites (two test fixtures, one call to `column_height`), about 5 %.
- **Recall:** a second pass listed every remaining 255 / 256 / 128 / 127 / -64 literal outside tests (477 lines) and added the patterns
  for what was missed (`.min(256)`, tail literals, `let (x, z, y) = .. & 255`, `idx += 128`, `next_int_bounded(128)`, slot grid
  `count_x * 16`, Vulkan region / octree cells). What is still invisible: a height that arrives only through a variable
  (`let h = 256; ... h`), and `<= 15` section bounds written without a section-like identifier.
- **Test `test_height_audit.py`:** the repo-wide `--check` runs inside it only with `HEIGHT_AUDIT_REAL=1` (15 s, and it would fail every
  lane that adds a site before its land); run `height_audit.py --check` before a D slice lands.
