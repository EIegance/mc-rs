"""The seam pictures of the full detail ring (GP-1 R1, docs/extensions/perf/GPU-PLAN.md section "Judging it"): the real game on the bench world with the
distant terrain on, at render distance R, in three variants per camera:

  A  ring off: real chunks out to R, the distant terrain beyond (what the game draws today with `lod` on)
  B  ring on, N chunks: real chunks out to N, the distant terrain's finest level from there
  C  the heat map |A - B| x 8 (red on grey), plus the numbers

and a control, `ctl`: the ring on with N = R, which must be pixel for pixel A (the ring changes nothing inside N). A "pan" is nine pictures of one
camera moving a block between two of them along a line across the seam (a strip of A and one of B: sparkles and pops show as differences between neighbours).

    python -I tools/scripts/lod_seam_shots.py gen   --exe mc-client.exe            make the bench world (once; chunk_insert_bench.py's, view 32)
    python -I tools/scripts/lod_seam_shots.py shots --exe mc-client.exe [--views 16,24,32] [--n 8] [--scenes N,E] [--pans] [--size 1920x1080]
    python -I tools/scripts/lod_seam_shots.py shots --exe mc-client.exe --views 16 --scenes N --warm 1500 --first   (a cold cache: wait for the import)

Output (default `U:/mcwt/reports/lod-ring/`): `rd<R>-n<N>-<scene>-{off,ring,ctl,heat}.png`, `...-pan-{off,ring}-<k>.png` and the strips, `numbers.txt`. The game
runs through bgproc (no focus, no cursor); the world and the game folder are this script's own copies (MC_SEAM_DIR). The scenes are cameras round the
spawn of the bench world (a compass direction each): they show whatever that world has there, not a chosen biome.
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
WORK = Path(os.environ.get("MC_SEAM_DIR", "U:/mcwt/agent-a75ff05a546223829-bench"))
os.environ.setdefault("MC_CI_DIR", str(WORK))
import bgproc  # noqa: E402
import chunk_insert_bench as cb  # noqa: E402
import perf_bench as pb  # noqa: E402
import rig_creative  # noqa: E402
import screendiff  # noqa: E402
import setup_reference as s  # noqa: E402

OUT = Path(os.environ.get("MC_SEAM_OUT", "U:/mcwt/reports/lod-ring"))
SETTLE = 40  # the ticks bench.rs counts before the path's tick 0

# scene -> (yaw, pitch, height): MC's yaw 0 looks to +z, -90 to +x; the camera stands at the bench world's spawn
SCENES = {"S": (0.0, 8.0, 100.0), "E": (-90.0, 8.0, 100.0), "N": (180.0, 8.0, 100.0), "W": (90.0, 8.0, 100.0)}


def gfx_text(view, ring, n):
    lines = ["renderer=vulkan", f"render_distance={view}", "lod=on", f"lod_distance={min(256, view + 24)}", "lod_quality=balanced", "client_relight=off", "terrain_path=native"]
    if ring:
        lines += ["lod_ring=on", f"lod_ring_chunks={n}"]
    return "\n".join(lines) + "\n"


def spec_text(x, y, z, warm, yaw, pitch, fly=0, speed=1.0, flyyaw=0.0, extra=None):
    k = {"x": x, "y": y, "z": z, "warm": warm, "spin": 0, "fly": fly, "speed": speed, "flyyaw": flyyaw, "yaw": yaw, "pitch": pitch, "steady": 1, "tail": 0}
    k.update(extra or {})  # (LOD-V2 V2-0: daytime / clear / zoom / zoom_at, the keys of client/src/bench.rs)
    return "".join(f"{a}={b}\n" for a, b in k.items())


def fresh_world(g):
    """The bench world as it was made, in the game's saves (the world time and what the last run changed start over: every run sees the same sky and trees); the
    LOD cache of the game folder is kept, so it fills once: the id file in the save names it (`lod_client::cache_root`)."""
    idf = cb.WORLD / "lod-world-id.txt"
    if not idf.exists():
        idf.write_text("bench\n" + "%016x\n" % 0x5EA11C0DE, encoding="utf-8")
    # (the game keeps its settings in rust-extensions.txt once it has written it, and reads the graphics file only to migrate: a new run starts without it)
    for name in ("rust-extensions.txt", "rust-extensions.txt.old", "rust-graphics.txt.old"):
        (g / name).unlink(missing_ok=True)
    save = g / "saves" / "bench"
    shutil.rmtree(save, ignore_errors=True)
    shutil.copytree(cb.WORLD, save)
    # (the pinned camera body must not be pulled back by the server: see rig_creative.py)
    rig_creative.creative_world(save)


def game_dir(view):
    g = WORK / f"game-seam-{view}"
    pb.write_options(g, {"viewDistance": "0"})
    fresh_world(g)
    return g


def run_one(a, view, variant, n, scene, shots, warm, fly=0, label=""):
    """One game run; `shots` is [(path_tick, file)]; returns the files made."""
    g = game_dir(view)
    ring = not variant.startswith("off")
    (g / "rust-graphics.txt").write_text(gfx_text(view, ring, n), encoding="utf-8")
    x, z = cb.spawn()
    yaw, pitch, y = SCENES[scene]
    spec = WORK / f"spec-seam-{view}-{variant}-{scene}{label}.txt"
    spec.write_text(spec_text(x, y, z, warm, yaw, pitch, fly=fly, flyyaw=yaw + 90.0))
    w, h = a.size
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(view), MC_LOD_LOG="1",
               MC_SHOT_AGES=",".join(f"{SETTLE + t}:{f}" for t, f in shots), **dict(x.split("=", 1) for x in cb.GFX))
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    log = OUT / f"run-rd{view}-{variant}-{scene}{label}.log"
    cb.run_client(cmd, env, log, g, a.timeout)
    made = [f for _, f in shots if Path(f).exists()]
    if len(made) != len(shots):
        print(f"  {variant}/{scene}: only {len(made)} of {len(shots)} pictures; log tail:\n" + log.read_text(errors="replace")[-600:])
    return made


def diff_stats(a_png, b_png, heat_png=None, gain=8):
    w, h, A = screendiff.read_png(a_png)
    _, _, B = screendiff.read_png(b_png)
    n = w * h
    heat = bytearray(n * 3)
    changed, total, worst = 0, 0, []
    for i in range(0, n * 3, 3):
        d0, d1, d2 = abs(A[i] - B[i]), abs(A[i + 1] - B[i + 1]), abs(A[i + 2] - B[i + 2])
        m = max(d0, d1, d2)
        total += d0 + d1 + d2
        if m:
            changed += 1
            worst.append(m)
        g = (A[i] + A[i + 1] + A[i + 2]) // 12  # a dimmed grey copy of A
        if heat_png is not None:
            v = min(255, m * gain)
            heat[i], heat[i + 1], heat[i + 2] = (max(g, v), g, g) if m else (g, g, g)
    if heat_png is not None:
        screendiff.write_png(heat_png, w, h, bytes(heat))
    worst.sort()
    p99 = worst[int((len(worst) - 1) * 0.99)] if worst else 0
    return {"w": w, "h": h, "changed_pct": 100.0 * changed / n, "mean": total / (n * 3.0), "mean_changed": (total / (3.0 * changed)) if changed else 0.0, "p99": p99, "max": worst[-1] if worst else 0}


def side_by_side(paths, out):
    """Pictures of equal size next to each other (a strip)."""
    imgs = [screendiff.read_png(p) for p in paths]
    w, h = imgs[0][0], imgs[0][1]
    rows = bytearray()
    for y in range(h):
        for iw, _, data in imgs:
            rows += data[y * iw * 3:(y + 1) * iw * 3]
    screendiff.write_png(out, w * len(imgs), h, bytes(rows))


def shots(a):
    OUT.mkdir(parents=True, exist_ok=True)
    lines = []
    for view in map(int, a.views.split(",")):
        n = a.n
        for scene in a.scenes.split(","):
            stem = OUT / f"rd{view}-n{n}-{scene}"
            tick = a.warm - 10
            files = {}
            variants = [("off", n), ("ring", n)] + ([("ctl", view), ("off2", n)] if not a.no_control else [])
            for variant, nn in variants:
                other = cb.wait_idle(60)
                f = Path(f"{stem}-{variant}.png")
                if f.exists():
                    f.unlink()
                run_one(a, view, variant, nn, scene, [(tick, str(f))], a.warm)
                files[variant] = f
                if other:
                    lines.append(f"  (note: {other} other client(s) were running during {variant})")
            if not all(f.exists() for f in files.values()):
                lines.append(f"rd{view} n{n} {scene}: pictures missing")
                continue
            heat = Path(f"{stem}-heat.png")
            r = diff_stats(files["off"], files["ring"], heat)
            line = f"rd{view} n{n} {scene}: ring vs off: {r['changed_pct']:.3f} % of the pixels differ, mean |d| {r['mean']:.3f} (over the changed ones {r['mean_changed']:.1f}), p99 {r['p99']}, max {r['max']}"
            if "ctl" in files:
                c = diff_stats(files["off"], files["ctl"])
                line += f"; control (N = R) vs off: {c['changed_pct']:.4f} % differ (must be 0)"
            if "off2" in files:
                c = diff_stats(files["off"], files["off2"])
                line += f"; the same ring-off run again: {c['changed_pct']:.4f} % differ (the noise floor)"
            side_by_side([files["off"], files["ring"], heat], Path(f"{stem}-abc.png"))
            print(line, flush=True)
            lines.append(line)
        if a.pans:
            pan(a, view, lines)
    (OUT / "numbers.txt").open("a", encoding="utf-8").write("".join(l + "\n" for l in lines))


def pan(a, view, lines):
    """Nine pictures a block apart along a line across the seam, ring off and ring on, as strips and as the largest change between neighbours."""
    n, scene = a.n, a.pan_scene
    for variant in ("off", "ring"):
        files = [OUT / f"rd{view}-n{n}-{scene}-pan-{variant}-{k}.png" for k in range(9)]
        for f in files:
            f.unlink(missing_ok=True)
        t0 = a.warm
        run_one(a, view, variant, n, scene, [(t0 + 2 + k, str(f)) for k, f in enumerate(files)], a.warm, fly=40, label="-pan")
        ok = [f for f in files if f.exists()]
        if len(ok) == 9:
            # 3 x 3 contact sheet
            rows = []
            for r in range(3):
                side_by_side(ok[r * 3:(r + 1) * 3], OUT / f"_row{r}.png")
                rows.append(OUT / f"_row{r}.png")
            imgs = [screendiff.read_png(p) for p in rows]
            w, h = imgs[0][0], imgs[0][1]
            screendiff.write_png(OUT / f"rd{view}-n{n}-{scene}-pan-{variant}.png", w, h * 3, b"".join(i[2] for i in imgs))
            for p in rows:
                p.unlink(missing_ok=True)
            steps = [diff_stats(ok[k], ok[k + 1])["mean"] for k in range(8)]
            lines.append(f"rd{view} n{n} {scene} pan {variant}: mean |d| between neighbours {', '.join(f'{x:.2f}' for x in steps)}")
            print(lines[-1], flush=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--warm", type=int, default=2400)
    r = sub.add_parser("shots")
    r.add_argument("--exe", required=True)
    r.add_argument("--views", default="16,24,32")
    r.add_argument("--n", type=int, default=8)
    r.add_argument("--scenes", default="S,E")
    r.add_argument("--pans", action="store_true")
    r.add_argument("--pan-scene", default="E")
    r.add_argument("--warm", type=int, default=900, help="ticks the camera stands before the picture (the cache fills meanwhile)")
    r.add_argument("--size", default="1920x1080")
    r.add_argument("--no-control", action="store_true")
    r.add_argument("--timeout", type=int, default=1800)
    a = ap.parse_args()
    if a.cmd == "gen":
        return cb.gen(a)
    a.size = tuple(int(v) for v in a.size.split("x"))
    return shots(a)


if __name__ == "__main__":
    sys.exit(main())
