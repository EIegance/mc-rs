# INST-2 decisions (Server Manager "Builds" page + HTTP update host)
- Code: crates/server-manager `builds.rs` (store, publish, prune), `build_host.rs` (HTTP), `ui_builds.rs` (page, settings, firewall); left panel button "Builds...".
- Source: INST-1 writes the signed suite folder NEXT TO the zip (`dist/suite-<version>-<commit8>/`), not inside it. "Choose zip..." therefore maps
  `mc164-rust-personal-v<ver>-<c8>.zip` to the sibling `suite-<ver>-<c8>` folder (error if missing); nothing is extracted. Default source = newest
  `dist/suite-*` (by manifest mtime) next to / above the manager or the cwd, or `source_dir` in `builds-settings.json`.
- Store: `published/blobs/<sha256>` (shared), `published/versions/<version>-<commit8>/manifest.{json,sig}`, `published/current.txt`. Publish verifies the
  signature with the embedded public key, size + sha256 of every new blob, makes the version visible only after its blobs are in place, marks it current,
  keeps the newest 3 (by manifest `created`; the current one is always kept) and deletes blobs no kept version lists. "Make current" = rollback.
- Host: plain HTTP/1.1, GET + HEAD, one thread per connection (cap 64), `Connection: close`, single `Range` (206 / 416; multi-range or bad syntax = whole file).
  File names are only 64 lowercase hex digits looked up in `blobs/` (no percent-decoding, no path joins). `/setup.exe` serves `published/setup.exe` if
  INST-4 puts one there, else 404. `/` is a one-line text. Any blob in the store is served (also of the older kept versions).
- Settings: `builds-settings.json` next to the manager: `port` (25580, min 1024), `start_with_manager` (default off), `source_dir`. Binds 0.0.0.0.
- Firewall: the existing flow with its own answer file (`firewall-builds.json`) for the manager's own exe: dialog + UAC when the host starts and no
  allow rule exists; never silent.
- Not added: access key (user decision), https, chunked, rate limits per IP. COMPAT not bumped (no game packet / block / world change).
