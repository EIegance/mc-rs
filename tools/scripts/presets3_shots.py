"""presets3_shots.py - pictures of the PRESETS-3 world gen presets (Jagged Peaks, Stony Peaks, New Lands, the cave worlds) on this PC's GPU.

    python -I tools/scripts/presets3_shots.py --bin DIR --out DIR [--only NAME,...] [--list] [--survey PRESET SEED]
                                              [--shot NAME:PRESET:SEED:X:Y:Z:YAW:PITCH[:tall]]

For every picture: a throw-away server folder (server.properties with the worldgen extension on, the preset, `worldgen-height`, the seed,
creative) under D:/mc-offload/scratch/agent-a707f3eb6b25b24cf, `mc_serve` started there (the first run of a world makes its chunks), our
client joined to it (`--connect`, op, `MC_BENCH_SPEC`: the eye pinned at X Y Z looking YAW / PITCH, `MC_SHOT_AGES`: the picture at a game
tick), through bgproc (no focus, no cursor grab). Then both are stopped and the folder deleted. `--survey` prints the places of a preset for a
seed (`mc-world-studio --survey`), which is how the standard pictures' coordinates were chosen. BIN holds the cross-built mc_serve.exe,
mc-client.exe and mc-world-studio.exe (cross_build.py --fast --only client,mc-server,world-studio).
"""
import argparse
import os
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import setup_reference as s  # noqa: E402

SCRATCH = Path("D:/mc-offload/scratch/agent-a707f3eb6b25b24cf")
SETTLE = 40

# name: (preset, seed, x, y, z, yaw, pitch, tall)
SHOTS = {}


def free_port():
    with socket.socket() as sk:
        sk.bind(("127.0.0.1", 0))
        return sk.getsockname()[1]


def survey(a, preset, seed):
    exe = Path(a.bin) / "mc-world-studio.exe"
    out = bgproc.run_game([str(exe), "--survey", preset, str(seed)], capture_output=True, text=True, timeout=600)
    print(out.stdout, out.stderr, flush=True)
    return out.stdout


def properties(port, seed, preset, tall, vd):
    return (
        "online-mode=false\nserver-ip=127.0.0.1\nserver-port={port}\nlevel-name=world\nlevel-seed={seed}\nlevel-type=DEFAULT\n"
        "generate-structures=true\ngamemode=1\nforce-gamemode=true\nspawn-monsters=false\nspawn-animals=false\nspawn-protection=0\nallow-flight=true\n"
        "max-players=2\nenable-query=false\nenable-rcon=false\nview-distance={vd}\nextended-view-distance=true\nworldgen=true\n"
        "worldgen-preset={preset}\nworldgen-height={height}\n"
    ).format(port=port, seed=seed, preset=preset, height="tall" if tall else "vanilla", vd=vd)


def run_one(a, name, preset, seed, x, y, z, yaw, pitch, tall):
    root = SCRATCH / f"shot-{name}"
    if root.exists():
        shutil.rmtree(root)
    world, files, game = root / "world", root / "files", root / "game"
    for d in (world, files, game):
        d.mkdir(parents=True)
    port = free_port()
    (files / "server.properties").write_text(properties(port, seed, preset, tall, a.render_distance), encoding="utf-8")
    # (a worktree has no vendor-private: the main checkout's jar)
    jar = next(p for p in (s.GAME / "client.jar", Path("U:/Minecraft Rewrite/vendor-private/1.6.4/client.jar")) if p.is_file())
    shot = Path(a.out) / f"{name}.png"
    shot.parent.mkdir(parents=True, exist_ok=True)
    (game / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.render_distance}\nclient_relight=off\nterrain_path=native\n", encoding="utf-8")
    (game / "options.txt").write_text("viewDistance:0\nfov:0.0\nparticles:0\nrenderClouds:false\ngamma:1.0\n", encoding="utf-8")
    spec = root / "spec.txt"
    spec.write_text(f"x={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\nwarm={a.warm}\nspin=0\nfly=0\ntail=120\nmode=bench\n", encoding="utf-8")
    server_cmd = [str(Path(a.bin) / "mc_serve.exe"), "--world", str(world), "--files", str(files), "--port", str(port), "--host", "127.0.0.1", "--op", "Shot", "--jar", str(jar)]
    client_cmd = [str(Path(a.bin) / "mc-client.exe"), "--jar", str(jar), "--gameDir", str(game), "--username", "Shot", "--connect", f"127.0.0.1:{port}",
                  "--graphics", str(game / "rust-graphics.txt"), "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_SHOT_AGES=f"{SETTLE + a.warm + 40}:{shot}", MC_GFX_RENDERER="vulkan")
    slog, clog = Path(a.out) / f"{name}.server.log", Path(a.out) / f"{name}.client.log"
    server = client = None
    try:
        with open(slog, "w", encoding="utf-8") as sf:
            server = bgproc.popen_background(server_cmd, cwd=files, stdin=subprocess.PIPE, stdout=sf, stderr=subprocess.STDOUT)
            t0 = time.time()
            while time.time() - t0 < a.timeout:
                if server.poll() is not None:
                    print(name, "server ended early", flush=True)
                    return False
                if "Listening on" in slog.read_text(encoding="utf-8", errors="replace"):
                    break
                time.sleep(1)
            else:
                print(name, "server did not listen", flush=True)
                return False
            with open(clog, "w", encoding="utf-8") as cf:
                client = bgproc.popen_background(client_cmd, cwd=game, env=env, stdout=cf, stderr=subprocess.STDOUT)
                # once the player is in, the server puts them at the eye (the bench pins the client there too, so the two agree)
                t1 = time.time()
                while time.time() - t1 < a.timeout and client.poll() is None:
                    if "logged in" in slog.read_text(encoding="utf-8", errors="replace"):
                        time.sleep(2)
                        # (clear weather and midday: rain and snow shorten the fog to a few chunks)
                        server.stdin.write(f"tp Shot {x} {y} {z}\nweather clear 100000\ntime set 6000\neffect Shot 16 100000 1\n".encode())
                        server.stdin.flush()
                        break
                    time.sleep(1)
                client.wait(timeout=a.timeout)
    except subprocess.TimeoutExpired:
        print(name, "client timed out", flush=True)
    finally:
        for p in (client, server):
            if p is not None and p.poll() is None:
                try:
                    if p is server and server.stdin:
                        server.stdin.write(b"stop\n")
                        server.stdin.flush()
                        server.wait(timeout=20)
                    else:
                        p.kill()
                        p.wait()
                except Exception:
                    p.kill()
                    p.wait()
        if not a.keep:
            shutil.rmtree(root, ignore_errors=True)
    print(name, "ok" if shot.exists() else "NO PICTURE", flush=True)
    return shot.exists()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bin", required=True, help="the folder with the cross-built mc_serve.exe, mc-client.exe, mc-world-studio.exe")
    ap.add_argument("--out", default="U:/mcwt/reports/presets3")
    ap.add_argument("--only", default="")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--survey", nargs=2, metavar=("PRESET", "SEED"))
    ap.add_argument("--shot", action="append", default=[], help="NAME:PRESET:SEED:X:Y:Z:YAW:PITCH[:tall]")
    ap.add_argument("--render-distance", type=int, default=16)
    ap.add_argument("--width", type=int, default=1600)
    ap.add_argument("--height", type=int, default=900)
    ap.add_argument("--warm", type=int, default=900)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--keep", action="store_true")
    a = ap.parse_args()
    if a.survey:
        survey(a, a.survey[0], a.survey[1])
        return 0
    jobs = []
    for spec in a.shot:
        f = spec.split(":")
        jobs.append((f[0], f[1], int(f[2]), float(f[3]), float(f[4]), float(f[5]), float(f[6]), float(f[7]), len(f) > 8 and f[8] == "tall"))
    if not jobs:
        jobs = [(n, *v) for n, v in SHOTS.items()]
    if a.list:
        for j in jobs:
            print(j)
        return 0
    ok = True
    for j in jobs:
        if a.only and not any(o and o in j[0] for o in a.only.split(",")):
            continue
        ok &= run_one(a, *j)
        time.sleep(1)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
