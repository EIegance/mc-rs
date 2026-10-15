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
Launcher:        mc-launcher.exe (all builds: "Rust port", and the original / named Java builds with the bundled Java 8)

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
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "launcher", "-p", "mc-server"],
                       cwd=ROOT, env=env, check=True)
    rev = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    out = ROOT / "dist" / f"mc164-rust-personal-{rev}.zip"
    out.parent.mkdir(exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for exe in ("mc-client.exe", "mc-launcher.exe", "mc_serve.exe"):
            z.write(REL / exe, f"MC-RS/{exe}")
        for dll in ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"):
            if (SYS32 / dll).is_file():
                z.write(SYS32 / dll, f"MC-RS/{dll}")
        # the complete game folder (client / server jars, libraries, natives, version JSON, assets): every launcher build
        for f in GAME.rglob("*"):
            if f.is_file():
                z.write(f, "MC-RS/vendor-private/1.6.4/" + f.relative_to(GAME).as_posix())
        # the launcher's Java builds: the named reference jars and the project's Java 8
        for side in ("client", "server"):
            j = ROOT / "reference" / "jars" / f"{side}-named.jar"
            if j.is_file():
                z.write(j, f"MC-RS/reference/jars/{side}-named.jar")
        jdk = ROOT / "tools" / "jdk" / "zulu8"
        for f in jdk.rglob("*"):
            if f.is_file():
                z.write(f, "MC-RS/tools/jdk/zulu8/" + f.relative_to(jdk).as_posix())
        z.writestr("MC-RS/play.bat", PLAY_BAT.replace("\n", "\r\n"))
        z.writestr("MC-RS/host-server.bat", HOST_BAT.replace("\n", "\r\n"))
        z.writestr("MC-RS/README.txt", README.replace("\n", "\r\n"))
        z.writestr("MC-RS/VERSION", rev + "\n")
    print(f"[personal] {out} ({out.stat().st_size // (1 << 20)} MB) - personal use only, do not share")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
