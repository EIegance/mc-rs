"""Chunk load speed probe (chunk-load-speed): how long from a chunk's arrival until its sections are meshed, and until the view is full.

    python -I tools/scripts/chunk_load_probe.py run TAG [--view 12] [--exe PATH] [--env K=V ...] [--opt K=V ...]
    python -I tools/scripts/chunk_load_probe.py report TAG [TAG ...]

One integrated world (a fresh copy of `build_world.py mp_net` per run), a window of 854 x 480 in the background (bgproc), the client's
`MC_MESH_ORDER_LOG`. The scenario (ticks of 50 ms after the join): fly far east (the terrain is generated), wait, `/tp` back (the chunks of the
spawn come again), `/tp` far east again (the chunks are generated now: "a server that has already generated them"), then turn 180 degrees.
`report` prints, per phase, the seconds from the jump until 50 / 90 / 99 % of the columns of the view window have arrived, have been compiled once,
and the same for a turn.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402

WORK = Path(os.environ.get("MC_CLP_DIR", "U:/mcwt/chunkload-a52b6ec1d7a75a87f"))
GAME = ROOT / "vendor-private" / "1.6.4"
BASE_WORLD = WORK / "world0"
FAR = 4000.5


def script(a):
    steps = ["wait:100",
             "say:/gamerule doDaylightCycle false", "say:/gamerule doMobSpawning false", "say:/gamemode 1", "wait:2",
             f"say:/tp Bench {FAR} 100 0.5", f"wait:{a.settle}",
             "say:/tp Bench 265.5 100 252.5", f"wait:{a.settle}",
             f"say:/tp Bench {FAR} 100 0.5", f"wait:{a.settle}",
             "look:180 0", f"wait:{a.settle // 2}",
             "look:0 0", f"wait:{a.settle // 2}",
             "quit"]
    return "|".join(steps)


def run(a):
    WORK.mkdir(parents=True, exist_ok=True)
    game = WORK / f"game-{a.tag}"
    if game.exists():
        shutil.rmtree(game)
    game.mkdir(parents=True)
    opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "difficulty": "1", "viewDistance": str(a.render), "fpsLimit": str(a.fps_limit)}
    opts.update(dict(kv.split("=", 1) for kv in a.opt))
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
    shutil.copytree(BASE_WORLD, game / "saves" / "bench")
    out = WORK / f"{a.tag}.log"
    sc = WORK / f"script-{a.tag}.txt"
    sc.write_text(script(a))
    exe = a.exe or str(ROOT / "target" / "release" / "mc-client.exe")
    cmd = [exe, "--jar", str(GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "bench"),
           "--username", "Bench", "--no-tips", "--width", "854", "--height", "480", "--do", "@" + str(sc)]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_MESH_ORDER_LOG=str(out), MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1",
               **dict(kv.split("=", 1) for kv in a.env))
    t = time.time()
    proc = None
    with open(WORK / f"{a.tag}.out", "w", encoding="utf-8") as lf:
        try:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
        finally:
            if proc is not None and proc.poll() is None:
                proc.kill()
                proc.wait()
    print(f"{a.tag}: run in {time.time() - t:.0f} s -> {out}")


def parse(path):
    ev = []
    for line in Path(path).read_text().splitlines():
        p = line.split()
        if len(p) < 2:
            continue
        try:
            if p[1] == "D":
                ev.append((float(p[0]), "D", [int(x) for x in p[2:6]] + p[6:]))
            elif p[1] == "f":
                ev.append((float(p[0]), "f", [float(p[2])]))
            else:
                ev.append((float(p[0]), p[1], [int(x) for x in p[2:]]))
        except ValueError:
            pass
    return ev


def quant(ts, n, q):
    if not ts:
        return None
    ts = sorted(ts)
    i = min(len(ts) - 1, int(q * n) - 1)
    return ts[i] if i >= 0 and i < len(ts) else None


def report(a):
    for tag in a.tags:
        ev = parse(WORK / f"{tag}.log")
        # camera jumps: 'c' events whose chunk moved by more than 20 columns
        jumps, last = [], None
        for t, k, v in ev:
            if k == "c":
                if last is not None and max(abs(v[0] - last[0]), abs(v[1] - last[1])) > 20:
                    jumps.append((t, v[0], v[1]))
                last = v
        frames = [(t, v[0]) for t, k, v in ev if k == "f"]
        print(f"== {tag}: {len(ev)} events, {len(frames)} frames, median frame {sorted(x for _, x in frames)[len(frames) // 2]:.1f} ms" if frames else f"== {tag}")
        for ji, (t0, cx, cz) in enumerate(jumps):
            t1 = jumps[ji + 1][0] if ji + 1 < len(jumps) else 1e18
            arr, comp = {}, {}
            for t, k, v in ev:
                if t < t0 or t >= t1:
                    continue
                if k == "a":
                    arr.setdefault((v[0], v[1]), t)
                elif k == "h":
                    arr.setdefault((v[0], v[2]), t)
                elif k == "m":
                    comp.setdefault((v[0], v[2]), t)
            if not arr:
                continue
            n = len(arr)
            row = []
            for q in (0.5, 0.9, 0.99):
                ta = quant([x - t0 for x in arr.values()], n, q)
                tc = quant([comp[c] - t0 for c in arr if c in comp], n, q)
                row.append(f"{q:.0%}: arrive {ta / 1000:.2f}s / meshed {tc / 1000:.2f}s" if ta is not None and tc is not None else f"{q:.0%}: -")
            # the D map (R = 12 columns round the camera's chunk; hex bitmaps): per frame the loaded columns, the ones the frustum flags and the ones with a mesh
            tl = []
            for t, k, v in ev:
                if k != "D" or t < t0 or t >= t1:
                    continue
                r, meshed, loaded, drawn = v[3], v[4], v[5], v[6]
                nb = (2 * r + 1) ** 2
                bits = lambda h: int(bin(int(h, 16))[2:].zfill(len(h) * 4)[:nb], 2)
                m, l, d = bits(meshed), bits(loaded), bits(drawn)
                tl.append((t - t0, bin(l).count("1"), bin(l & d).count("1"), bin(l & d & m).count("1")))
            if tl:
                full = max(x[2] for x in tl)
                done = next((x[0] for x in tl if x[2] >= 0.97 * full and x[3] >= 0.97 * x[2]), None)
                print(f"     in view: up to {full} loaded columns flagged visible; 97% of them have a mesh from {done / 1000:.2f}s" if done is not None else f"     in view: up to {full}")
                if a.timeline:
                    nxt = 0
                    for x in tl:
                        if x[0] >= nxt:
                            print(f"       +{x[0] / 1000:5.2f}s loaded {x[1]:4d}  visible {x[2]:4d}  visible+meshed {x[3]:4d}")
                            nxt = x[0] + a.timeline
            lag = [comp[c] - arr[c] for c in arr if c in comp]
            lag.sort()
            med = lag[len(lag) // 2] if lag else float("nan")
            print(f"  jump {ji + 1} to ({cx},{cz}) at {t0 / 1000:.1f}s: {n} columns; " + "; ".join(row) + f"; arrival->first pick median {med:.0f} ms, max {max(lag) if lag else 0:.0f} ms")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("tag")
    r.add_argument("--view", type=int, default=12)
    r.add_argument("--render", type=int, default=0, help="options.txt viewDistance: 0 far, 1 normal, 2 short, 3 tiny")
    r.add_argument("--fps-limit", type=int, default=1)
    r.add_argument("--settle", type=int, default=400)
    r.add_argument("--exe", default=None)
    r.add_argument("--env", action="append", default=[])
    r.add_argument("--opt", action="append", default=[])
    r.add_argument("--timeout", type=int, default=600)
    p = sub.add_parser("report")
    p.add_argument("tags", nargs="+")
    p.add_argument("--timeline", type=float, default=0, help="ms step of a timeline per jump")
    a = ap.parse_args()
    {"run": run, "report": report}[a.cmd](a)


if __name__ == "__main__":
    main()
