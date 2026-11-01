# Minecraft 1.6.4 RS: install, publish, update (one page)

Two PCs: the **main PC** builds and publishes, the **2nd PC** only installs and updates. The main PC's Server Manager is the update host
(`minecraft.boak.website:25580`). Design: `PLAN.md`.

## Main PC (once)
1. Run `dist\Minecraft-1.6.4-RS-Setup-<version>.exe` (the offline setup; `package_personal.py` writes it). Pick the folder (default
   `%LOCALAPPDATA%\Minecraft 1.6.4 RS`; `D:\Minecraft 1.6.4 RS` is offered; Program Files asks for administrator rights now and at every update).
   At the end the setup offers to import worlds and settings from an old portable folder.
2. Start the launcher, press **Server Manager**, open **Builds...**.
3. **Publish this build.** It defaults to the newest `dist\suite-<version>-<commit>` folder (next to the zip `package_personal.py` made). Check the
   signature line, then the version appears in the list as current. The files are kept in `<install>\data\published` (older versions: the last 3).
4. **Start hosting** (tick "Start with the manager" to have it always on). Port **25580**. The first start shows the Windows Firewall prompt: Allow
   (administrator rights, once).
5. Router: forward **TCP 25580** to the main PC's LAN address (give the PC a fixed LAN address first). `minecraft.boak.website` already points at the
   router's public address. Test from outside the LAN: `http://minecraft.boak.website:25580/` answers one line of text.
6. In the launcher, Updates tab, set the source to `localhost:25580`: the main PC runs exactly the published files.

## 2nd PC
1. Download `http://minecraft.boak.website:25580/setup.exe` (the small web setup, published together with the build) and run it. It downloads the whole
   suite from the main PC, so the main PC must be on and hosting. Windows may warn (SmartScreen: the setup is not code signed): More info, Run anyway.
2. Pick the folder, finish. Start the launcher from the Start menu or desktop shortcut. Updates tab: the source is `minecraft.boak.website:25580`.

## How updates flow
1. Main PC: build (`package_personal.py`), then Server Manager > Builds > **Publish this build**.
2. Any PC: the launcher checks at start and every 30 minutes (Updates tab, **Check now**). "Version X is available" with what's new appears on the Play page.
3. Press **Update**. Only changed files are downloaded; it waits until the game, Server Manager, World Studio and the dedicated server are closed.
   The launcher replaces itself last and restarts. Worlds and settings (`data\`) are never touched. A failed update puts everything back.
4. A Program Files install shows one Windows permission prompt per update (the files there need administrator rights); other folders never ask.

## If something is off
- "No update host answered": the main PC is off, hosting is stopped, or the router forward / firewall rule is missing (test `localhost:25580` on the main PC first).
- Moved from an older Server Manager: its published store and settings are moved into `data\` on the first start; nothing needs doing.
- Uninstall: Windows Settings > Apps > Minecraft 1.6.4 RS (asks before deleting `data\`, default keep).
