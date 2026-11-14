# User answers 2026-11-13 to the blind-spot review (`review-1113-blind-spots.md`)

- Finding 2, per-install identity key: **No.** Names stay the identity; the whitelist is the tool.
- Finding 3, world safety: **warn only.** Worlds are stamped with the build that saved them and a world from a NEWER build is warned about;
  no automatic backup zip (built as WORLD-STAMP, `world-stamp.md`).
- Finding 5, update host: **leave as is** (no access key, no assets-free suite for now).
- Vulkan validation layers in the gate: **no** (do not slow the lands).
- Packaged-build smoke test (finding 1): **in `package_personal.py` only, not in lands.** Not built yet (no row in this slice).
