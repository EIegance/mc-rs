# Playtest 0.7.24

DRAFT, written before the build exists (from `git log 83a028f8e..origin/main` and the decision notes in `docs/decisions/pending/`). The coordinator
checks it against the final build before handing it over. New since 0.7.23. COMPAT stays 56: a 0.7.23 client can still join a 0.7.24 server (no kick).
The big one is the finished remote Linux server manager; the rest are the fixes of last night's audits and a few small features.
The guide `docs/guides/LINUX-SERVER.md` (and the `LINUX-SERVER.html` next to the agent file) describes every step below in full.

## Linux server manager (home Linux PC or a VPS; x86-64, Ubuntu / Debian / Fedora with systemd)
Use the same machine as for 0.7.23 if you still have it: copy the new `mc-agent` over and run `sudo ./mc-agent install` again (it keeps servers, worlds,
keys and pairs; it prints a new pair code you can ignore).
1. [ ] **Install output.** The summary has a `Managers:` line (`from the local network only ...`), a `Fingerprint:` line and a `Ports:` reminder. `mc-agent status` now works without the long path (`/usr/local/bin/mc-agent`). `ps -o user= -C mc-agent` still says `mc-agent`.
2. [ ] **LAN-only (default).** From the Manager on the home network everything works. Pairing from another network (phone hotspot, or a VPN that is not Tailscale) is refused with "This agent only accepts managers on its local network; on the Linux PC run `sudo mc-agent install --allow-internet` or switch it on the Host tab". A PC on Tailscale (100.64.x.x) is accepted without the switch.
3. [ ] **Internet switch.** Host tab > Remote access > **Manage from the internet** on: a Manager from outside connects (the firewall also needs `sudo ./mc-agent install --allow-internet`). Off again from the Manager on the home network works; from a Manager that is itself outside the box refuses ("would lock it out"). `sudo ./mc-agent install --lan-only` turns it off on the machine.
4. [ ] **Firewall.** With ufw on: `sudo ufw status` shows 25590/tcp only from the home ranges, and 25565 for tcp AND udp. With firewalld (Fedora) the install prints `firewalld:` lines. Voice chat reaches the server over UDP without a manual rule.
5. [ ] **Restore.** Worlds tab > a backup > **Restore...**: it asks first (date of the backup); with the server running it says it is stopped and started again. After it: the world is the backup's; the old world is still there as `<world>.before-restore-<date-time>` and **Delete** removes it. A damaged zip (edit one with a hex editor) is refused and nothing changes.
6. [ ] **Overwrite prompt.** Files tab: drag a file whose name already exists: Replace / Skip / Replace all / Cancel. A folder onto an existing folder merges.
7. [ ] **Resumable downloads.** Download a world folder (zip) and turn Wi-Fi off half way, back on: it continues instead of starting over. Cancel one: no `.part` file is left.
8. [ ] **Content tab** of a remote server works like the local one (add / remove a pack, undo). Change the pack in World Studio meanwhile: the tab says it re-read.
9. [ ] **New server** on the Host tab makes a second server on the next port (25566); `sudo ./mc-agent install` opens its port.
10. [ ] **Crash retry hourly.** Host tab: "Retry crashed server hourly" is on by default. Make the server crash 5 times in a row (it stops with `crashed`); after an hour it starts again by itself. With "Restart after a crash" off nothing is retried.
11. [ ] **Console text.** The Add dialog has a box "Copy the game's English console text"; ticked, the console shows readable lines instead of `commands.players.list`. After the host forgot this PC (`sudo mc-agent unpair --all`) the host shows a **Pair again...** button; pairing the same address replaces the row (no duplicate).
12. [ ] **Agent update.** Push a new build (Host tab > Push build, "Restart the servers now"): the agent restarts, the Manager reconnects, the servers come back. The old agent file stays as `/var/lib/mc-agent/bin/mc-agent.prev` for the trial; a failed update rolls back by itself (`mc-agent-rollback.service` exists in `systemctl list-unit-files`; not testable without a broken build).
13. [ ] **Guide.** Follow section 3 of the guide on a fresh machine (or just read it): are the lines the installer prints the ones the guide shows?

## Pause When Empty (dedicated server, default on)
- [ ] With nobody on for 5 minutes (set `pause-when-empty-seconds=30` in the Extensions tab / `server.properties` to test faster, restart) the Console prints `[pause] paused: nobody was on for ...` and the Manager header says **Paused (no players)**.
- [ ] While paused: the server still shows up in the multiplayer list with its MOTD and player count; `list` / `say` in the Console work.
- [ ] Join: the Console prints `[pause] resumed: a player is logging in`, the join is as fast as always, the world is as you left it (time did not pass).
- [ ] `top` on the Linux machine: an empty paused `mc_serve` is near 0 % CPU. 0 turns the feature off.
- [ ] A backup of a paused server still works.

## Mouse-button bindings
- [ ] Controls screen: every key (jump, sneak, sprint, zoom, push-to-talk, inventory sort, deposit, the hi-res screenshot key ...) can be set to a mouse button, shown as `Button N`. Try a side button for sprint and for zoom.
- [ ] Attack / use / pick block bound to other buttons or keys behaves like before. The default bindings are unchanged. Opening a screen or alt-tabbing while holding a bound button lets go of it.
- [ ] Vanilla container keys (drop, hotbar numbers) are still keyboard-only inside screens.

## LOD water
- [ ] Water and ice in the LOD are tiled once per block (no stretched blue smear). Far water (the column levels) is still, near water keeps its ripple. A frozen lake keeps its ice colour.
- [ ] Still open (next): tall grass look, leaf shading, grass tint.

## Settings and labels
- [ ] The Sound page says **Voice Volume**; the sky path option says **Sky Path**. Graphics options are not cut off.
- [ ] Performance > Diagnostics has **Relaunch on GPU Reset** (on) and, in the modern F3, a `VRAM: used/budget MB` line on the Vulkan renderer.
- [ ] Server Manager: Extensions / Properties tabs no longer list rows that have no screen (for example `sonar-block`). `docs/guides/PLAYER-GUIDE.md` no longer names removed options.

## Save safety (messages you may see)
- [ ] Server Manager: Backup or Duplicate of a world when the disk is nearly full refuses with "Not enough free disk space for the backup: about N MB are needed and M MB are free ...". Duplicate of a running server saves first.
- [ ] A broken player file (`players/<name>.dat`, damage it) lets that player in with a fresh character and keeps the old file as `<name>.dat.corrupt`.
- [ ] Nothing else should look different when the disk is fine.

## GPU reset, start failures, installer
- [ ] **Relaunch after a GPU reset** (hard to trigger): Win+Ctrl+Shift+B resets the graphics driver; the game should save, restart in the same world and say "The graphics driver was reset; the game restarted." Three resets within 10 minutes: the game runs on OpenGL for that run ("... the game now runs on OpenGL.").
- [ ] A start that crashed inside the graphics driver leaves `vk-init.guard` in the game folder; the next start uses OpenGL and the title screen says so (delete the file to try Vulkan again). Normal starts leave no such file.
- [ ] **Error boxes:** starting the launcher / Server Manager / World Studio / installer on a PC or session without a usable graphics driver (for example over a basic remote desktop) shows a message box naming the driver instead of closing silently.
- [ ] **Launcher:** a second launch focuses the first window instead of opening another; a missing game build says "This build is not available in this folder ... Choose the Rust port"; when the game exits with an error the Play page shows it.
- [ ] Updates: starting an update twice at once says another update is already running and touches nothing.

## Voice and sound
- [ ] Voice over a server whose UDP is blocked (leave UDP 25565 closed in the router) is no longer delayed behind chunk loading: you hear others at once through the TCP fallback.
- [ ] Many explosions / thunder at once: no sound dropout of the other sounds (priority sounds are capped at 28).

## Nether and dimensions
- [ ] Die in the Nether and respawn in the overworld (and portal both ways a few times): no "NullPointerException" lines in the game log, no missing terrain after arriving. (This was a night-soak finding.)

## Server and multiplayer robustness (no visible change expected)
- [ ] Ragdolls, villages with guards, a 0.7.22 or 0.7.23 client joining: nothing new breaks. Leaving and re-joining a server many times does not grow memory.

## Carried over from 0.7.23 (not checked yet)
- [ ] HDR on a real HDR screen: Calibrate HDR..., SDR gamma. Ragdoll from high into water (still not reproduced).

## Open questions for you (answer when you have time)
1. **Code signing:** sign the exes (and the installer) so Windows SmartScreen / antivirus stops warning? Needs a certificate (money, yearly). Today they are unsigned.
2. **wgpu fallback for the GUI apps** (launcher, Manager, Studio, installer): on a PC without a Vulkan / OpenGL 2 driver they show the error box and quit. A fallback renderer would make them start anywhere but adds a big dependency. Do we want it?
3. **HTTPS for the update host:** updates are signed, but the host serves plain HTTP (the client refuses https rather than downgrade). Use port 443 with a real certificate?
4. **Voice activation in menus:** in activation mode the microphone keeps sending while a menu, chat, the pause screen or an unfocused window is open. Add a Mute Microphone key and / or mute while paused / unfocused?
5. **Bluetooth headsets:** when the microphone opens, a Bluetooth headset drops to phone quality for everything. Leave it (documented), or make the microphone open only while push-to-talk is held / someone is near?
6. **GPU-reset relaunch default:** it is ON (3 resets in 10 minutes then OpenGL for that run). Keep ON?
