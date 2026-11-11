"""SEEDGEN-LOD S1: how long the client's seed source takes to fill the distant terrain, and what it costs, on the PC (GPU machine; the exe is cross-built on the VM).

    python -I tools/scripts/lod_seed_fill.py --exe target/cross/dist/mc-client.exe [--distance 80] [--view 12] [--threads 0] [--warm 2400] [--shot out.png]

The real game on the bench world of `lod_seam_shots.py` (single player; `gen` makes it): the render distance `--view`, the distant terrain on to `--distance` chunks,
`lod_seed=on` with `--threads` workers (0 = Auto), the player standing at the spawn. `MC_LOD_LOG=1` makes the client print `[lod-seed] filled: ...` when the view has nothing
more to ask and `[lod] seed: SeedStats{..}` every 30 s; this script runs the game (through bgproc: no focus, no cursor), keeps the log and prints those lines. A picture is
taken at the end (`--shot`). The cache of the run is empty (a fresh game folder), so the fill is cold.
"""
import argparse
import os
import re
import shutil
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_seam_shots as ls  # noqa: E402
import chunk_insert_bench as cb  # noqa: E402
import setup_reference as s  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--distance", type=int, default=80)
    ap.add_argument("--view", type=int, default=12)
    ap.add_argument("--threads", type=int, default=0)
    ap.add_argument("--warm", type=int, default=2400, help="ticks the player stands at the spawn (20 a second)")
    ap.add_argument("--timeout", type=int, default=420)
    ap.add_argument("--shot", default="")
    ap.add_argument("--seed", choices=["on", "off"], default="on")
    ap.add_argument("--label", default="seedfill")
    a = ap.parse_args()
    out = Path(os.environ.get("MC_SEED_OUT", "U:/mcwt/reports/lod-seed"))
    out.mkdir(parents=True, exist_ok=True)
    g = ls.WORK / f"game-{a.label}"
    shutil.rmtree(g, ignore_errors=True)
    ls.pb.write_options(g, {"viewDistance": "0"})
    ls.fresh_world(g)
    # (a fresh game folder: the cache starts empty, so the fill is cold)
    shutil.rmtree(g / "lodcache", ignore_errors=True)
    gfx = ["renderer=vulkan", f"render_distance={a.view}", "lod=on", f"lod_distance={a.distance}", "lod_quality=balanced", "client_relight=off", "terrain_path=native",
           f"lod_seed={a.seed}", f"lod_seed_threads={a.threads}"]
    (g / "rust-graphics.txt").write_text("\n".join(gfx) + "\n", encoding="utf-8")
    x, z = cb.spawn()
    spec = ls.WORK / f"spec-{a.label}.txt"
    spec.write_text(ls.spec_text(x, 100.0, z, a.warm, 0.0, 8.0))
    shot = a.shot or str(out / f"{a.label}-rd{a.view}-d{a.distance}.png")
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1",
               MC_SHOT_AGES=f"{ls.SETTLE + a.warm - 40}:{shot}", **dict(v.split("=", 1) for v in cb.GFX))
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", "1280", "--height", "720"]
    log = out / f"{a.label}-rd{a.view}-d{a.distance}-t{a.threads}.log"
    t0 = time.time()
    cb.run_client(cmd, env, log, g, a.timeout)
    print(f"run took {time.time() - t0:.0f} s; log {log}")
    text = log.read_text(errors="replace")
    for line in text.splitlines():
        if re.search(r"\[lod-seed\]|\[lod\] seed|terrain from the seed|\[lod\] IngestStats|\[lod\] view", line):
            print(line[:300])
    print("picture:", shot, "exists" if Path(shot).exists() else "MISSING")


if __name__ == "__main__":
    main()
