"""Slice P6-7: the render window after a respawn and a teleport, the original client against the Rust client, frame by frame.

    python -I tools/scripts/chunk_gap_probe.py run vanilla|rust [--tag T] [--view 10] [--exe PATH] [--env K=V ...]
    python -I tools/scripts/chunk_gap_probe.py report TAG [TAG ...]

Both clients play the same scenario in a copy of the Q19 bench world (U:/mcwt/q19/world-4242, made by the original client): setup
commands, `--stand` ticks standing, `/kill` (the respawn button is pressed 25 ticks after the death), `--tp` ticks in a `/tp` 200 blocks
east, `--kill2` ticks in a second `/kill` (the respawn is 200 blocks from the death), end at `--end`. Every frame writes
`<ms> D <tick> <cx> <cz> <R> <meshed> <loaded>` (hex bitmaps of the columns round the camera's chunk that hold a display list / are
loaded): the Rust client with `MC_MESH_ORDER_LOG`, the original with `tools/perf/GapProbe.java`. `report` prints, per phase, the
gap metric and ASCII maps of a few frames.
"""
import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
WORK = Path(os.environ.get("MC_GAP_DIR", "U:/mcwt/p6-7"))
os.environ.setdefault("MC_PERF_DIR", str(WORK / "perf"))
import oracle as o  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

WORLD = Path("U:/mcwt/q19/world-4242")
RESULTS = WORK / "results"


def events_of(a):
    """The scenario: (tick, chat line) pairs. --events 'TICK:LINE;TICK:LINE' or the default (kill, tp 200 east, kill)."""
    if a.events:
        out = []
        for e in a.events.split(";"):
            t, _, c = e.partition(":")
            out.append((int(t), c.strip()))
        return out
    return [(a.stand, "/kill"), (a.tp, "/tp Bench 200.5 100 0.5"), (a.kill2, "/kill")]


def spec_text(a):
    lines = {"save": "bench", "view": a.view, "stand": a.stand, "tp": a.tp, "kill2": a.kill2, "end": a.end, "tpx": 200.5, "tpy": 100, "tpz": 0.5,
             "width": a.width, "height": a.height, "events": ";".join(f"{t}:{c}" for t, c in events_of(a))}
    return "".join(f"{k}={v}\n" for k, v in lines.items())


def rust_script(a):
    """The same scenario as steps of the Rust client: (tick, chat line), the waits between them."""
    events = [(25 + 5 * i, c) for i, c in enumerate(["/gamerule doDaylightCycle false", "/gamerule doMobSpawning false", "/gamerule doFireTick false",
                                                       "/time set 6000", "/weather clear 1000000"])]
    events += events_of(a)
    steps, now = [], 0
    for t, text in sorted(events):
        steps.append(f"wait:{max(0, t - now - 1)}")
        steps.append(f"say:{text}")
        now = t
    steps.append(f"wait:{max(0, a.end - now - 1)}")
    steps.append("quit")
    return "|".join(steps)


def compile_probe():
    jar = pb.BUILD / "perfbench-official.jar"
    if jar.exists() and jar.stat().st_mtime > (pb.SRC / "GapProbe.java").stat().st_mtime:
        return os.pathsep.join([str(jar), str(s.GAME / "client.jar"), *map(str, s.library_jars())])
    return pb.compile_bench()


def run(a):
    RESULTS.mkdir(parents=True, exist_ok=True)
    game = WORK / f"game-{a.tag}"
    if game.exists():
        shutil.rmtree(game)
    # (normal difficulty: the Rust server heals a dead player on Peaceful, see the P6-7 note)
    pb.write_options(game, {"viewDistance": "0", "difficulty": "2"})
    shutil.copytree(WORLD, game / "saves" / "bench")
    out = RESULTS / f"{a.tag}.log"
    log = RESULTS / f"{a.tag}.out"
    t = time.time()
    proc = None
    try:
        if a.client == "vanilla":
            spec = WORK / f"spec-{a.tag}.txt"
            spec.write_text(spec_text(a))
            cp = compile_probe()
            cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx2G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={o.NESTED_TINY}", "-cp", cp,
                   "perf.GapProbe", str(spec), str(game), str(s.ASSETS / "virtual" / "legacy"), str(out)]
            env = None
        else:
            script = WORK / f"script-{a.tag}.txt"
            script.write_text(rust_script(a))
            exe = a.exe or str(ROOT / "target" / "release" / "mc-client.exe")
            cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "bench"),
                   "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height), "--do", "@" + str(script)]
            env = dict(os.environ, MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_MESH_ORDER_LOG=str(out), MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1",
                       **dict(kv.split("=", 1) for kv in a.env))
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
    print(f"{a.tag}: run in {time.time() - t:.0f} s -> {out}")


# ---- report

def bits(h, n):
    v = int(h, 16) << (4 * len(h) - 4 * len(h))
    return [(int(h[i // 4], 16) >> (3 - i % 4)) & 1 for i in range(n)]


def frames(path):
    out = []
    for line in Path(path).read_text(errors="replace").splitlines():
        p = line.split()
        if len(p) in (8, 9) and p[1] == "D":
            r = int(p[5])
            n = (2 * r + 1) ** 2
            out.append({"ms": float(p[0]), "tick": int(p[2]), "cx": int(p[3]), "cz": int(p[4]), "r": r, "meshed": bits(p[6], n), "loaded": bits(p[7], n), "vis": bits(p[8], n) if len(p) == 9 else [1] * n})
    return out


def analyse(fs):
    """Per frame: loaded / meshed columns, and the gap columns: loaded, not meshed, with a meshed column farther from the camera
    (Chebyshev distance) in the same frame."""
    rows = []
    for f in fs:
        r = f["r"]
        side = 2 * r + 1
        ring = [max(abs(i % side - r), abs(i // side - r)) for i in range(side * side)]
        far_meshed = max((ring[i] for i in range(side * side) if f["meshed"][i]), default=-1)
        gap = sum(1 for i in range(side * side) if f["loaded"][i] and not f["meshed"][i] and ring[i] < far_meshed)
        rows.append((f["ms"], f["tick"], sum(f["loaded"]), sum(f["meshed"]), gap, far_meshed))
    return rows


def ascii_map(f):
    """# loaded+meshed, + same but out of the frustum; O / o a ghost (a mesh, the chunk is gone) in / out of the frustum;
    H a hole (loaded, no mesh) in the frustum, . out of it."""
    r = f["r"]
    side = 2 * r + 1
    out = []
    for z in range(side):
        row = ""
        for x in range(side):
            i = z * side + x
            m, l, v = f["meshed"][i], f["loaded"][i], f["vis"][i]
            row += ("#" if v else "+") if m and l else (("O" if v else "o") if m else (("H" if v else ".") if l else " "))
        out.append(row)
    return "\n".join(out)


def report(a):
    for tag in a.tags:
        fs = frames(RESULTS / f"{tag}.log")
        rows = analyse(fs)
        print(f"== {tag}: {len(fs)} frames")
        # the events: the frame the loaded count drops (a respawn's unload / a teleport) after the previous frame
        prev = None
        events = []
        for i, f in enumerate(fs):
            if prev is not None and (sum(f["loaded"]) < sum(prev["loaded"]) * 0.5 or (f["cx"], f["cz"]) != (prev["cx"], prev["cz"]) and abs(f["cx"] - prev["cx"]) > 3):
                events.append(i)
            prev = f
        # merge events closer than 100 frames
        merged = []
        for i in events:
            if not merged or i - merged[-1] > 100:
                merged.append(i)
        print("events at frames", merged, "ticks", [fs[i]["tick"] for i in merged])
        for k, i in enumerate(merged):
            end = merged[k + 1] if k + 1 < len(merged) else len(fs)
            seg = rows[i:end]
            t0 = seg[0][0]
            worst = max(seg, key=lambda r: r[4])
            gap_frames = sum(1 for r in seg if r[4] > 0)
            gap_ms = sum(seg[j + 1][0] - seg[j][0] for j in range(len(seg) - 1) if seg[j][4] > 0)
            print(f"-- event {k} (tick {fs[i]['tick']}): frames {len(seg)}, frames with a gap {gap_frames}, time with a gap {gap_ms:.0f} ms, worst {worst[4]} columns at +{worst[0] - t0:.0f} ms")
            # maps at +0, +250, +500, +1000, +2000, +4000 ms
            for dt in (a.maps or []):
                j = next((j for j in range(i, end) if rows[j][0] - t0 >= dt), None)
                if j is not None:
                    print(f"   +{dt} ms (tick {fs[j]['tick']}, loaded {rows[j][2]}, meshed {rows[j][3]}, gap {rows[j][4]}):")
                    print("\n".join("      " + l for l in ascii_map(fs[j]).splitlines()))


def counts(f):
    """Over the columns in the frustum: loaded and meshed, ghosts, holes, and the visible gap: holes nearer (Chebyshev) than the farthest
    visible mesh of a loaded column or ghost (the picture shows something far where something near is missing)."""
    r = f["r"]
    side = 2 * r + 1
    ok = gh = ho = gap = 0
    far = -1
    holes = []
    for i in range(side * side):
        if not f["vis"][i]:
            continue
        ring = max(abs(i % side - r), abs(i // side - r))
        m, l = f["meshed"][i], f["loaded"][i]
        if m and l:
            ok += 1
        elif m:
            gh += 1
        elif l:
            ho += 1
            holes.append(ring)
        if m:
            far = max(far, ring)
    gap = sum(1 for h in holes if h < far)
    return ok, gh, ho, gap


def table(a):
    """Per event, every --step ms, over the columns in the frustum: fresh (loaded and meshed), ghosts (a mesh, chunk gone), holes (loaded,
    no mesh), gap (holes nearer than the farthest mesh)."""
    for tag in a.tags:
        fs = frames(RESULTS / f"{tag}.log")
        events, prev = [], None
        for i, f in enumerate(fs):
            if prev is not None and (sum(f["loaded"]) < sum(prev["loaded"]) * 0.5 or abs(f["cx"] - prev["cx"]) > 3 or abs(f["cz"] - prev["cz"]) > 3):
                if not events or i - events[-1] > 100:
                    events.append(i)
            prev = f
        print(f"== {tag}")
        for k, i in enumerate(events):
            end = events[k + 1] if k + 1 < len(events) else len(fs)
            t0, nxt = fs[i]["ms"], 0
            print(f"-- event {k} tick {fs[i]['tick']}")
            print(f"{'ms':>6} {'loaded':>6} {'fresh':>5} {'ghost':>5} {'hole':>5} {'gap':>5}   (in the frustum)")
            for j in range(i, end):
                f = fs[j]
                if f["ms"] - t0 >= nxt:
                    nxt += a.step
                    ok, gh, ho, gap = counts(f)
                    print(f"{f['ms'] - t0:6.0f} {sum(f['loaded']):6d} {ok:5d} {gh:5d} {ho:5d} {gap:5d}")
                if f["ms"] - t0 > a.span:
                    break


def series(a):
    fs = frames(RESULTS / f"{a.tag}.log")
    rows = analyse(fs)
    last = -999
    for f, r in zip(fs, rows):
        if a.lo <= f["tick"] <= a.hi and f["tick"] - last >= a.step:
            last = f["tick"]
            print(f"ms {r[0]:9.0f} tick {r[1]:5d} cam {f['cx']:4d},{f['cz']:4d} loaded {r[2]:4d} meshed {r[3]:4d} gap {r[4]:4d} farmeshed {r[5]}")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("client", choices=["vanilla", "rust"])
    r.add_argument("--tag", default=None)
    r.add_argument("--view", type=int, default=10)
    r.add_argument("--exe", default=None)
    r.add_argument("--env", action="append", default=[])
    r.add_argument("--events", default=None)
    r.add_argument("--stand", type=int, default=700)
    r.add_argument("--tp", type=int, default=1500)
    r.add_argument("--kill2", type=int, default=2300)
    r.add_argument("--end", type=int, default=3100)
    r.add_argument("--width", type=int, default=854)
    r.add_argument("--height", type=int, default=480)
    r.add_argument("--timeout", type=int, default=900)
    p = sub.add_parser("report")
    p.add_argument("tags", nargs="+")
    p.add_argument("--maps", type=int, nargs="*")
    t = sub.add_parser("table")
    t.add_argument("tags", nargs="+")
    t.add_argument("--step", type=int, default=500)
    t.add_argument("--span", type=int, default=8000)
    q = sub.add_parser("series")
    q.add_argument("tag")
    q.add_argument("lo", type=int)
    q.add_argument("hi", type=int)
    q.add_argument("step", type=int)
    a = ap.parse_args()
    if a.cmd == "series":
        series(a)
    elif a.cmd == "table":
        table(a)
    elif a.cmd == "run":
        a.tag = a.tag or a.client
        run(a)
    else:
        report(a)


if __name__ == "__main__":
    main()
