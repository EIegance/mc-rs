mc164-rust - a private, unofficial remake of Minecraft Java 1.6.4 (work in progress)
=====================================================================================

This folder has four programs and no Minecraft files:
  mc-client.exe    the game client
  mc-launcher.exe  a small launcher (profiles / username, texture packs, worlds)
  mc_serve.exe     a server (only the host needs it)
  mc-server-manager.exe  runs servers from profiles with a live console (only the host needs it)
  VERSION          the build's version (v0.N.P) and commit; quote it when you report a problem

It is not made by or affiliated with Mojang or Microsoft. It contains none of their files: you need your
own copy of Minecraft 1.6.4, obtained through your own Minecraft account.

Requirements: 64-bit Windows 10/11, a graphics driver with OpenGL, and the Microsoft Visual C++
Redistributable 2015-2022 (x64). Most PCs already have it; if a program says VCRUNTIME140.dll is missing,
install "vc_redist.x64.exe" from Microsoft's website.


1. Install
----------
Unzip this folder anywhere you can write to, e.g. C:\Games\mc164-rust. Windows SmartScreen may warn that
the programs are unsigned ("More info" -> "Run anyway").


2. Get your own 1.6.4 game files
--------------------------------
In the official Minecraft Launcher: Installations -> New installation -> Version "release 1.6.4" -> Create,
then press Play on it once and close the game. That downloads, into %APPDATA%\.minecraft:
  versions\1.6.4\1.6.4.jar      the client jar (textures, fonts, languages)
  versions\1.6.4\1.6.4.json     the version file (only the launcher below needs it)
  assets\virtual\legacy\        the sounds and music (optional: without them the game is silent)


3. Point the game at your files
-------------------------------
Option A - start the client directly (simplest). Make a file play.bat in this folder with one line:

  mc-client.exe --jar "%APPDATA%\.minecraft\versions\1.6.4\1.6.4.jar" --gameDir "%~dp0game" --username YourName --user

  --jar      your own 1.6.4 client jar (any path; the file name does not matter)
  --gameDir  where options.txt, saves\ and resourcepacks\ go (here: a "game" folder next to play.bat)
  --username your name in multiplayer (offline account: the name is the identity, there is no password)
  --user     required for play: without it the client opens as a background test window (no focus, no mouse grab)

Sounds are found by themselves in %APPDATA%\.minecraft\assets\virtual\legacy (or in <gameDir>\assets\virtual\legacy).
If yours are elsewhere, set MC_ASSETS to the folder that contains "sound", e.g. add a line before the
mc-client line:  set MC_ASSETS=D:\Minecraft\assets\virtual\legacy

Option B - the launcher. It looks for a folder vendor-private\1.6.4 next to (or above) mc-launcher.exe:
  1. Create C:\Games\mc164-rust\vendor-private\1.6.4\
  2. Copy into it, from %APPDATA%\.minecraft\versions\1.6.4\:
       1.6.4.jar   renamed to   client.jar
       1.6.4.json  (keep the name)
  3. Start mc-launcher.exe. On the Profiles tab make a profile with your name; on the Play tab pick
     Build "Rust port" and press Play. (The other builds and "Start server" need a developer setup and will
     not work here.) The launcher keeps its data in a "run" folder next to vendor-private.


4. Join the host
----------------
Your host starts mc_serve.exe and sends you an address (an IP or name, maybe with ":port").
In the game: Multiplayer -> Direct Connect -> type the address exactly, e.g. 203.0.113.7 or
203.0.113.7:25570 (without a port, 25565 is used) -> Join Server. "Add Server" keeps it in the list.
The server is in offline mode: just use the name you started the client with.

You can also join with the real 1.6.4 from the official Minecraft Launcher, using the same address.


5. Known limitations
--------------------
- Work in progress. Something not ported yet shows "Not ported: ..." in single player (after five in a
  row the world pauses; P resumes). On the host's server it stops the server. The host's world is saved
  every 45 seconds and on "stop", so little is lost; reconnect after the host restarts it.
- The list of what is not ported is in the project's docs/NOT_PORTED.md (ask the host; the repository is
  private). The most common ones: some mobs and blocks (drops of hoppers, droppers, stained glass, ...),
  some enchanted items.
- Expected rough edges: frame-time stutter, darker shadows under overhangs, missing sounds, no F5 camera.
- Offline accounts only: it cannot join servers that require a Mojang / Microsoft login (online mode), and
  it never contacts those servers.
- Please do not pass this build on; the host made it for you personally.

6. Flight recorder (when something odd happens)
-----------------------------------------------
The game keeps the last 30 seconds in memory (every tick of the player, every packet, health changes, block placements, sounds,
frame times, the entities drawn with their light). When something odd happens - the game freezes, a block ends up where it should
not, players look too dark, a crash - hold F3 and press R while it is on the screen, or in the half minute after. The chat says
"Saved flight recorder: flight-<date>.txt". The file and a screenshot of that frame are in the "flight-recorder" folder inside the
game folder (the "game" folder next to play.bat; the launcher's Extensions page has a button "Open captures folder"). The game
also writes one by itself when it crashes. Send the .txt and the .png with a line on what you saw. It holds what you typed only as
"chat text left out", but chat lines from the server are in it.
Switch it off with MC_FLIGHT_RECORDER=0 (the launcher: Extensions > Flight recorder).
