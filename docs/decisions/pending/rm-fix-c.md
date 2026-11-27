# RM-FIX-C decisions (install / privilege, LAN-only)

- **Admin copy**: `install` copies the program (root-owned 0755, atomic rename) to `/usr/local/bin/mc-agent`, not a symlink to `bin/mc-agent`
  (that file belongs to the service user; sudo would run it as root = the audit's M1 escalation). `--no-systemd` layout: `<root>/usr-local-bin/mc-agent`.
  The agent's self-update replaces `bin/mc-agent` only: the admin copy (CLI: pair / unpair / status) keeps the version installed. Rerun `install` to refresh.
- **M1**: `pair` / `unpair` / `status` as root setgroups(0) / setgid / setuid to `mc-agent` first (seam `state::Privileges`, tested with a fake root); the
  old `chown_tree` / `hand_state_to_service_user` are gone. `install` stops a running unit first (the tree is the service's), then ends with
  `chown -R -h -P mc-agent:mc-agent -- <root>` (coreutils fts, no link followed).
- **Refusal on the wire**: no protocol version bump: the "chosen version" word 0xFFFF in the agent's 6-byte answer means `len u8, text` follows
  (`Error::Refused`, shown by the Manager as the host state / pairing error). The agent reads the 9-byte prelude first (clean FIN, no RST), on at most 8
  refusal threads at once (a flood from a refused range is closed silently past that); the refusal log line is rate-limited to one a minute.
  Old Managers see it as a handshake failure. `mc_update::COMPAT` not bumped (remote-manager protocol, not the game's).
- **Unparseable `remote_access` reads as `lan`** (fail closed); a config without the key (older install) is `lan` too.
- **Host tab switch** is live (`agent.access.set`, saved to config.json) but cannot touch ufw (the service is not root, ProtectSystem=strict): the tab says so.
  A Manager on a public address cannot switch the internet OFF (it would lock itself out): the agent answers `denied`.
- **Extra flag** `install --lan-only` (back to the default); a rerun of `install` without a flag keeps the config's choice.
- **ufw**: lan mode deletes `allow 25590/tcp` (older installs opened it to everyone) and adds `allow from <range> to any port 25590 proto tcp` for the 6 IPv4 + 2 IPv6 ranges
  (127/8 and ::1 are never filtered by ufw; harmless). Game port: TCP and UDP (voice relay shares the game port; `voice-port` of a profile is opened too).
- **Unit**: the audit's list plus `AmbientCapabilities=`; quoting for roots with spaces / `$` / `%`. Not added: `MemoryDenyWriteExecute`, `ProtectProc`.
- **Rollback fallback** (`mc-agent-rollback.service`, written / removed by install / uninstall): `OnFailure=` of the agent unit starts a oneshot that, when
  `state/update-trial.json` exists (not marked unarmed) and `bin/mc-agent.prev` exists, `mv`s the old program back, clears the trial and (`+` = privileged,
  fixed commands only) `systemctl reset-failed` + `--no-block restart`. It runs as the service user in the same sandbox, never as root on that tree.
  Measured on a real systemd (VM): `OnFailure=` fires on EVERY failure even with `Restart=always`, so no `StartLimit*` lines (the coordinator's idea): a tight
  limit would leave the host down after a transient boot problem. A failure with nothing to roll back exits 1 and restarts nothing. Verified: new agent =
  script that answers `--version` then exits 1 -> rolled back, agent listening again, trial cleared.
- **RM-9 preview merge**: the branch `rm-9` (not yet on main) is merged in to resolve cli.rs: its `/usr/local/bin/mc-agent` symlink to `bin/mc-agent` is
  replaced by the root-owned copy (a link to the service-writable file is the M1 escalation; an older link at that path is replaced); its firewalld ports
  follow the same LAN-only policy as ufw (rich rules per private range). If RM-9 changes before it lands, re-merge origin/main.

