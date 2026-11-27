# RM-5 Server Manager: remote Linux hosts (builder, 2026-11-26)

Plan `docs/extensions/remote-manager/PLAN.md` sections 4 and 7. Closest reading of the plan; change freely. No registry row (not a game setting),
`mc_update::COMPAT` not bumped (no game packet / id / format).

- **Keys.** `ProfileKey { host, name }` exists (`host.rs`), but the `App` maps stay `String`-keyed: a remote server is `@<host id>/<name>`
  (`ProfileKey::encode`; `valid_name` allows neither `@` nor `/`, a test pins it). Local code paths see exactly the names they always saw; a
  remote key never reaches `layout.profile_dir` (do_action / do_confirmed refuse it: "Not available for remote servers yet").
- **`Proc`** = `Local(ServerProcess) | Remote(RemoteProc)`. A remote server the agent reports alive gets an entry in `procs` (so header, Console and
  Players tabs are unchanged); closing the window stops only the local ones. The agent kills a stop that stays silent for 90 s itself (RM-2), so a
  remote `stop_overdue` is always false (no "keep waiting / kill" question); the header's Kill sends `server.kill`.
- **Mirror without hooks.** The six save sites are not touched: a save writes the cache file `<data>/remote/<host>/<server>/`, and the link thread
  finds the difference (every 400 ms) and pushes with `fs.text_put {if_sha256}`. Pull = `fs.text_get` of the known file names every 4 s (the plan's
  `fs.watch` is RM-3; swap it in later). The first pull of a server makes the host's copy the base (a stale cache file never overwrites the host; an
  edit made offline lives until the Manager closes). A refused edit (not a conflict) is not retried until the file changes again.
- **fs ops are RM-3's.** The tests put a thin `fs.text_get/put` front (plan shapes) in front of the real agent dispatcher; when RM-3 lands the real ones
  answer the same requests. `Conn` is not `Sync` (Receiver), so `shared.rs` wraps it in a mutex held only while a request is opened.
- **Manager key**: `<data>/remote/manager.key`, DPAPI-wrapped on Windows (hand-declared `CryptProtectData`, no new crate), plain 0600 file elsewhere.
  `hosts.json` as in the plan. Reconnect backoff 1, 2, 5, 10, 30 s; `Failed` (unpaired, version) retries every 30 s.
- **Left out of the dialog**: the "copy English console text" checkbox (`agent.put_lang_jar` is RM-3) and the hashed `curl` install line (RM-4's `/mc-agent`
  route); the "How to install" text names the WinSCP route. Host tab = status, address, key fingerprint, agent / build version, servers, Reconnect now,
  Unpair this PC (RM-7 adds updates, backups, paired PCs). Worlds / Content / Files tabs say "Not available for remote servers yet" (RM-6 / RM-7).
- **Test**: shell-script server program (`fake_serve` is a bin of another crate, no `CARGO_BIN_EXE`); the daemon tests run one at a time (ETXTBSY).
