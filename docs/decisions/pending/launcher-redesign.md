## D-pending: Launcher redesign - procedural classic look, Extensions page

**What.** The launcher (crates/launcher) gets a look in the style of the 2011-2014 minecraft.net site and a new page
layout. `theme.rs` draws everything: a dirt backdrop, a darkened stone header and status bar, a grass edge, square
bevelled buttons, and a generic 5x7 dot-matrix font for the logo, tabs and section titles. Textures are 16x16 (grass
16x6) images made at startup from a few colours and a fixed xorshift seed. Two looks: light content panel (default)
and dark (the game's own options-screen colours), switched in the status bar and stored as `launcher_dark` in
run/launcher.json. Pages: Play (profile, build, Play, the server, a closed "Launch options" section with memory and
port, the log), Profiles, Worlds, Extensions (new), NBT viewer. Extensions holds every non-vanilla option in
Gameplay / Graphics / Performance / Single-player world. Each option has a one-line description, and rarely used
options sit in closed sections. The old hover texts stay as they were.

**Why.** At the default size the old Play page could not show the Play button: 40 options sat above it. The user asked
for a light build, sorted settings, one Extensions page and the classic site's look. Repo rule: no game assets, so no
Mojang textures, logo or font.

**Alternatives.** Use the installed client.jar's dirt/stone textures and font at runtime. Not done: it adds jar
reading at startup, and the procedural look already fits. It could be added later with the procedural textures as the
fallback. A web view or embedded images were ruled out (size, startup time).

**Compatibility.** The `Settings` struct has `#[serde(default)]`, so an older launcher.json loads, and the new field
defaults to the light look. No setting moved or was renamed. `cargo test -p launcher`: 65 passed.

**Evidence.** `MC_LAUNCHER_SHOTS=<dir>` (shots.rs) saves every page and the time from `main` to the first frame.
Before/after screenshots are in .gib/launcher-redesign/{before,after-light,after-dark}. The release exe is 9,430,528 B
before and 9,540,608 B after (+110 KB, +1.2 %, about 45 KB of that is the screenshot mode). Median main-to-first-frame:
225.7 ms before, 221.4 ms after (15 runs each, within noise).
