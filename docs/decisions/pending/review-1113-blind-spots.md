# Blind-spot review 2026-11-13 (Fable, read-only)

Scope: things no audit or QUEUE row tracks. Ranked by how much it hurts the user if ignored. Evidence was read, nothing was run.
Not verified: whether C:, D: and U: are separate physical disks; what an old build does with unknown block ids.

## 1. The binary the user plays is never run by any gate (M)
- Seen: `package_personal.py:17-18` ships cargo's `dist` profile (thin LTO, 1 codegen unit; `Cargo.toml:34-40`), cross-built on the
  VM for `x86_64-pc-windows-gnullvm` with llvm-mingw (`cross_build.py:40,95`). "tests, preland and screens keep the release profile".
  The 964 scene files compare against the original's OpenGL pictures (`screens.py:90-92` forces `gl`); 41 set Vulkan, the user's
  renderer. `docs/decisions/pending/cross-build.md:10-11` already says "No oracle run was done on the cross binaries" and "only the
  client + server were smoke-tested" (once); no QUEUE row followed. PGO/LTO (PERF-1113) widens the gap.
- Why: LTO / another toolchain / another libm is where unsafe-code UB and float differences show (render-vk, x87 model). A build can
  pass 422/422 and crash at start on the user's PC, or in the installer / launcher / Studio, which nothing launches.
- Next: a post-package smoke step in `package_personal.py`: unpack the zip to a temp dir, start the packed `mc_serve`, join with the
  packed client on Vulkan (background window), run N ticks + 3-5 Vulkan scenes, clean exit; `--selftest` exit 0 for launcher,
  manager, Studio, installer. Once per build: run the determinism / x87 tests against the cross binary on the VM (wine or the PC).

## 2. A player name is the whole identity, and ops are names (S-M)
- Seen: offline accounts only (`docs/HOSTING.md:4`); ops / whitelist / bans are name lists; `netio.rs:361` kicks the online player
  of the same name ("You logged in from another location"). `serve-52047.bat` binds 0.0.0.0, no whitelist. Query and the player
  list give the names. No token / pinning in `netio.rs`; nothing in docs or pending mentions impersonation.
- Why: anyone who reaches the port and types the user's name is op, holds the user's inventory and position, and kicks the user.
  The whitelist does not help (the names are known). One annoyed friend-of-a-friend can destroy the server world.
- Next: both ends are ours, so trust-on-first-use: the client makes a per-install secret, sends it in the MCRS login channel, the
  server pins name -> key hash (`players/<name>.key`); a mismatch is refused; console `resetkey NAME`. Setting row, default on.

## 3. No automatic world backup, while builds are alphas by design (S-M)
- Seen: backup is a manual button (`server-manager/src/main.rs:431`) and the one-time worldgen upgrade. Memory rules ask for
  code-first alphas with few tests, tested by the user on the real world. Chunk `FORMAT_VERSION` is still 2 from 2026-10-27
  (`chunk.rs:496`) although backports, villagers and the Deep added content since; `level.dat` carries no build stamp;
  `read_entity` returns None for an unknown id (`entity_nbt.rs:961`), so the next chunk save drops it.
- Why: a bad alpha (or going back to the previous build after one) can damage the long-lived world silently, and the only copy
  is whatever the user zipped by hand. The newer-format refusal only covers the chunk record, not new ids inside it.
- Next: stamp `level.dat` with version + COMPAT; on the first open by a different build, zip the world (keep the last N, off the
  tick thread); refuse or warn when the stamp is newer than the build. Same for single-player worlds. Timed backups in the manager.

## 4. State that exists once, outside git (S)
- Seen: `update-signing.key` only in `%APPDATA%\mc-rs` ("Lose the private key and no build out there can update",
  `server-updates.md:25`); no rotation, no backup step. 57 memory files (the user's rules) only under `C:\Users\...\memory`.
  108 local branches not merged in main, origin has 4 branches: shelved experiments ("stay on their branch") and in-flight work
  (villager E1-E6, batch 3b) live on U: only. Also `U:/mcwt/reports` (the ledger PROGRESS points to), `vendor-private/`, the
  server world. Only the goldens have a backup script.
- Why: one disk failure or one wrong worktree cleanup (it happened once: memory "worktree junction deletion") loses weeks of
  agent work, and the key loss strands every installed build.
- Next: `backup_state.py` run at session end: memory dir + reports -> D: and a private `docs/memory-mirror/`; `git push origin`
  of unmerged branches under `refs/shelf/*`; the user copies the signing key to a USB stick / password manager once. Add a second
  accepted public key slot to mc-update before more builds are out (rotation needs it in the old builds).

## 5. The update host serves Mojang assets to anyone with the address (user call, S)
- Seen: `docs/extensions/installer/PLAN.md`: the suite includes "Minecraft assets, backport assets"; access "Anyone with the
  address (no key)"; plain HTTP, all interfaces, minecraft.boak.website. Decided 2026-10-31 as "for now only the user".
- Why: friends now get builds; the address will travel. That is public redistribution of Mojang files from the user's home IP,
  against the spirit of hard rule 2, and scanners find open ports. The transport is audited; the exposure decision is not revisited.
- Next: one questionnaire: an access key in the launcher's source address (server answers 404 without it), or an assets-free
  suite for other people. Also tell friends the setup exe is unsigned (SmartScreen) so they do not learn to click through warnings.

## 6. Every GPU fact comes from one RTX 4060 Ti (S)
- Seen: `gpu_gate.py` header: "the RTX 4060 Ti is all this PC has"; the iGPU target is a 4K proxy; VM runs use lavapipe.
  A GL fallback exists (`gfx_options.rs:2260`), so a failed Vulkan start is covered, a wrong picture or a driver crash is not.
- Why: friends on AMD / Intel drivers are the first real test of the Vulkan renderer; their reports will be "it looks wrong".
- Next: run the Vulkan scenes once with validation layers on in the build gate (the count of validation errors must be 0), and a
  launcher button "Make a report" (GPU, driver, settings, last flight record) a friend can send.

## 7. Repository litter (S, low)
- Seen: 1035 local branches, 116 worktrees, git warnings (`tmp_obj`, 93 prune-packable, garbage in a worktree ref dir), 150
  files in `docs/decisions/pending/`. `docs/CLOUD.md` is still titled for AWS / Oracle.
- Why: slow git, wrong-branch mistakes, and cleanup scripts that touch many worktrees are where the junction accident came from.
- Next: after item 4's shelf push, delete merged local branches in `clean_worktrees.py`; `git gc` when no agent runs.
