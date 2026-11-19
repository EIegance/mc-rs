"""DEEP-SLOW-CHUNKS: the main thread's frame cost (MC_FRAME_LOG spans) standing still at a given eye in the world `crates/mc-server/tests/deep_view_scene.rs`
wrote, so the Deep (y -98, in its tunnel) and the surface (y 70) are timed on the same scene, same render distance, same client.

    python -I tools/scripts/deep_chunks_bench.py --exe EXE --world WORLD_DIR --out DIR [--render-distance 12] [--warm 600] [--at NAME:X:Y:Z[:ENV=V...]]

One client run per eye through the bench path (`MC_BENCH_SPEC`: the eye pinned, standing for `warm` ticks) on the PC's GPU in the background (bgproc: no
focus). Prints the frame log's summary (the spans of the world update, `#dirty` / `#sections` counts) over the frames after `--skip` ticks of loading and
the frame time over those frames; `--out DIR/<name>.log` keeps the whole frame log.
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

SPANS = ("updatechunks", "collect_dirty", "take_next", "ahead_start", "ahead_predict", "mesh_inline", "mesh_upload", "integrate", "defer_take", "cull", "terrain", "#dirty", "#sections")


def parse_log(path):
    """(names, rows) of a frame log: rows are [frame, wall_ms, span values...]."""
    names, rows = [], []
    for ln in Path(path).read_text(encoding="utf-8").splitlines():
        if ln.startswith("names "):
            names = ln.split()[1:]
        elif names and ln and ln[0].isdigit():
            rows.append([float(v) for v in ln.split()])
    return names, rows


def report(path, skip_frames):
    names, rows = parse_log(path)
    rows = rows[skip_frames:]
    if not rows:
        return {}
    out = {"frames": len(rows), "wall_avg": statistics.mean(r[1] for r in rows), "wall_p90": sorted(r[1] for r in rows)[int(len(rows) * 0.9)]}
    for n in SPANS:
        if n in names:
            i = 2 + names.index(n)
            vals = [r[i] for r in rows]
            out[n] = (statistics.mean(vals), max(vals))
    return out


def run_one(a, name, env_extra, x, y, z, yaw, pitch):
    game = pb.WORK / f"game-dc-{name}"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    shutil.copytree(a.world, game / "saves" / "dv")
    (game / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.render_distance}\nclient_relight=off\nterrain_path=native\n", encoding="utf-8")
    spec = pb.WORK / f"spec-dc-{name}.txt"
    spec.write_text(f"x={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\nwarm={a.warm}\nspin=0\nfly=0\ntail=0\nmode=bench\n")
    log = Path(a.out) / f"{name}.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.render_distance)), MC_FRAME_LOG=str(log), **env_extra)
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "dv"),
           "--graphics", str(game / "rust-graphics.txt"), "--username", "Shot", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    proc = None
    try:
        with open(Path(a.out) / f"{name}.out", "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
        shutil.rmtree(game, ignore_errors=True)
    if not log.exists():
        print(name, "NO LOG", flush=True)
        return None
    r = report(log, a.skip)
    print(name, " ".join(f"{k}={v[0]:.2f}/{v[1]:.2f}" if isinstance(v, tuple) else f"{k}={v:.2f}" for k, v in r.items()), flush=True)
    return r


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--world", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--render-distance", type=int, default=12)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--warm", type=int, default=600)
    ap.add_argument("--skip", type=int, default=200, help="frames dropped from the statistics (the world loads)")
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--tag", default="")
    ap.add_argument("--env", action="append", default=[], help="KEY=VALUE for every run (a path may hold a colon here)")
    ap.add_argument("--at", action="append", default=[], help="NAME:X:Y:Z[:YAW:PITCH][:ENV=V ...] (instead of the standard deep / surface eyes)")
    a = ap.parse_args()
    jobs = []
    for spec in a.at:
        f = spec.split(":")
        look = [float(v) for v in f[4:6]] if len(f) > 5 and "=" not in f[4] else [-90.0, 0.0]
        env = dict(kv.split("=", 1) for kv in f[6 if len(f) > 5 and "=" not in f[4] else 4:])
        jobs.append((f[0], env, float(f[1]), float(f[2]), float(f[3]), look[0], look[1]))
    if not jobs:
        jobs = [("deep" + a.tag, {}, -6.5, -98.0, 8.5, -90.0, 0.0), ("surface" + a.tag, {}, -6.5, 70.0, 8.5, -90.0, 0.0)]
    common = dict(kv.split("=", 1) for kv in a.env)
    for name, env, x, y, z, yaw, pitch in jobs:
        run_one(a, name, {**common, **env}, x, y, z, yaw, pitch)
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main())
