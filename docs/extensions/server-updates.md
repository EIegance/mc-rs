# SRV-UPDATE: client updates from the server (user 2026-10-29)

"Make it so Rust clients can receive updates needed to connect to the server, straight through the server IP and port. If there is a new
block and someone is on an older version, before they connect they can be prompted to download the update, and it can seamlessly update
their game."

Code: `crates/mc-update` (all the logic), `client/src/server_update.rs` (screens), `launcher/src/update_cli.rs` (the updater),
`mc-server/src/netio.rs` (the game port), `server-manager/src/client_update.rs` (the button), `tools/scripts/update_sign.py` (signing).

## The one rule

**A bundle is accepted only if its manifest is signed with the owner's ed25519 key.** The public key is baked into every build
(`crates/mc-update/update_pubkey.txt`, `include_str!`); a build without one (a dev build) refuses every update and does not even probe a
server. Nothing in the transport is trusted: the ping's announcement only decides what the multiplayer screen shows and what the downloader
asks for. Every file is then checked against the signed manifest's size and sha256. A hostile server can at worst waste a download.

## One-time setup (the owner, on the PC that builds)

```
python -I tools/scripts/update_sign.py keygen
```

Makes the key pair, keeps the private key at `%APPDATA%\mc-rs\update-signing.key` (never in the repo; `keygen` refuses to overwrite it), prints the
public key and writes it to `crates/mc-update/update_pubkey.txt` when that file is empty. **Commit that file and build again**: builds made before
it have no key and cannot take updates, so the first update-capable build has to be installed by hand. Lose the private key and no build out
there can ever be updated again (back it up). `package_personal.py` and `package_friend.py` then write `dist/update-<version>-<commit8>.mcu`
next to the zip (without the key they print how to make it and skip the bundle).

## Compat, not "newest"

A build has `mc_update::COMPAT` (a number in `crates/mc-update/src/lib.rs`; the signing script reads that line). **Bump it when a client must
update to play on a newer server**: a new block, a new or changed packet, a changed world format. The server announces its own compat; only a
client whose compat is lower is prompted, a newer client connects normally. The bundle's compat must be at least the server's and above the
client's (a replayed old bundle is refused). The display version (`VERSION`) plays no part in the decision.

## On the wire (the game port)

- **Server-list answer** (the `0xFE` ping, as 1.6 sends it): after the six vanilla fields the server adds `MCRSU1`, its compat, the bundle's
  version, its size in bytes and its sha256, each after a NUL. A vanilla client ignores them. Only when a servable bundle exists and the
  answer stays within the kick's 256 characters; otherwise the answer is byte-for-byte vanilla. The multiplayer screen shows
  "Update required (v0.7.1, 81 MB)" on the entry.
- **Download request** (before any handshake, on a fresh connection to the same port): `0xE5` (an id 1.6.4 does not use), version 1, the
  bundle's sha256, the offset (8 bytes). The server answers `[status][total size]` and the bytes from the offset (so a broken download resumes
  where the file ends), then closes. The connection is handed to a thread of its own; the game's tick is not involved. With the extension
  off, `0xE5` is a bad packet id, as in 1.6.4.
- **Server limits**: the bundle is chosen by hash among `<server dir>/updates/*.mcu` only (no path in the request), at most 200 MB, 8 MB/s per
  download, 2 downloads at a time per IP, 8 overall, 30 requests per IP per minute. The server serves only bundles whose manifest verifies against its
  own build's key and whose compat is at least its own; the newest by (compat, version, file time) is announced. It looks at the folder again
  every 30 seconds.

## Client flow

Multiplayer > join (list, double click, Direct Connect, `--connect`) with `update_from_servers` on and a key in the build:

1. A server-list ping (2.5 s at most) asks for the announcement. None, or the server's compat is not above ours: the vanilla connect goes on.
2. Otherwise a vanilla-styled screen: "This server needs a newer version of the game (v0.7.1). Download and install it now? (81 MB)"
   `[Update and rejoin]` `[Cancel]`.
3. A progress bar ("Downloading the update... 12.3 / 81.0 MB", Cancel). The part file is kept under `<game dir>/update-download/` so a
   cancelled or broken download resumes. When complete: sha256 of the file, then the manifest's signature, compat, every file's size and
   sha256, extracted into `<game dir>/update-staging/` (with `relaunch.json`: this client's command line and the server to rejoin). A pointer
   `update-pending` in the install folder says an update waits.
4. The client starts `mc-launcher.exe --apply-update <staging> --then-connect host:port` and exits.
5. The launcher (headless) checks the staging folder again, then swaps the files: each existing file is renamed to `<name>.old` (a running
   executable can be renamed on Windows), the new one moved in; any failure puts everything back. It starts the new `mc-client.exe` with
   the old command line plus `--connect host:port`, and ends. The log is `update-apply.log` in the install folder. The new client joins.
6. The launcher's own start installs an update that is waiting (when step 4 could not start the updater) and restarts itself. `.old` files that
   could not be deleted (running executables) are removed at the next start.

## What a bundle holds

`update-<version>-<commit8>.mcu` is a zip: `manifest.json` (format, version, commit, compat, files with size and sha256), `manifest.sig` (64 bytes
over the exact manifest bytes), `files/<name>`. Only our own binaries and the VC runtime DLLs they ship: `mc-client.exe`, `mc-launcher.exe`,
`mc-world-studio.exe` (personal build), `vcruntime140.dll`, `vcruntime140_1.dll`, `msvcp140.dll`. **Never a Mojang file** (no jar, sounds or
backport assets): the signing script refuses any other name, and the game refuses any name that is not one path component ending `.exe` or
`.dll`, whatever the signature says.

## Settings

| key | where | default |
|---|---|---|
| `update_from_servers` | client, Gameplay page | on |
| `serve-client-updates` | `server.properties` (Client Updates page of the manager) | true |

## Server operator (SRV-UPDATE-2: zero steps)

Installing the new build on the server PC is all there is. The packagers sign the bundle automatically (the private key in
`%APPDATA%/mc-rs/update-signing.key`; without it they still write the zip, print a loud banner and exit with code 3) and put it INSIDE the zip as
`updates/client-<version>.mcu` next to `mc_serve.exe`. `mc_serve` serves the newest valid signed bundle of its own install's `updates/` folder
and of `<server dir>/updates/`: the newest by (compat, version); on a tie the one in the server folder (the host's override) wins. It looks
again every 30 s, no restart. The Server Manager copies nothing by hand.

- **Manager card** (Console tab, top): "Client update: offering v0.6.23 (from this install) - 3 players updated", the switch **Offer it**
  (`serve-client-updates`; applies at the next server start) and **Add client update...** (the override; also on the Files tab).
- **Counter**: every completed download is added to `<server dir>/updates/downloads.json` ({version: count}) and logged
  (`[update] <ip> has downloaded 0.6.23 (N completed downloads of this version)`); the card reads that file.

## Players (SRV-UPDATE-2)

- The prompt has one primary button, **Update and rejoin**, and **Always update automatically** (an option button: the game has no checkbox
  widget; the choice is saved when they press Update). The persisted setting is `update_auto` (in `rust-extensions.txt` only: the Gameplay page is full; default off). With it on, a join
  that needs an update starts the download at once on the progress screen (Cancel works; the signature is checked as always).
- After the swap the game restarts and rejoins by itself (the test `the_updater_restarts_the_client_and_rejoins_the_server` runs the real
  updater with a stand-in client process).
- **Launcher**: the game remembers the server joined last (`last-server.txt` in its game folder). On Play (Rust build) the launcher pings that
  server (2.5 s at most); if it needs a newer game it asks "Update and play" / "Play without updating" (same checkbox, same `update_auto`), or
  with the setting on downloads at once. Then the updater installs and starts the new game as Play would have (no auto-join). Needs
  `update_from_servers` on and a build with the update key.

## Not done / next

- Backport assets (Mojang textures and sounds of the backports) are not fetched by the update; they stay where the install has them. Fetching
  them from Mojang in the launcher (the port of `tools/scripts/backport_assets.py`: version manifest, jar URL and sha1, extract the listed
  files, progress line) is the next step; until then a block whose assets are missing falls back to the vanilla look, as it already does.
- No delta updates (the whole bundle is sent); no "update to the server's exact version" for an older server than the client.

## Join by default (user 2026-11-16, settings-c)

The prompt and the download screen are gone. Joining a server that announces a newer build opens the connection at once; in the world a chat line says
"This server runs 0.7.x - update from the launcher." The server list no longer says "Update required". With "Always update automatically"
(`update_auto`) the signed bundle downloads in the background (checked and staged as before; a folder the player cannot write gets no download) and the
launcher installs it at its next start; a failed download is one more chat line. A failed in-game update (the launcher's `--apply-update`) starts the
old client again with `--update-failed "<reason>"`, shown on a screen over the title. `cleanup_old` renames a lone `X.exe.old` back to `X.exe`.
