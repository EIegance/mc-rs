"""LOD water rig (lod-water-0721): screenshots of the cameras `lodwater_find.py` found, through the LOD look rig (lod_look_shots.py: bgproc / pc_gate, no focus, low power).

    python -I tools/scripts/lodwater_shots.py --exe mc-client.exe --spots spots.json --out DIR --tag before [--scenes W0,W1] [--view 8] [--n 4]
                                              [--rig-water] [--views 0,1,8] [--size 1280x720] [--warm 1600] [--prime]

One game run a scene: pictures `<scene>-L.png` (the normal picture) and `<scene>-D<k>@<k>.png` for each debug view in `--views` (1 level colours, 8 water tops only, 10 mask ...).
`--rig-water` sets MC_LODWATER_BIOME=1 (the rig-only per-biome water tint of both renderers). `--truth` makes the picture with `lod` off (real chunks to the view distance).
"""
import argparse
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lod_look_shots as ll  # noqa: E402

ss, cb = ll.ss, ll.cb


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--spots", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--tag", default="w")
    ap.add_argument("--scenes", default="")
    ap.add_argument("--view", type=int, default=8)
    ap.add_argument("--n", type=int, default=4)
    ap.add_argument("--rig-water", action="store_true")
    ap.add_argument("--views", default="")
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("--warm", type=int, default=1600)
    ap.add_argument("--timeout", type=int, default=1800)
    ap.add_argument("--prime", action="store_true", help="one long run first (fills the distant-terrain cache of the tag)")
    ap.add_argument("--truth", action="store_true")
    ap.add_argument("--env", action="append", default=[], help="K=V for the game (repeatable)")
    ap.add_argument("--ticks", default="", help="more pictures of the run at these ticks (names <scene>-t<tick>-L.png), the last one is the run's end")
    ap.add_argument("--quality", default="balanced")
    ap.add_argument("--lod-distance", type=int, default=None)
    a = ap.parse_args()
    import json

    spots = json.loads(Path(a.spots).read_text())
    a.out = Path(a.out)
    a.out.mkdir(parents=True, exist_ok=True)
    a.size = tuple(int(v) for v in a.size.split("x"))
    scenes = [s for s in (a.scenes.split(",") if a.scenes else spots) if s in spots]

    def pose(_a, scene):
        p = spots[scene]
        return p["x"], p["y"], p["z"], p["yaw"], p["pitch"], dict(ll.SKY), {}

    ll.pose = pose
    env = {"MC_LODWATER_BIOME": "1"} if a.rig_water else {}
    env.update(kv.split("=", 1) for kv in a.env)
    if a.prime:
        print("priming the distant-terrain cache ...", flush=True)
        keep = a.warm
        a.warm = 2400
        ll.run(a, a.tag, "prime", scenes[0], [(2300, str(a.out / "_prime.png"))], True, a.n, env)
        a.warm = keep
        (a.out / "_prime.png").unlink(missing_ok=True)
    views = [int(v) for v in a.views.split(",") if v]
    for scene in scenes:
        if a.truth:
            ll.take(a, a.tag, "T", scene, a.out / f"{scene}-T.png", False, a.n, env)
            continue
        names = [a.out / f"{scene}-L.png"] + [a.out / f"{scene}-D{k}@{k}.png" for k in views]
        seq = [(a.warm - 10 - 4 * (len(names) - 1 - i), str(f)) for i, f in enumerate(names)]
        seq = [(int(t), str(a.out / f"{scene}-t{t}-L.png")) for t in a.ticks.split(",") if t] + seq
        for _, f in seq:
            Path(f).unlink(missing_ok=True)
        ll.run(a, a.tag, "L", scene, seq, True, a.n, env)
        print(f"  {scene}: {sum(Path(f).exists() for _, f in seq)} of {len(seq)} pictures", flush=True)


if __name__ == "__main__":
    main()
