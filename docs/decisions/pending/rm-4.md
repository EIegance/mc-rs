# RM-4: Linux build, signed Linux bundle, one install file, /mc-agent (decisions)

Spec: `docs/extensions/remote-manager/PLAN.md` sections 1, 5, 7. Branch `worktree-agent-ad91cf8abd26784ec`.

- **Platform field.** `bundle::Manifest.platform` (`windows` when absent, so every Windows manifest's signed bytes are unchanged; only a
  non-Windows manifest writes it). The plain readers (`open_verified`, `read_verified`, `stage`, `verify_manifest`) take Windows bundles
  only; the new `*_for(.., platform)` readers are what the agent (RM-2/RM-7) calls with `PLATFORM_LINUX`. So a game, `mc_serve` and the
  Manager's client-update page refuse a `.mcl` with `BadManifest`, after the signature check. `.mcl` is never scanned (`*.mcu` only).
- **COMPAT not bumped.** The bundle field is not a game packet, block, item or world format; a client never reads a `.mcl`.
- **Extra API in `bundle.rs` for RM-2/RM-7** (not in the plan's text): `extract_files` (hash-checked extraction, `stage` uses it too, sets no
  mode bits: the agent must `chmod +x`), `appended_bundle(path)` (the `.mcl` behind an agent ELF, via the trailer `u64 LE offset` +
  `MCRSAGT1`), `appended_range`, `Window`. `valid_linux_name` = `mc_serve` | `mc-agent`.
- **Without the mc-agent crate (RM-2 not landed):** `cross_build.linux_exes()` builds `mc_serve` only; `package_linux` writes a `.mcl` with
  `mc_serve` alone and no one-file (a printed NOTE). The moment `crates/mc-agent/Cargo.toml` exists the same code builds
  `--bin mc-agent` too, packs the one-file at `dist/mc-agent-<version>` and `MC-RS/linux/mc-agent` in the zip: no edit needed.
- **Cross build.** The Linux part runs in the same VM job after the Windows part (`--linux-only` / `--no-linux` flags; experiment builds with
  `--only`, `--pgo-gen` or `--out` skip it). musl-gcc compiles the C code, rustc links with its self-contained musl crt (default `cc`
  linker). No PGO, `RUSTFLAGS` unset for it. The job fails unless `file` says x86-64 + statically linked / static-pie and `readelf -d` has no
  NEEDED. Output `target/cross/<profile>/linux/` (+ its own `CROSS_BUILD.txt`; `package_personal` refuses a Linux build of another commit,
  like the Windows one; a missing one is only a warning).
- **Missing signing key** fails the package (like the `.mcu`), with the same loud banner.
- **`/mc-agent` route** reads the current signed manifest's `linux/mc-agent` entry and serves that blob (Range / HEAD like `/files/`);
  404 when nothing is published or the build predates the agent. The suite carries the file to every install (about 2x the agent size).
- Open: the plan's musl-vs-glibc speed check (instruction-count bench) is not part of this slice.
