# vox-a5-8: hat / badge / face templates and loader (decisions)
- **File names follow the brief** (`hat_<profession>.png`, `badge_<level>.png`, `face_<variant>.png` flat in `Villagers/`), not ALPHA5.md 1.6 (`hats/<name>.png` + `looks.txt`): no
  config file; the name is the rule. Hats: all professions but unemployed / bandit / guard, plus `consul`.
- **Face pool = every `face_*.png` found**, picked by a hash of the entity id (stable per load, not per restart). Metadata index 19 (a `look` byte) is not sent yet; swap
  `VoxLook.salt` for it when it is.
- **Badge = the robe box (0,38) inflated 0.55** (the robe hides the body, so a badge on the body box would not show). Face = head + nose inflated 0.02. Hat = head box at 32,0 inflated 0.5.
- **No hat rim** (1.14 brim plane) and no CPU compositing: three extra boxes per villager in view, alpha-blended, no texture cache of composites (ALPHA5 planned 288).
- **Files are read from `<backports>/textures/entity/villager/vox/`, else `vendor-private/textures/Villagers/`**; scanned once per run (restart to see new files).
  `package_personal.py` copies them. No asset-manifest rows (a row demands its file; these are optional).
- Client setting `vox_looks` (Gameplay > Villagers, default on, live). Guard look (A5-2) is not on main: helmet-hides-hat is left to it (the hook is the `Kind::Villager` branch only).
- No `COMPAT` bump (no packet, block, item or world change).
