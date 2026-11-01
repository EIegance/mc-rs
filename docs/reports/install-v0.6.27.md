# v0.6.27 - the first installer build

Files in `dist/`:
- `Minecraft-1.6.4-RS-Setup-0.6.27.exe` (148 MB) - offline installer, everything inside
- `Minecraft-1.6.4-RS-WebSetup-0.6.27.exe` (8.5 MB) - web setup, downloads from your Server Manager
- `suite-0.6.27-31575ae9\` - the published build the Server Manager serves
- `mc164-rust-personal-v0.6.27-31575ae9.zip` + `update-0.6.27-31575ae9.mcu` - the old portable zip and in-game update (compat 6)

Checks: every change passed its own Azure check; the screenshot pass is 414/414 on this commit; the last full test run
had 2 failures out of ~16,000 (a timing test now converted to CPU time, and an installer download-resume test that is
timing-sensitive under VM load - on the flaky list, being made deterministic).

## Main PC
1. Run `Minecraft-1.6.4-RS-Setup-0.6.27.exe`. Windows SmartScreen warns (the exe is not code-signed): **More info -> Run anyway**.
2. Pick the folder: LocalAppData (default), a drive root like `D:\Minecraft 1.6.4 RS`, or Program Files (asks for admin;
   in this build publishing from Program Files does not work yet - the fix is in the next build, so prefer a drive root).
3. Last page: tick what to import from your old portable installs (worlds, servers, options, screenshots). The old folders
   are only read.
4. Start **Minecraft 1.6.4 RS** (Start menu / desktop). The launcher has **Server Manager** and **World Studio** buttons and
   an **Updates** tab.

## Publish for your other PC
5. Launcher -> **Server Manager** -> **Builds...** -> **Publish** -> choose `dist\suite-0.6.27-31575ae9` (or the zip; it finds
   the folder next to it) -> start the host. Port **25580**; accept the firewall prompt.
6. Router: forward TCP **25580** to the main PC (minecraft.boak.website already points at it for the game server).

## Second PC
7. Open `http://minecraft.boak.website:25580/setup.exe`, run it (same SmartScreen step), install. Or copy the offline
   installer over once.

## Updates from now on
8. I build -> you Publish it in the Server Manager -> both launchers show it on the **Updates** tab (checked at start and
   every 30 min; the main PC uses localhost:25580) -> **Update** downloads only changed files and installs once the other
   apps are closed. The next build (mimalloc, raw singleplayer chunks, installer polish) will be the first one to try this.

Not tested on real Windows yet: the setup screens, shortcuts, uninstall entry, UAC, the Builds page UI. Tell me anything
that looks wrong.
