"""Chunk insertion on the main thread (docs/research/horizon-deep-dive.md row 9): the main thread's cost while the world fills, per render distance, for
single-player (the memory pipe) and a dedicated server on 127.0.0.1.

    python -I tools/scripts/chunk_insert_bench.py gen --exe mc-client.exe                      make the bench world once (view 32 round the spawn)
    python -I tools/scripts/chunk_insert_bench.py run --exe mc-client.exe --serve mc_serve.exe --label before [--modes sp,ded] [--views 12,16,24,32] [--rounds 1]
    python -I tools/scripts/chunk_insert_bench.py table LABEL...

A run copies the bench world into a fresh game (sp: saves/bench) or server (ded: files/world) directory, starts the client with `MC_FRAME_LOG` and a bench spec
that keeps the player at the spawn (`warm` ticks standing still while the world fills), and reads the frame log. The FILL WINDOW is the frames from the first
to the last frame in which a bulk chunk packet was applied (`#chunks_in`). Per run: the window's length, the wall ms per frame (mean / p50 / p99, frames over
5 ms), the main thread's CPU ms per frame (`cpu_total`), the network tick (`net_tick`) and its parts: the parse of the chunk packets (inflate, split), the
column build (`update_chunk`), the client light (`chunk_light`), the mesh notification (`chunk_notify`).
"""
import argparse
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

WORK = Path(os.environ.get("MC_CI_DIR", "U:/mcwt/agent-a48dc6397dd3732a3-bench"))
WORLD = WORK / "world"
RESULTS = WORK / "results"
PORT = 25593
GFX = ["MC_GFX_RENDERER=vulkan", "MC_GFX_FPS_LIMIT=unlimited", "MC_GFX_VK_TIER=modern"]
SERVER_PROPS = """#Minecraft server properties
level-name=world
server-port={port}
server-ip=127.0.0.1
online-mode=false
view-distance={view}
difficulty=1
gamemode=1
allow-flight=true
spawn-npcs=false
spawn-animals=false
spawn-monsters=false
white-list=false
max-players=4
player-idle-timeout=0
"""


def spec(x, y, z, warm):
    return f"x={x}\ny={y}\nz={z}\nwarm={warm}\nspin=0\nfly=0\ntail=0\n"


def client_jar():
    """The 1.6.4 client jar (`MC_CLIENT_JAR` overrides it: a checkout whose vendor-private has no 1.6.4 folder, a sandbox that hides it)."""
    return os.environ.get("MC_CLIENT_JAR") or str(s.GAME / "client.jar")


def client_cmd(exe, game, width=1280, height=720):
    return [exe, "--jar", client_jar(), "--gameDir", str(game), "--username", "Bench", "--no-tips", "--width", str(width), "--height", str(height)]


def env_for(spec_path, frames, view, extra=()):
    kv = dict(x.split("=", 1) for x in [*GFX, f"MC_GFX_RENDER_DISTANCE={view}", *extra])
    return dict(os.environ, MC_BENCH_SPEC=str(spec_path), MC_FRAME_LOG=str(frames), MC_NO_FOCUS="1", MC_OPT_ITEM_MODEL_FIX="off", **kv)


def run_client(cmd, env, log, cwd, timeout):
    proc = None
    try:
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=cwd, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()


def gen(a):
    RESULTS.mkdir(parents=True, exist_ok=True)
    game = WORK / "game-gen"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    log = RESULTS / "gen0.log"
    sp = WORK / "spec-gen.txt"
    sp.write_text(spec(0.5, 100, 0.5, 60))
    run_client(client_cmd(a.exe, game) + ["--open", "new:4242"], env_for(sp, RESULTS / "gen0.frames", 4, ["MC_INTEGRATED_VIEW=4"]), log, game, 300)
    m = re.search(r"spawned at ([-\d.]+) ([-\d.]+) ([-\d.]+)", log.read_text(errors="replace"))
    if not m:
        raise SystemExit("no spawn in the log: " + log.read_text(errors="replace")[-1500:])
    x, z = float(m.group(1)), float(m.group(3))
    print(f"spawn {x} {z}")
    (WORK / "spawn.txt").write_text(f"{x} {z}\n")
    sp.write_text(spec(x, 100, z, a.warm))
    log = RESULTS / "gen1.log"
    shutil.copytree(game / "saves" / "Preview 4242", game / "saves" / "bench")
    run_client(client_cmd(a.exe, game) + ["--integrated", str(game / "saves" / "bench")], env_for(sp, RESULTS / "gen1.frames", 32, ["MC_INTEGRATED_VIEW=32"]), log, game, 3600)
    save = game / "saves" / "bench"
    if not save.exists():
        shutil.copytree(game / "saves" / "Preview 4242", save)
    n = sum(1 for _ in (save / "region").glob("*.mca")) if (save / "region").exists() else 0
    size = sum(f.stat().st_size for f in save.rglob("*") if f.is_file()) / 1e6
    print(f"saved world: {n} region files, {size:.0f} MB")
    if WORLD.exists():
        shutil.rmtree(WORLD)
    shutil.copytree(save, WORLD)


def spawn():
    x, z = (WORK / "spawn.txt").read_text().split()
    return float(x), float(z)


def run_one(a, mode, view, rnd):
    tag = f"{a.label}-{mode}-{view}-{rnd + a.round_base}"
    game = WORK / f"game-{tag}"
    files = WORK / f"files-{tag}"
    for d in (game, files):
        if d.exists():
            shutil.rmtree(d)
    pb.write_options(game, {"viewDistance": "0"})
    x, z = spawn()
    sp = WORK / f"spec-{tag}.txt"
    sp.write_text(spec(x, 100, z, a.warm))
    frames = RESULTS / f"{tag}.frames"
    if frames.exists():
        frames.unlink()
    server = None
    log = RESULTS / f"{tag}.log"
    other = 0
    try:
        other = wait_idle()
        if mode == "sp":
            shutil.copytree(WORLD, game / "saves" / "bench")
            cmd = client_cmd(a.exe, game) + ["--integrated", str(game / "saves" / "bench")]
            env = env_for(sp, frames, view, [f"MC_INTEGRATED_VIEW={view}"])
        else:
            files.mkdir(parents=True)
            shutil.copytree(WORLD, files / "world")
            (files / "server.properties").write_text(SERVER_PROPS.format(port=PORT, view=view))
            slog = open(RESULTS / f"{tag}.server.log", "w", encoding="utf-8")
            server = bgproc.popen_background([a.serve, "--host", "127.0.0.1", "--port", str(PORT), "--world", str(files / "world"), "--files", str(files),
                                              "--jar", str(s.GAME / "client.jar")], cwd=files, stdout=slog, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
            time.sleep(8)
            cmd = client_cmd(a.exe, game) + ["--connect", f"127.0.0.1:{PORT}"]
            env = env_for(sp, frames, view)
        run_client(cmd, env, log, game, a.timeout)
    finally:
        if server is not None and server.poll() is None:
            server.kill()
            server.wait()
    for d in (game, files):
        if d.exists():
            shutil.rmtree(d, ignore_errors=True)
    if not frames.exists():
        print(f"{tag}: no frames - {log.read_text(errors='replace')[-800:]}")
        return None
    r = analyse(frames)
    print(f"{tag}: {fmt(r)}" + (f" [{other} other client(s) running]" if other else ""), flush=True)
    return r


def clients_running():
    """Other game clients on the PC (other agents' benches share the GPU and the CPU; the user's own server is ignored)."""
    out = subprocess.run(["tasklist"], capture_output=True, text=True).stdout.lower()
    return out.count("mc-client")


def wait_idle(limit=300):
    t0 = time.time()
    while time.time() - t0 < limit:
        if clients_running() == 0:
            return 0
        time.sleep(5)
    return clients_running()


def read_frames(path):
    lines = Path(path).read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    rows = []
    for l in lines[ni + 1:]:
        p = l.split()
        v = p[2:] + ["0"] * (len(names) - len(p[2:]))
        rows.append((float(p[1]), dict(zip(names, map(float, v)))))
    return rows


def q(v, f):
    v = sorted(v)
    return v[int((len(v) - 1) * f)] if v else 0.0


def analyse(path):
    rows = read_frames(path)[5:]
    idx = [i for i, (_, c) in enumerate(rows) if c.get("#chunks_in", 0) > 0]
    if not idx:
        return None
    win = rows[idx[0]:idx[-1] + 1]
    n = len(win)
    walls = [w for w, _ in win]
    col = lambda k: [c.get(k, 0.0) for _, c in win]  # noqa: E731
    tot = lambda k: sum(col(k))  # noqa: E731
    return {
        "frames": n, "secs": sum(walls) / 1000.0, "chunks": tot("#chunks_in"),
        "wall_mean": sum(walls) / n, "wall_p50": q(walls, 0.5), "wall_p99": q(walls, 0.99), "wall_max": max(walls),
        "over5": sum(1 for w in walls if w > 5.0), "fps_p50": 1000.0 / q(walls, 0.5), "fps_p99": 1000.0 / q(walls, 0.99),
        "cpu_mean": tot("cpu_total") / n, "cpu_p99": q(col("cpu_total"), 0.99),
        "net_mean": tot("net_tick") / n, "net_p99": q(col("net_tick"), 0.99), "net_max": max(col("net_tick")),
        "net_total": tot("net_tick"),
        "parse": tot("net_parse_chunk"), "build": tot("chunk_build"), "light": tot("chunk_light"), "notify": tot("chunk_notify"),
        "apply": tot("net_apply_chunk"), "pump": tot("chunk_pump"),
        # the main thread's whole work on arriving chunks: the network tick, the pump between ticks, the mesh notification of the columns
        "main_total": tot("net_tick") + tot("chunk_pump") + tot("chunk_notify"),
        "main_p99": q([c.get("net_tick", 0.0) + c.get("chunk_pump", 0.0) + c.get("chunk_notify", 0.0) for _, c in win], 0.99),
        "main_max": max(c.get("net_tick", 0.0) + c.get("chunk_pump", 0.0) + c.get("chunk_notify", 0.0) for _, c in win),
    }


def fmt(r):
    if r is None:
        return "no chunks"
    return (f"{r['chunks']:.0f} chunks in {r['frames']} frames / {r['secs']:.1f} s; wall mean {r['wall_mean']:.2f} p50 {r['wall_p50']:.2f} p99 {r['wall_p99']:.2f} max {r['wall_max']:.1f} ms, "
            f">5ms {r['over5']}; cpu {r['cpu_mean']:.2f}/frame; main chunk work {r['main_total']:.0f} ms (frame p99 {r['main_p99']:.2f}, max {r['main_max']:.1f}); net_tick mean {r['net_mean']:.3f} p99 {r['net_p99']:.2f} max {r['net_max']:.1f} total {r['net_total']:.0f} ms "
            f"[parse {r['parse']:.0f} apply {r['apply']:.0f} (build {r['build']:.0f} light {r['light']:.0f}) notify {r['notify']:.0f}]")


def run(a):
    RESULTS.mkdir(parents=True, exist_ok=True)
    out = {}
    for view in map(int, a.views.split(",")):
        for rnd in range(a.rounds):
            for mode in a.modes.split(","):
                r = run_one(a, mode, view, rnd)
                if r:
                    out.setdefault((mode, view), []).append(r)
    print()
    table(out, a.label)


def table(out, label):
    print(f"{label}: medians over the rounds")
    print(f"{'mode':4} {'rd':>3} {'chunks':>6} {'fill s':>6} {'chunk ms':>8} {'ms/chunk':>8} {'frame p99':>9} {'frame max':>9} {'cpu ms/fr':>9} {'>5ms':>5} {'fps p50':>7} {'fps p99':>7}")
    for (mode, view), rs in sorted(out.items(), key=lambda kv: (kv[0][0], kv[0][1])):
        med = lambda k: statistics.median(r[k] for r in rs)  # noqa: E731
        print(f"{mode:4} {view:3d} {med('chunks'):6.0f} {med('secs'):6.1f} {med('main_total'):8.0f} {med('main_total') / med('chunks'):8.3f} {med('main_p99'):9.2f} {med('main_max'):9.1f} "
              f"{med('cpu_mean'):9.2f} {med('over5'):5.0f} {med('fps_p50'):7.0f} {med('fps_p99'):7.0f}")
        print(f"      parts (total ms): parse {med('parse'):.0f}  apply {med('apply'):.0f} (build {med('build'):.0f}, light {med('light'):.0f})  notify {med('notify'):.0f}")


def table_cmd(a):
    for label in a.labels:
        sub = {}
        for f in sorted(RESULTS.glob(f"{label}-*.frames")):
            m = re.match(r"(.+)-(sp|ded)-(\d+)-(\d+)\.frames", f.name)
            r = analyse(f)
            if m and r:
                sub.setdefault((m.group(2), int(m.group(3))), []).append(r)
        table(sub, label)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--warm", type=int, default=2400)
    r = sub.add_parser("run")
    r.add_argument("--exe", required=True)
    r.add_argument("--serve", required=True)
    r.add_argument("--label", required=True)
    r.add_argument("--modes", default="sp,ded")
    r.add_argument("--views", default="12,16,24,32")
    r.add_argument("--rounds", type=int, default=1)
    r.add_argument("--round-base", type=int, default=0)
    r.add_argument("--warm", type=int, default=1500)
    r.add_argument("--timeout", type=int, default=900)
    t = sub.add_parser("table")
    t.add_argument("labels", nargs="+")
    a = ap.parse_args()
    {"gen": gen, "run": run, "table": table_cmd}[a.cmd](a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
