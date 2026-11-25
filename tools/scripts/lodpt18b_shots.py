"""LOD-PT0718-B shots: truth (lod off, real chunks to --tview) and LOD (lod on, real chunks to --view, the rest LOD) pictures of free cameras of a bench world, one game run each.

    python -I tools/scripts/lodpt18b_shots.py --exe mc-client.exe --tag base --label before --poses "W1=300.5,90,-120.5,0,20;W2=..." [--view 4] [--tview 12] [--truth]
Env: MC_SEAM_DIR / MC_CI_DIR = the world's folder (lodpt18b_gen.py), MC_LOOK_OUT = the logs. A pose is NAME=x,y,z,yaw,pitch (MC's yaw 0 looks to +z, -90 to +x).
Pictures: OUT/<name>-<label>.png (`--truth`: <name>-truth.png). `--env K=V` sets game env (MC_LOD_DEBUG ...), `--gfx k=v` adds graphics options.
"""
import argparse
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_look_shots as lk  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--label", default="shot")
    ap.add_argument("--poses", required=True)
    ap.add_argument("--view", type=int, default=4)
    ap.add_argument("--tview", type=int, default=12)
    ap.add_argument("--truth", action="store_true")
    ap.add_argument("--warm", type=int, default=1500)
    ap.add_argument("--out", default="U:/mcwt/reports/lod-pt0718b-shots")
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("--no-prime", action="store_true")
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--gfx", action="append", default=[])
    ap.add_argument("--quality", default="balanced")
    ap.add_argument("--ring", type=int, default=0, help="N > 0: render distance = --tview (the truth's fog) and the real chunks only out to N chunks (lod_ring), the distant terrain from there")
    ap.add_argument("--daytime", type=int, default=6000)
    a = ap.parse_args()
    a.size = tuple(int(v) for v in a.size.split("x"))
    a.timeout = 900
    a.n = 8
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    a.out = Path(lk.ROOT) / "lodpt18b-logs"
    a.out.mkdir(parents=True, exist_ok=True)
    poses = {}
    for item in a.poses.split(";"):
        name, v = item.split("=")
        x, y, z, yaw, pitch = (float(t) for t in v.split(","))
        poses[name] = (x, y, z, yaw, pitch)
    extra_env = dict(kv.split("=", 1) for kv in a.env)
    lk.pose = lambda _a, scene: (*poses[scene], {"daytime": a.daytime, "clear": 1}, {})
    lk.gfx_text = lambda view, lod, n, plants=None, quality=None, lod_distance=None: "\n".join(
        ["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native", "clouds=off"]
        + (["lod=on", "lod_distance=256", f"lod_quality={a.quality}", "lod_plants=on"] if lod else [])
        + (["lod_ring=on", f"lod_ring_chunks={a.ring}"] if lod and a.ring else []) + a.gfx) + "\n"
    if a.truth:
        a.view = a.tview
        for sc in poses:
            lk.take(a, "truth", "T", sc, out / f"{sc}-truth.png", False, a.n)
        return
    if a.ring:
        a.view = a.tview
    g = lk.ss.WORK / f"game-look-{a.tag}-{a.view}"
    if not (g / "lodcache").exists() and not a.no_prime:
        print("priming the cache (one long run)...", flush=True)
        keep = a.warm
        a.warm = 2400
        first = next(iter(poses))
        lk.run(a, a.tag, "prime", first, [(2300, str(a.out / "_prime.png"))], True, a.n, extra_env)
        a.warm = keep
    for sc in poses:
        lk.take(a, a.tag, "L", sc, out / f"{sc}-{a.label}.png", True, a.n, extra_env)


main()
