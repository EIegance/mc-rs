## D-pending: exe and window icons from the user's own art, read at build time

What: the four Windows programs (mc-launcher.exe, mc-client.exe, mc_serve.exe, mc-server-manager.exe) get the user's
icons as the executable resource and as the window icon. The art is `.gib/icons/mc-rs.<name>.icon.png` (256x256 RGBA).
`build-support/icon.rs` is included by each crate's build.rs (`#[path]`, one copy of the code):
- `MCRS_ICON_DIR` (or `<repo>/.gib/icons`, or the main checkout's for a worktree) holds the PNGs; `.gib/` is gitignored.
- no PNG: no `cfg(mcrs_window_icon)`, no icon resource; the build succeeds (AWS, CI, other machines).
- PNG: a 256x256 RGBA8 window icon in OUT_DIR (`include_bytes!` in the GUI code of launcher, server-manager and client;
  winit `with_window_icon`, egui `ViewportBuilder::with_icon`), and on a Windows target a 16..256 multi-size .ico
  (PNG entries, area-averaged with alpha weighting) embedded with winresource.

Why: the art is Minecraft-style and the user's own; it must not reach the repo (CLAUDE.md: game assets). Reading it
at build time keeps the repo clean while the PC packages (package_personal.py / package_friend.py) carry it.

Alternatives: the `ico` + `image` crates (heavier build deps; the PNG-in-ICO format is Vista+ and needs only `png`,
already in the lock); embedding the PNG bytes and decoding at run time (needs the decoder in each GUI crate; the
build-time decode keeps the run-time code to one `include_bytes!`); `embed-resource` (needs windres or rc.exe on
every host; winresource finds the Windows SDK's rc.exe).

Caveats: a git worktree has no `.gib/` of its own; its build finds the main checkout's through `git rev-parse
--git-common-dir`, or takes `MCRS_ICON_DIR`. A PNG that appears after a build is picked up on the next build.rs run
(a change to build.rs or the PNG, or a fresh build). mc_bot.exe (a second bin of mc-server) also gets the mc_serve icon,
since winresource links the resource into every bin of the package.
