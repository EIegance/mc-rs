#!/usr/bin/env python3
"""
package_personal.py - a ready-to-run zip of the Rust client, launcher and server for the user's OWN second PC.

Unlike package_friend.py, it bundles the user's own 1.6.4 client.jar and sound assets, so the other PC needs no
Minecraft install. That makes it personal use only: never share, upload or commit the zip (it contains Mojang files).
The zip goes to dist/, which is gitignored.

Usage: python -I tools/scripts/package_personal.py [--no-build]
"""
import argparse
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REL = ROOT / "target" / "release"
GAME = ROOT / "vendor-private" / "1.6.4"
SYS32 = Path("C:/Windows/System32")

PLAY_BAT = r"""@echo off
rem Starts the Rust 1.6.4 client. Multiplayer > Direct Connect > the host's address (e.g. 203.0.113.5:25565).
cd /d "%~dp0"
set /p NAME=Username (offline, any name):
if "%NAME%"=="" set NAME=Player
start "" mc-client.exe --jar "vendor-private\1.6.4\client.jar" --gameDir "game" --username "%NAME%"
"""

HOST_BAT = r"""@echo off
rem Hosts a Rust server (port 52047 by default: forward TCP 52047 on the router for internet play; change PORT below).
rem Console commands: stop, save-all, op <name>, whitelist add <name>, ... (vanilla 1.6.4 commands)
cd /d "%~dp0"
if not exist server mkdir server
set PORT=52047
mc_serve.exe --host 0.0.0.0 --port %PORT% --world "server\world" --files "server" --jar "vendor-private\1.6.4\client.jar"
pause
"""

README = """Minecraft 1.6.4 Rust port - personal test build (contains your own game files: do not share)

Join a server:   double-click play.bat, enter a name, then Multiplayer > Direct Connect > host:port
Host a server:   double-click host-server.bat (port 52047; Windows Firewall: allow mc_serve; for internet play forward
                 TCP 52047 on the router; whitelist: type "whitelist on" and "whitelist add NAME" in its console)
Launcher:        mc-launcher.exe - starts on the "Rust port" build (the Java builds are not in this package). It finds
                 mc-client.exe next to itself and the game files in vendor-private\\; its data goes to the "run" folder.
                 Settings has the checkbox "Performance layer (multithreaded; same game behaviour)", on by default;
                 off starts the client with MC_PERF_LAYER=0 (one thread, as the faithful core). For play.bat and
                 host-server.bat set MC_PERF_LAYER=0 yourself to turn the layer off.

Saves and options go to the "game" folder next to play.bat.
"""


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    a = ap.parse_args(argv)
    if not a.no_build:
        sys.path.insert(0, str(ROOT / "tools" / "scripts"))
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "launcher", "-p", "mc-server",
                        "--features", "mc-server/perf-layer,client/perf-layer"],
                       cwd=ROOT, env=env, check=True)
    rev = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    out = ROOT / "dist" / f"mc164-rust-personal-{rev}.zip"
    out.parent.mkdir(exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for exe in ("mc-client.exe", "mc-launcher.exe", "mc_serve.exe"):
            # a newer copy from a side target dir wins (built there while the release exe was running / locked)
            alt = ROOT / "target" / "pkg" / "release" / exe
            src = alt if alt.is_file() and alt.stat().st_mtime > (REL / exe).stat().st_mtime else REL / exe
            z.write(src, f"MC-RS/{exe}")
        for dll in ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"):
            if (SYS32 / dll).is_file():
                z.write(SYS32 / dll, f"MC-RS/{dll}")
        # what the Rust port needs: the client jar (textures, models, lang), the version JSON (the launcher's root check)
        # and the sound assets; no Java builds (no libraries / natives / reference jars / JDK)
        z.write(GAME / "client.jar", "MC-RS/vendor-private/1.6.4/client.jar")
        z.write(GAME / "1.6.4.json", "MC-RS/vendor-private/1.6.4/1.6.4.json")
        legacy = GAME / "assets" / "virtual" / "legacy"
        for f in legacy.rglob("*"):
            if f.is_file():
                z.write(f, "MC-RS/vendor-private/1.6.4/assets/virtual/legacy/" + f.relative_to(legacy).as_posix())
        # the launcher's settings (run/launcher.json, missing fields take their defaults): start on the Rust build
        z.writestr("MC-RS/run/launcher.json", '{"build": "Rust", "perf_layer": true}\n')
        z.writestr("MC-RS/play.bat", PLAY_BAT.replace("\n", "\r\n"))
        z.writestr("MC-RS/host-server.bat", HOST_BAT.replace("\n", "\r\n"))
        z.writestr("MC-RS/README.txt", README.replace("\n", "\r\n"))
        z.writestr("MC-RS/VERSION", rev + "\n")
    print(f"[personal] {out} ({out.stat().st_size // (1 << 20)} MB) - personal use only, do not share")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
