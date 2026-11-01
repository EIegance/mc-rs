"""Mesh waste probe: how many section compiles a standing fill and a flight into ungenerated land cost, and what the frames look like.

    python -I tools/scripts/mesh_waste_probe.py run TAG --exe EXE [--rd 12] [--warm 300] [--fly 800] [--speed 0.6] [--order-log] [--env K=V ...]
    python -I tools/scripts/mesh_waste_probe.py report TAG [TAG ...]

One integrated world (a fresh copy of the chunk-load probe's `world0` per run, so the terrain east of x = 2000 is generated during the run), the
Vulkan renderer at render distance RD in a background window (bgproc), Max FPS unlimited, vsync off. The scripted camera path of `bench.rs`:
`warm` ticks standing (the fill), then `fly` ticks at `speed` blocks per tick to the east. The frame log (`MC_FRAME_LOG`) gives per frame the wall
time and the counters (`#sections` = sections picked by `compileChunks`, `#mq_*` = the queue's counters per cause, where the build has them);
with `--order-log` also `MC_MESH_ORDER_LOG` (one line per pick: compiles per section, picks of sections out of view). `report` prints, per phase
(stand / fly): frames, fps, frame ms p50 / p99, picks, distinct sections picked, picks per section, and the cause rows.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402

WORK = Path(os.environ.get("MC_MW_DIR", "U:/mcwt/meshwaste-a6d95b0c4-runs"))
BASE_WORLD = Path(os.environ.get("MC_MW_WORLD", "U:/mcwt/chunkload-a74bebaa4573660ce/world0"))
GAME = ROOT / "vendor-private" / "1.6.4"
SETTLE = 40  # the ticks bench.rs counts before the path's tick 0


def run(a):
    WORK.mkdir(parents=True, exist_ok=True)
    game = WORK / f"game-{a.tag}"
    if game.exists():
        shutil.rmtree(game)
    game.mkdir(parents=True)
    opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "difficulty": "0", "viewDistance": "0", "enableVsync": "false", "fancyGraphics": "true", "ao": "2"}
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
    (game / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.rd}\n", encoding="utf-8")
    shutil.copytree(BASE_WORLD, game / "saves" / "bench")
    spec = WORK / f"spec-{a.tag}.txt"
    spec.write_text("".join(f"{k}={v}\n" for k, v in {
        "seed": 0, "save": "bench", "view": a.rd, "x": a.x, "y": 100, "z": 0.5, "warm": a.warm, "spin": 0, "fly": a.fly, "tail": a.tail, "back": int(a.back), "speed": a.speed, "flyyaw": -90,
        "width": 854, "height": 480, "mode": "bench"}.items()), encoding="utf-8")
    frames = WORK / f"{a.tag}.frames"
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_FRAME_LOG=str(frames), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.rd)), MC_GFX_FPS_LIMIT="unlimited",
               **dict(kv.split("=", 1) for kv in a.env))
    if a.order_log:
        env["MC_MESH_ORDER_LOG"] = str(WORK / f"{a.tag}.order")
    cmd = [a.exe, "--jar", str(GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "bench"), "--graphics", str(game / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", "854", "--height", "480"]
    log = WORK / f"{a.tag}.log"
    proc = None
    try:
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
    shutil.rmtree(game, ignore_errors=True)
    print(f"{a.tag}: {frames} {'ok' if frames.exists() else 'MISSING'}")


def load_frames(path):
    names, rows = None, []
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if line.startswith("names "):
            names = line.split()[1:]
        elif names and line and line[0].isdigit() and " " in line:
            p = line.split()
            if len(p) >= 2 + len(names) - 0 and p[0].isdigit():
                rows.append((float(p[1]), dict(zip(names, map(float, p[2:])))))
    return names, rows


def pct(v, f):
    v = sorted(v)
    return v[int((len(v) - 1) * f)] if v else 0.0


def order_stats(path, lo_ms=None, hi_ms=None):
    """picks, distinct sections, picks with vis=0 (from the `m` lines)."""
    seen, n, invis = {}, 0, 0
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        p = line.split()
        if len(p) == 6 and p[1] == "m":
            t = float(p[0])
            if (lo_ms is not None and t < lo_ms) or (hi_ms is not None and t > hi_ms):
                continue
            k = (p[2], p[3], p[4])
            seen[k] = seen.get(k, 0) + 1
            n += 1
            invis += p[5] == "0"
    return n, len(seen), invis


def report(a):
    for tag in a.tags:
        names, rows = load_frames(WORK / f"{tag}.frames")
        if not rows:
            print(f"{tag}: no frames")
            continue
        # the phases by the bench tick of each frame (`#bt`): 0 = before the path, 1..warm standing, then flying
        bt = [r[1].get("#bt", 0) for r in rows]
        spec = {k: v for k, v in (l.split("=") for l in (WORK / f"spec-{tag}.txt").read_text().split()) if k in ("warm", "fly")}
        warm, fly = int(spec["warm"]), int(spec["fly"])
        phases = {"join": [r for r, b in zip(rows, bt) if b <= 0], "stand": [r for r, b in zip(rows, bt) if 0 < b <= warm], "fly": [r for r, b in zip(rows, bt) if warm < b <= warm + fly]}
        print(f"== {tag}")
        for ph, rs in phases.items():
            if not rs:
                continue
            wall = [r[0] for r in rs]
            tot = sum(wall) / 1000.0
            cnt = {n: sum(r[1].get(n, 0) for r in rs) for n in (names or []) if n.startswith("#")}
            print(f"  {ph:5} frames {len(rs):6} fps {len(rs) / tot:7.0f} ms p50 {pct(wall, .5):6.2f} p99 {pct(wall, .99):6.2f} sections {cnt.get('#sections', 0):7.0f} dirty-end {rs[-1][1].get('#dirty', 0):6.0f} secs {tot:5.1f}")
            mq = {n[4:]: int(v) for n, v in cnt.items() if n.startswith("#mq_") and v}
            if mq:
                print("        " + " ".join(f"{k}={v}" for k, v in sorted(mq.items())))
        o = WORK / f"{tag}.order"
        if o.exists():
            n, d, inv = order_stats(o)
            print(f"  order log: picks {n} distinct {d} picks/section {n / max(d, 1):.2f} invisible picks {inv} ({100.0 * inv / max(n, 1):.0f} %)")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("tag")
    r.add_argument("--exe", required=True)
    r.add_argument("--rd", type=int, default=12)
    r.add_argument("--warm", type=int, default=300)
    r.add_argument("--fly", type=int, default=800)
    r.add_argument("--speed", type=float, default=0.6)
    r.add_argument("--x", type=float, default=2000.5)
    r.add_argument("--tail", type=int, default=0, help="ticks standing at the start after the flight (the flight with --back returns there)")
    r.add_argument("--back", action="store_true", help="the flight turns round at half and returns along the same line")
    r.add_argument("--order-log", action="store_true")
    r.add_argument("--timeout", type=int, default=900)
    r.add_argument("--env", action="append", default=[])
    p = sub.add_parser("report")
    p.add_argument("tags", nargs="+")
    a = ap.parse_args()
    (run if a.cmd == "run" else report)(a)


if __name__ == "__main__":
    main()
