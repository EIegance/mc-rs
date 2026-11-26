# RM-0: mc-host extraction (2026-11-26)

- `crates/mc-host` (lib, no eframe/egui/rfd) holds `console, worlds, launch, profiles, props, lists, layout`, moved with `git mv`
  (history kept) and unchanged, tests included. Deps: mc-settings, mc-update, serde, serde_json, zip (+ tempfile dev).
- `server-manager/src/main.rs`: the seven `mod` lines are replaced by `use mc_host::{console, launch, layout, lists, profiles, props, worlds};`
  at the crate root, so every `crate::console::...` path in the other modules still resolves.
- The Windows-only bits (`CommandExt::creation_flags` in console.rs / launch.rs) stay behind `cfg(windows)`; nothing else needed a cfg.
- Followed section 1 as written; nothing deviated. No `mc-settings` row, no COMPAT bump (no packet, id or format change).
- Not added: `[profile.release.package.mc-host] debug = 0` (the Manager has it; the moved code now builds with debug = 1 in release).
