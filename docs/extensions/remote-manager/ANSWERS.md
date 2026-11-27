# Remote Linux server manager: the user's answers

Request (user 2026-11-26): "a lightweight linux server manager, that can be remoted to and managed through a windows gui, copy download edit
files and folders of the server, change settings, do restarts etc".

| Question | Answer | Date |
|---|---|---|
| Where does the Windows side live? | Inside the existing Server Manager (a remote Linux host; the same pages over the network, plus a Files page) | 2026-11-26 |
| How does the GUI connect? | Own encrypted port + a pair code shown at install (no SSH needed) | 2026-11-26 |
| First version scope | All four: console + start/stop/restart (auto-restart, start at boot); files and folders (browse, upload, download, folders as zip, edit text, copy, move, rename, delete); settings and worlds; updates (push a server build from Windows) and backups | 2026-11-26 |
| Servers per machine | "the potential for multiple is good but right now i only need one": design for several, the alpha's UI and tests target one | 2026-11-26 |
| Install | One file + `mc-agent install` (systemd service, starts at boot, prints the pair code); the file can also come from the update site | 2026-11-26 |
| Linux platforms | x86-64 only | 2026-11-26 |
| Access | Every paired PC has full control; unpair from the Manager or on the machine | 2026-11-26 |
| Default backup schedule | Not answered (user sent playtest notes instead): plan default, daily 04:00, keep 7, skipped when nobody played; changeable in the Host tab | 2026-11-26 |
| `mc-agent install` opens ufw | Not answered: plan default, yes when ufw is active (agent port 25590 + game port), says so | 2026-11-26 |
| Files page for local servers too | Not answered: plan default, one Files page for local and remote | 2026-11-26 |
| Who may manage a Linux host | LAN only for now (user 2026-11-27: "the linux server really only needs to be managed from a local ip, at least for now"): the agent accepts Manager connections from private source addresses only (10/8, 172.16/12, 192.168/16, 169.254/16, 127/8, 100.64/10 Tailscale/CGNAT; fc00::/7, fe80::/10, ::1; v4-mapped too), `remote_access = "lan"` by default; `sudo mc-agent install --allow-internet` or the Host tab switch "Manage from the internet" opens it. ufw: agent port from the private ranges only (any source in `any` mode); game port TCP + UDP (voice) for everyone | 2026-11-27 |
| A server that stays `crashed` after the crash-loop stop (L5 of the 2026-11-27 audit) | Retry once an hour by itself; a Host-tab switch "Retry crashed server hourly" (`retry_crashed_hourly`), default ON | 2026-11-27 |
