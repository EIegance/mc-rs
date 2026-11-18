#!/usr/bin/env python3
"""
Launch Minecraft 1.6.4 client or dedicated server from one of three builds, always on JDK 8:

  original    Mojang's unmodified jars (the oracle)
  named       remapped jars (original bytecode, deobfuscated names)
  recompiled  our decompiled + patched + recompiled reference (reference/build/)

Usage:
  python -I tools/scripts/run_reference.py server [--variant V] [--port N] [--nogui]
  python -I tools/scripts/run_reference.py client [--variant V] [--username NAME] [--server HOST[:PORT]]

Each variant/side gets its own game directory under run/<side>-<variant>/. Servers are always set to
online-mode=false: this project uses offline accounts only (CLAUDE.md rule 5).
"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import setup_reference as s  # noqa: E402

RUN = s.ROOT / "run"
VARIANTS = ("original", "named", "recompiled")


def java_exe():
    return str(s.JDK8 / "bin" / ("java.exe" if os.name == "nt" else "java"))


def classpath(side, variant):
    if variant == "original":
        game = [s.GAME / f"{side}.jar"]
    elif variant == "named":
        game = [s.REF / "jars" / f"{side}-named.jar"]
    else:
        game = [s.REF / "build" / side / "classes", s.REF / "resources" / side]
    # The server jar bundles its own libraries; the version JSON's list is the client's set, which the
    # recompiled server also needs because its classes directory holds only net/minecraft code.
    libs = [] if (side == "server" and variant != "recompiled") else s.library_jars()
    return os.pathsep.join(str(p) for p in (*game, *libs))


def write_server_properties(game_dir, port):
    props = game_dir / "server.properties"
    lines = props.read_text().splitlines() if props.exists() else []
    wanted = {"online-mode": "false", "server-port": str(port)}
    out, seen = [], set()
    for line in lines:
        key = line.split("=", 1)[0]
        if key in wanted:
            out.append(f"{key}={wanted[key]}")
            seen.add(key)
        else:
            out.append(line)
    out += [f"{k}={v}" for k, v in wanted.items() if k not in seen]
    props.write_text("\n".join(out) + "\n")


def run_server(args):
    game_dir = RUN / f"server-{args.variant}"
    game_dir.mkdir(parents=True, exist_ok=True)
    write_server_properties(game_dir, args.port)
    cmd = [java_exe(), "-Xmx1G", "-cp", classpath("server", args.variant),
           "net.minecraft.server.MinecraftServer"]
    if args.nogui:
        cmd.append("nogui")
    print("$", " ".join(cmd), f"(cwd {game_dir})", flush=True)
    return bgproc.call_game(cmd, cwd=game_dir)


def run_client(args):
    game_dir = RUN / f"client-{args.variant}"
    game_dir.mkdir(parents=True, exist_ok=True)
    cmd = [java_exe(), "-Xmx1G", f"-Djava.library.path={s.NATIVES}",
           "-cp", classpath("client", args.variant), "net.minecraft.client.main.Main",
           "--username", args.username, "--session", "-", "--version", "1.6.4",
           "--gameDir", str(game_dir), "--assetsDir", str(s.ASSETS / "virtual" / "legacy")]
    if args.server:
        host, _, port = args.server.partition(":")
        cmd += ["--server", host, "--port", port or "25565"]
    print("$", " ".join(cmd), flush=True)
    # the original client's window opens in the background: no focus, no cursor grab (D216 / bgproc.py)
    return bgproc.call_background(cmd, cwd=game_dir)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="side", required=True)
    sv = sub.add_parser("server")
    sv.add_argument("--variant", choices=VARIANTS, default="recompiled")
    sv.add_argument("--port", type=int, default=25565)
    sv.add_argument("--nogui", action="store_true")
    cl = sub.add_parser("client")
    cl.add_argument("--variant", choices=VARIANTS, default="recompiled")
    cl.add_argument("--username", default="Player")
    cl.add_argument("--server", help="auto-connect to HOST[:PORT] after start")
    args = ap.parse_args()
    sys.exit(run_server(args) if args.side == "server" else run_client(args))


if __name__ == "__main__":
    main()
