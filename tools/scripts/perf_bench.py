"""Slice Q19: the original 1.6.4 client and the Rust client on the same world, view distance and camera path, timed per frame.

    python -I tools/scripts/perf_bench.py gen [--seed 4242]            generate the bench world with the original client (once)
    python -I tools/scripts/perf_bench.py run vanilla|rust EXE... [--view 10] [--render 0] [--tag T] [--warm N]
    python -I tools/scripts/perf_bench.py table TAG...                 stats of finished runs

A run copies the generated world (run/perf/world-<seed>) into a fresh game directory, writes the options (fancy graphics, smooth
lighting, clouds, "Max FPS" = max, no vsync), and plays the scripted path of the spec file: `warm` ticks standing at the start while the
terrain fills, a 360 degree look-around (`spin`), then `fly` ticks of flight (200 blocks). The original client is
`tools/perf/PerfBench.java` (a Minecraft subclass: the frame hook is the toast render, the path is pinned after every tick); the
Rust client reads the same spec (`MC_BENCH_SPEC`, crates/client/src/bench.rs) and writes `MC_FRAME_LOG`. Output: run/perf/results/<tag>.csv
(frame,bt,wall_ms,ticks,tick_ms) and the statistics per phase.
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import oracle as o  # noqa: E402
import setup_reference as s  # noqa: E402

SRC = s.ROOT / "tools" / "perf"
WORK = Path(os.environ.get("MC_PERF_DIR", "U:/mcwt/q19"))
BUILD = WORK / "build"
RESULTS = WORK / "results"

OPTIONS = {
    "music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0",
    "guiScale": "0", "particles": "0", "fancyGraphics": "true", "ao": "2", "clouds": "true", "fpsLimit": "0",
    "anaglyph3d": "false", "advancedOpengl": "false", "enableVsync": "false", "fullscreen": "false",
    "difficulty": "0", "skin": "Default", "lang": "en_US", "viewDistance": "0",
}


no_activate = bgproc.no_activate  # (kept for the scripts that import it; the one helper is bgproc.py)


def compile_bench():
    classes = BUILD / "classes"
    s.clear_dir(BUILD)
    classes.mkdir(parents=True, exist_ok=True)
    o.nested_tiny()
    libs = [str(p) for p in s.library_jars()]
    srcs = [*(str(p) for p in sorted(SRC.glob("*.java"))), *(str(p) for p in o.COMMON_SRC.rglob("*.java"))]
    subprocess.run([str(s.JDK8 / "bin" / "javac"), "-encoding", "UTF-8", "-nowarn", "-cp", os.pathsep.join([str(o.NAMED), *libs]),
                    "-d", str(classes), *srcs], check=True)
    jar = BUILD / "perfbench-official.jar"
    o.remap_to_official(classes, [str(o.NAMED), *libs], jar)
    return os.pathsep.join([str(jar), str(s.GAME / "client.jar"), *libs])


def spec_text(a, mode="bench"):
    lines = {
        "seed": a.seed, "save": "bench", "view": a.view, "x": a.x, "y": a.y, "z": a.z, "warm": a.warm, "spin": a.spin, "fly": a.fly,
        "speed": getattr(a, "speed", 0.5), "flyyaw": -90, "width": a.width, "height": a.height, "mode": mode,
    }
    return "".join(f"{k}={v}\n" for k, v in lines.items())


def write_options(game, extra):
    game.mkdir(parents=True, exist_ok=True)
    opts = dict(OPTIONS, **extra)
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")


def world_dir(seed):
    return WORK / f"world-{seed}"


def gen(a):
    cp = compile_bench()
    game = WORK / "gen-game"
    if game.exists():
        shutil.rmtree(game)
    write_options(game, {})
    a.view, a.warm, a.spin, a.fly = 15, 300, 0, 400
    spec = WORK / "spec-gen.txt"
    spec.write_text(spec_text(a, "gen"))
    cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx2G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={o.NESTED_TINY}", "-cp", cp,
           "perf.PerfBench", str(spec), str(game), str(s.ASSETS / "virtual" / "legacy"), str(WORK / "unused.csv")]
    t = time.time()
    r = bgproc.run_background(cmd, cwd=game, timeout=1800, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (WORK / "gen.log").write_text(r.stdout, encoding="utf-8")
    save = game / "saves" / "bench"
    if not save.exists():
        print(r.stdout[-3000:])
        raise SystemExit("no world saved")
    if world_dir(a.seed).exists():
        shutil.rmtree(world_dir(a.seed))
    shutil.copytree(save, world_dir(a.seed))
    print(f"world generated in {time.time() - t:.0f} s -> {world_dir(a.seed)}")


def run(a):
    if not world_dir(a.seed).exists():
        raise SystemExit("no world: run `gen` first")
    RESULTS.mkdir(parents=True, exist_ok=True)
    tag = a.tag
    game = WORK / f"game-{tag}"
    if game.exists():
        shutil.rmtree(game)
    write_options(game, {"viewDistance": str(a.render)})
    shutil.copytree(world_dir(a.seed), game / "saves" / "bench")
    spec = WORK / f"spec-{tag}.txt"
    spec.write_text(spec_text(a))
    out_csv = RESULTS / f"{tag}.csv"
    log = RESULTS / f"{tag}.log"
    t = time.time()
    proc = None
    try:
        if a.client == "vanilla":
            cp = compile_bench() if a.compile else str(BUILD / "perfbench-official.jar") + os.pathsep + os.pathsep.join([str(s.GAME / "client.jar"), *map(str, s.library_jars())])
            cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx2G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={o.NESTED_TINY}", "-cp", cp,
                   "perf.PerfBench", str(spec), str(game), str(s.ASSETS / "virtual" / "legacy"), str(out_csv)]
            env = None
        else:
            cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "bench"),
                   "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
            env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_FRAME_LOG=str(RESULTS / f"{tag}.frames"), MC_NO_FOCUS="1", MC_OPT_ITEM_MODEL_FIX="off",
                       MC_INTEGRATED_VIEW=str(a.view), **dict(kv.split("=", 1) for kv in a.env))
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
    if a.client == "rust":
        convert_frames(RESULTS / f"{tag}.frames", out_csv)
    if not out_csv.exists():
        print(log.read_text(errors="replace")[-2000:])
        raise SystemExit(f"{tag}: no result")
    print(f"{tag}: run in {time.time() - t:.0f} s")
    stats(tag, a.warm, a.spin, a.fly)


def convert_frames(frames, out_csv):
    """The Rust client's MC_FRAME_LOG -> the CSV the original writes (frame,bt,wall_ms,ticks,tick_ms)."""
    if not frames.exists():
        return
    lines = frames.read_text(encoding="utf-8").splitlines()
    names = next(l for l in lines if l.startswith("names ")).split()[1:]
    start = lines.index(next(l for l in lines if l.startswith("names "))) + 1
    ib, it, itk = names.index("#bt"), names.index("#ticks"), names.index("ticks") if "ticks" in names else -1
    icpu = names.index("cpu_total") if "cpu_total" in names else -1
    out = ["frame,bt,wall_ms,ticks,tick_ms,chunk_updates,cpu_ms"]
    for l in lines[start:]:
        p = l.split()
        cols = p[2:]
        out.append(f"{p[0]},{int(float(cols[ib]))},{p[1]},{int(float(cols[it]))},{cols[itk] if itk >= 0 else 0},0,{cols[icpu] if icpu >= 0 else 0}")
    out_csv.write_text("\n".join(out) + "\n")


def load(tag):
    rows = []
    for l in (RESULTS / f"{tag}.csv").read_text().splitlines()[1:]:
        f, bt, wall, ticks, tick_ms, _, cpu = l.split(",")
        rows.append((int(bt), float(wall), int(ticks), float(tick_ms), float(cpu)))
    return rows


EDGES = [2, 4, 6, 8, 12, 16, 25, 50]


def phase_stats(rows):
    w = sorted(r[1] for r in rows)
    n = len(w)
    total = sum(w)
    worst = w[int(n * 0.99):] or w[-1:]
    hist = [0] * (len(EDGES) + 1)
    for x in w:
        hist[sum(1 for e in EDGES if x >= e)] += 1
    tick_frames = [r[3] for r in rows if r[2] > 0]
    return {
        "frames": n, "fps": 1000.0 * n / total, "p50": w[n // 2], "p90": w[int(n * 0.9)], "p99": w[int(n * 0.99)], "max": w[-1],
        "low1": 1000.0 / (sum(worst) / len(worst)), "hist": hist,
        "tick_ms": statistics.mean(tick_frames) if tick_frames else 0.0, "ticks_per_frame": sum(r[2] for r in rows) / n,
        "cpu": sum(r[4] for r in rows) / n,
    }


def stats(tag, warm, spin, fly):
    rows = load(tag)
    ph = {
        "warm": [r for r in rows if r[0] < warm],
        "spin": [r for r in rows if warm <= r[0] < warm + spin],
        "fly": [r for r in rows if warm + spin <= r[0] < warm + spin + fly],
    }
    print(f"{'phase':5} {'frames':>7} {'avg fps':>8} {'1% low':>7} {'p50 ms':>7} {'p90':>6} {'p99':>6} {'max':>7} {'tick ms':>8} {'cpu ms':>7}   histogram (<2,<4,<6,<8,<12,<16,<25,<50,>=50 ms)")
    for name in ("warm", "spin", "fly"):
        r = ph[name]
        if not r:
            continue
        st = phase_stats(r)
        print(f"{name:5} {st['frames']:7d} {st['fps']:8.1f} {st['low1']:7.1f} {st['p50']:7.2f} {st['p90']:6.2f} {st['p99']:6.2f} {st['max']:7.1f} {st['tick_ms']:8.2f} {st['cpu']:7.2f}   {st['hist']}")


def spans(tag, warm, spin, fly, phase):
    """Mean / median / p90 of the Rust client's CPU spans (ms per frame) in one phase of a run."""
    lines = (RESULTS / f"{tag}.frames").read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    lo, hi = {"warm": (0, warm), "spin": (warm, warm + spin), "fly": (warm + spin, warm + spin + fly)}[phase]
    cols = {n: [] for n in names}
    walls = []
    ib = names.index("#bt")
    for l in lines[ni + 1:]:
        p = l.split()
        v = p[2:]
        if lo <= float(v[ib]) < hi:
            walls.append(float(p[1]))
            for n, x in zip(names, v):
                cols[n].append(float(x))
    n = len(walls)
    print(f"{tag} {phase}: {n} frames, wall mean {sum(walls) / n:.3f} ms")
    rows = []
    for name in names:
        if name.startswith("#"):
            continue
        v = sorted(cols[name])
        rows.append((sum(v) / n, name, v[n // 2], v[int(n * 0.9)]))
    rows.sort(reverse=True)
    print(f"{'span':14} {'mean':>8} {'p50':>8} {'p90':>8}")
    for mean, name, p50, p90 in rows:
        print(f"{name:14} {mean:8.3f} {p50:8.3f} {p90:8.3f}")
    for name in names:
        if name.startswith("#") and name not in ("#bt", "#dirty"):
            print(f"{name:14} {sum(cols[name]) / n:8.3f} per frame")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("gen", "run"):
        p = sub.add_parser(name)
        p.add_argument("--seed", type=int, default=4242)
        p.add_argument("--x", type=float, default=0.5)
        p.add_argument("--y", type=float, default=100.0)
        p.add_argument("--z", type=float, default=0.5)
        p.add_argument("--width", type=int, default=1280)
        p.add_argument("--height", type=int, default=720)
        p.add_argument("--warm", type=int, default=1200)
        p.add_argument("--spin", type=int, default=200)
        p.add_argument("--fly", type=int, default=400)
        p.add_argument("--speed", type=float, default=0.5, help="blocks per tick of the flight phase (walking 0.215, sprinting 0.28)")
        if name == "run":
            p.add_argument("client", choices=["vanilla", "rust"])
            p.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
            p.add_argument("--view", type=int, default=10, help="the integrated server's view distance")
            p.add_argument("--render", type=int, default=0, help="options viewDistance: 0 far (16 chunks), 1 normal (8), 2 short, 3 tiny")
            p.add_argument("--tag", required=True)
            p.add_argument("--timeout", type=int, default=900)
            p.add_argument("--compile", action="store_true")
            p.add_argument("--env", action="append", default=[], help="KEY=VALUE for the Rust client")
    t = sub.add_parser("table")
    t.add_argument("tags", nargs="+")
    t.add_argument("--warm", type=int, default=1200)
    t.add_argument("--spin", type=int, default=200)
    t.add_argument("--fly", type=int, default=400)
    sp = sub.add_parser("spans")
    sp.add_argument("tag")
    sp.add_argument("phase", choices=["warm", "spin", "fly"])
    sp.add_argument("--warm", type=int, default=1200)
    sp.add_argument("--spin", type=int, default=200)
    sp.add_argument("--fly", type=int, default=400)
    a = ap.parse_args()
    if a.cmd == "spans":
        spans(a.tag, a.warm, a.spin, a.fly, a.phase)
    elif a.cmd == "gen":
        gen(a)
    elif a.cmd == "run":
        run(a)
    else:
        for tag in a.tags:
            print(tag)
            stats(tag, a.warm, a.spin, a.fly)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
