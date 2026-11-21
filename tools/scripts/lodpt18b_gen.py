"""LOD-PT0718-B: a bench world at a chosen spot (a village): like chunk_insert_bench.py gen, but the second run loads the chunks round (x, z) instead of round the spawn.

    MC_CI_DIR=D:/mc-offload/scratch/<id>/vb python -I tools/scripts/lodpt18b_gen.py --exe mc-client.exe --seed 4242 --x 300 --z -200 [--view 24] [--warm 3000]

Writes WORK/world (the bench world, the same layout lod_look_shots.py reads) and WORK/spawn.txt (= x z, so the rig's scenes stand there).
"""
import argparse
import os
import re
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import chunk_insert_bench as cb  # noqa: E402
import perf_bench as pb  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--seed", type=int, default=4242)
    ap.add_argument("--x", type=float, required=True)
    ap.add_argument("--z", type=float, required=True)
    ap.add_argument("--view", type=int, default=24)
    ap.add_argument("--warm", type=int, default=3000)
    a = ap.parse_args()
    cb.RESULTS.mkdir(parents=True, exist_ok=True)
    game = cb.WORK / "game-gen"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    log = cb.RESULTS / "gen0.log"
    sp = cb.WORK / "spec-gen.txt"
    sp.write_text(cb.spec(0.5, 100, 0.5, 60))
    cb.run_client(cb.client_cmd(a.exe, game) + ["--open", f"new:{a.seed}"], cb.env_for(sp, cb.RESULTS / "gen0.frames", 4, ["MC_INTEGRATED_VIEW=4"]), log, game, 300)
    if not re.search(r"spawned at", log.read_text(errors="replace")):
        raise SystemExit("no spawn in the log: " + log.read_text(errors="replace")[-1500:])
    (cb.WORK / "spawn.txt").write_text(f"{a.x} {a.z}\n")
    sp.write_text(cb.spec(a.x, 100, a.z, a.warm))
    log = cb.RESULTS / "gen1.log"
    shutil.copytree(game / "saves" / f"Preview {a.seed}", game / "saves" / "bench")
    cb.run_client(cb.client_cmd(a.exe, game) + ["--integrated", str(game / "saves" / "bench")], cb.env_for(sp, cb.RESULTS / "gen1.frames", a.view, [f"MC_INTEGRATED_VIEW={a.view}"]), log, game, 3600)
    save = game / "saves" / "bench"
    n = sum(1 for _ in (save / "region").glob("*.mca")) if (save / "region").exists() else 0
    print(f"saved world: {n} region files")
    if cb.WORLD.exists():
        shutil.rmtree(cb.WORLD)
    shutil.copytree(save, cb.WORLD)


main()
