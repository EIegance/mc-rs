# Cross build of the player programs on the GCP VM (2026-11-07)
Why: the user's PC is for GPU work only (2026-11-06), so `package_personal.py` no longer runs cargo on it.
- Target `x86_64-pc-windows-gnu` + `mingw-w64` (apt, win32-threads variant: no libwinpthread / libgcc DLL needed). cargo-xwin not used (Microsoft licence).
- `package_personal.py` builds through `cross_build.py` by default (VM build, fetch to `target/cross/<profile>/`); `--no-build` packs the last fetch; `--local-build` keeps the old MSVC path. A fetch must be of HEAD, clean, same VERSION, else exit 2 (`--no-bump` only warns).
- No vcruntime DLLs are packed for the cross build (nothing imports them).
- winresource moved from `[target.'cfg(windows)'.build-dependencies]` to `[build-dependencies]` in six crates so a Linux host embeds the icon; `icon.rs` no longer has a host-`cfg` split.
- The user's `.gib/icons` PNGs are copied to the VM (own art, not Mojang). Say if you prefer icon-less cross builds (`--no-icons`).
- DWARF stripped by default (MSVC kept it in a PDB that was never shipped).
## Risks
- libm: mingw uses msvcrt.dll's math, MSVC used UCRT. Ported game code uses its own Java-math, so the oracle tests should not care, but a 1-ulp difference in a plain `f64::sin/powf` use is possible. No oracle run was done on the cross binaries.
- The installer exe, launcher and Server Manager are also cross-built: only the client + server were smoke-tested.
- `package_friend.py` and `tools/build-test.bat` (it calls package_personal, so it now cross-builds) - `package_friend.py` still builds locally.
