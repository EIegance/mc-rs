# Playtest 0.7.23

New since 0.7.22. COMPAT 56: a 0.7.22 client can still join (no kick); it just lacks the new fixes and the new LOD data.
The big one is the remote Linux server manager (alpha). The rest are fixes for your 0.7.22 notes.

## Remote Linux server manager (alpha, needs a real x86-64 Linux VPS)
1. [ ] In the Server Manager: **Add Linux host... > How to install** and copy the command (or copy `dist/mc-agent-0.7.23` to the VPS, `chmod +x` it).
2. [ ] On the VPS (Ubuntu/Debian, root or sudo): run `sudo ./mc-agent-0.7.23 install`. It prints a **pair code**, the addresses and a fingerprint. `systemctl status mc-agent` is active; `ps -o user= -C mc-agent` says `mc-agent` (it never runs as root). If ufw is on, it opens port 25590 and the game port and says so.
3. [ ] Manager: Add Linux host with the VPS address, port 25590 and the code. The fingerprint matches `sudo mc-agent status`. A wrong code fails; after 10 wrong tries the code is dead (`sudo mc-agent pair` makes a new one).
4. [ ] The host and its server show in the list (if the Host tab says there's no server build, use **Push build** first). Start; the console shows the start; join from the game at `<vps>:25565`; type a command.
5. [ ] **Settings:** Properties: change `motd`, save, Restart; the server list shows the new MOTD. Change a switch on the Extensions tab; it lands in the VPS's `server.properties`.
6. [ ] **Files** (also the new Files page for your local servers): browse, upload a file and a folder (buttons or drag-and-drop), download a file and a world folder (zip), edit `ops.txt` and save, rename, copy/cut/paste, delete. Upload a big file, turn Wi-Fi off mid-way, back on: it resumes.
7. [ ] **Crash:** `sudo kill -9 $(pgrep mc_serve)`: the server comes back by itself within ~5 s.
8. [ ] **Reboot** the VPS: the Manager shows Reconnecting, then the server runs again without a click.
9. [ ] **Worlds:** sizes, back up now, download the backup, delete a world (refused while running).
10. [ ] **Host tab:** backup schedule (default daily 04:00, keep 7, skipped when nobody played), auto-restart / start-at-boot switches, paired PCs.
11. [ ] **Update:** make a new build; Host tab > Push build: the server restarts on the new version; Roll back works.
12. [ ] **Unpair** from the Host tab: re-adding needs a new code. Pair again, then `sudo mc-agent unpair --all` on the VPS: the Manager says this PC isn't paired any more.
13. [ ] Close the Manager for a day: the server keeps running, backups keep happening.
Known gaps in the alpha: no "restore backup" button (download + Files upload), no overwrite prompt on upload, zip downloads don't resume, the Content tab isn't remote yet.

## LOD (your 0.7.22 notes)
- [ ] **No gaps at the real-chunk border** when flying into new land or on a server (the test flight went from ~177 000 hole pixels to 44).
- [ ] **Deserts and snow far away** at their real brightness (no "all in shade" look); far snow shimmers much less. Far leaves are solid past ~45 blocks (less shimmer).
- [ ] **Coming back to a place** shows detailed LOD sooner (mesh cache on disk; it shares the LOD cache size).
- [ ] **DH-style far terrain:** past ~8 blocks of LOD detail the far land is drawn as exact-height columns (like Distant Horizons): no shattered stone faces, no boxes inside boxes, cleaner mountain slopes. Hard swap between detail levels. GPU on the mountain view 1.85 -> 1.01 ms. The farthest mountains (16-32-block columns) still look a bit blocky - tell us how much it bothers you.
- [ ] Still open (next): water texture tiling, tall grass look, leaf shading, grass tint, column tuning.

## Ragdoll
- [ ] Walk, then ragdoll: you fall over mid-stride with your momentum (no snap to standing). Mobs too.
- [ ] Getting up never leaves you stuck in the block below.
- [ ] Long falls: damage on every hard impact (bounces, slopes); a plain single landing = vanilla damage.
- [ ] Deep water: you can get up while floating; the body moves more calmly.
- [ ] Arms clip less; slightly heavier; quiet impact sounds by block.
- [ ] Ragdoll from high up into water: tell us if it still freezes above the water (not reproduced).

## HDR (still off by default)
- [ ] With HDR on, the normal picture now has SDR contrast (the washed-out look was an sRGB-vs-gamma-2.2 decode). Graphics > Shine has an "SDR gamma" choice (2.2 default, or sRGB).
- [ ] **Calibrate HDR...**: 1 Max Brightness (raise until the disc vanishes), 2 Paper White, 3 Shadows. Not yet checked on a real HDR screen - your test is the first.

## Bugs
- [ ] Chickens only flap when falling (Smooth Mob Movement kept every standing mob "airborne").
- [ ] Glass / stained glass under water keeps the water tint with Translucent Sorting off too.
