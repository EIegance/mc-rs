# SRV-UPDATE decisions (builder, 2026-10-29)

Spec: the coordinator's brief (user 2026-10-29). Design: `docs/extensions/server-updates.md`.

- **Own ed25519 + SHA-512 code, no crate.** No ed25519 crate is in `Cargo.lock` and the VM build must not depend on a fetch; verification handles public
  data only, is checked against the RFC 8032 vectors and a signature made by `update_sign.py`. Signing in Rust exists only for tests (`test-signing`).
  Swap to `ed25519-dalek` later if a crate becomes available; the API (`verify(pub, msg, sig)`) is the only surface.
- **Public key at `crates/mc-update/update_pubkey.txt`**, not `crates/client/` (the server, launcher and manager read it too). Empty until the user runs
  `update_sign.py keygen`; until then no build accepts or serves an update.
- **Server announces its own compat, not the bundle's.** The bundle must have compat >= the server's (else it is not served) and > the client's.
- **The probe is a second connection** (a normal server-list ping, 2.5 s cap) at the start of every join, only with the setting on and a key in the build.
  A vanilla server answers it as it always does.
- **Download handled on its own thread** after `try_clone` of the socket (the listener drops its end), so the 20 Hz tick never sends megabytes.
- **Defaults**: `update_from_servers` on, `serve-client-updates` true (inert without a bundle in `updates/`; the folder is not created by the server).
- **Updater = the launcher** (`--apply-update`), not a separate exe; it applies with the OLD launcher code and renames itself to `.old` like any
  other file. The client records its command line and cwd in `relaunch.json`; the new client is started with it plus `--connect`.
- **Friend build bundle** holds client + launcher only; personal build adds world studio and the VC DLLs. `.mcu` is written only for Windows names.
- **Not done**: the Mojang backport-asset fetch in the launcher (next step, see the design doc); no delta updates.
- Open for the user: after `keygen` commit the pubkey file and rebuild; the first build with a key must be installed by hand.
