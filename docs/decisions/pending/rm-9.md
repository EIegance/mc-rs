# RM-9: remote Linux manager tested end to end (2026-11-27)

Tested: real Ubuntu 24.04 VPS (Akamai/Linode, 4 vCPU 15 GB, ufw on, no cloud firewall), plus Debian 12 and Fedora 43 (firewalld) containers. Manager = the real Windows exe
(background window, driven by `MC_MANAGER_CTL`, see `crates/server-manager/src/ctl.rs`) and `rm_selftest` (headless, `crates/server-manager/src/bin/rm_selftest.rs`, runs the checklist through the Manager's own `remote/*` + `files_ops` code).
Decisions (spec did not settle): the game jar is copied only when the dialog box is ticked (default on, shown only when the Manager finds client.jar); pairing again with an address that is listed replaces the row; `install` links `/usr/local/bin/mc-agent`.

## What a first-time user can trip over (for the guide)
- **Provider firewall / security group**: TCP **25590** (Manager) and **25565** (game, one port per extra server) must be open. `install` only opens the machine's own ufw / firewalld. Akamai had no cloud firewall by default; AWS, Oracle (also iptables inside the image), GCP, Hetzner, Linode Cloud Firewall do: symptom = "Cannot reach ...: timed out" in the Add dialog.
- **Getting the file onto the VPS** (the plan's `curl` line is not in the dialog; it shows scp/WinSCP): from Windows `scp "C:\path\to\install\linux\mc-agent" user@IP:~/` then `chmod +x mc-agent && sudo ./mc-agent install`. The file in the install folder is called `mc-agent`, in `dist/` it is `mc-agent-<version>`. Windows 10/11 have `scp` in PowerShell.
- **sudo**: `install`, `pair`, `status`, `unpair`, `uninstall` all need `sudo` (state belongs to the `mc-agent` user). A normal user gets "run this with sudo". Before RM-9 `sudo mc-agent pair` said "command not found" (no PATH link): fixed.
- **Wrong distro / hardware**: x86-64 only. On an **ARM VPS** (Ampere, Graviton, Raspberry Pi) the file does not run ("Exec format error"); no ARM build exists. Needs **systemd** (Alpine, containers without systemd: refused with a message). musl-static, so any glibc/distro works; Ubuntu 24.04, Debian 12, Fedora 43 passed. Untested: RHEL-family with **SELinux enforcing** (may block running a binary from /var/lib; fix = `restorecon`/`chcon -t bin_t`), Docker/LXC without systemd.
- **RAM**: idle `mc_serve` = ~300 MB RSS, the agent itself ~1 MB (systemd status); a 1 GB VPS should fit a small server, 2 GB+ for players and backups (not measured under load).
- **Pair code**: valid 30 min, one use, dead after 10 wrong tries; the dialog says so. `install` prints a new code on every run (also a re-run = in-place upgrade; keys, pairs, servers kept; it restarts the agent and the servers).
- **IPv6**: the agent now listens on IPv4 and IPv6 (it was IPv4-only: the IPv6 address `install` prints did not work). The game server (`mc_serve`) is still IPv4-only.
- **Console shows `commands.players.list` style keys** unless the host has the game's `client.jar`: the Add dialog box "Copy the game's English console text" sends it once (before RM-9 nothing sent it at all); restart the server afterwards.
- A second server on the host (Host tab > New server) gets the next free port (25566...); its port must be opened in ufw/provider firewall by hand (`sudo ufw allow 25566/tcp`); `install` re-run opens all existing servers' ports.
- Manager closed or PC off: server, backups, crash restart, boot start all keep running on the host. "Kill" (Console) = intended stop, no auto restart; "Restart after a crash" off = crashed stays crashed.
- Unpairing: Host tab > Unpair (host forgets this PC) or `sudo mc-agent unpair --all`; the Manager then shows red "not paired" with a **Pair again...** button (new code). Offline unpair keeps the key on the host until `mc-agent unpair`.
- `uninstall --purge` asks for the host name (what `hostname` says, e.g. `localhost` on Akamai); it removes service, user, folder, PATH link, not firewall rules.

## Open (not done)
- No ARM build; no `curl` one-liner in the dialog; SELinux untested; `uninstall` does not remove its ufw/firewalld rules; rollback shows no success line (the Installed/Before that rows change); Content tab / restore / zip resume belong to RM-8.
