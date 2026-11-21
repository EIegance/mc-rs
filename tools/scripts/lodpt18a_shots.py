"""LOD-PT0718-A shots: truth (lod off, real chunks to RD 32) and LOD (lod on, no ring) pictures of hand-picked cameras of the bench world, one game run each.

    python -I tools/scripts/lodpt18a_shots.py --exe mc-client.exe --tag base --label before [--scenes RV1,RV2,SN] [--view 12] [--truth]
Env: MC_SEAM_DIR / MC_CI_DIR = the bench world's folder (lod_look_shots.py gen), MC_LOOK_OUT = the logs. Pictures: OUT/<scene>-<label>.png (`--truth`: <scene>-truth.png).
"""
import argparse
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_look_shots as lk  # noqa: E402

# name -> (x, y, z, yaw, pitch); MC's yaw 0 looks to +z, -90 to +x
POSES = {
    "RV1": (40.5, 125.0, 310.5, 0.0, 16.0),
    "RV2": (40.5, 125.0, 310.5, -90.0, 16.0),
    "SN": (270.5, 112.0, -90.5, -90.0, 14.0),
    "DE": (300.5, 110.0, 200.5, -90.0, 14.0),
    "SN2": (330.5, 105.0, -90.5, -90.0, 12.0),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--label", default="shot")
    ap.add_argument("--scenes", default="RV1,RV2,SN")
    ap.add_argument("--view", type=int, default=12)
    ap.add_argument("--truth", action="store_true")
    ap.add_argument("--warm", type=int, default=1800)
    ap.add_argument("--out", default="U:/mcwt/reports/lod-pt0718a-shots")
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("--no-prime", action="store_true")
    ap.add_argument("--flight", action="store_true", help="fly 1 block/tick sideways after the warm-up, a picture every 30 ticks")
    a = ap.parse_args()
    a.size = tuple(int(v) for v in a.size.split("x"))
    a.timeout = 900
    a.n = 8
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    a.out = Path(lk.ROOT) / "lodpt18a-logs"
    a.out.mkdir(parents=True, exist_ok=True)
    scenes = a.scenes.split(",")
    lk.pose = lambda _a, scene: (*POSES[scene], {"daytime": 6000, "clear": 1}, {})
    # the ring is off: the user's setup (real chunks to RD, the distant terrain beyond)
    lk.gfx_text = lambda view, lod, n, plants=None: "\n".join(
        ["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native", "clouds=off"]
        + (["lod=on", f"lod_distance={min(256, view + 24)}", "lod_quality=balanced", "lod_plants=on"] if lod else [])) + "\n"
    if a.truth:
        a.view = 32
        for sc in scenes:
            f = out / f"{sc}-truth.png"
            lk.take(a, "truth", "T", sc, f, False, a.n)
        return
    g = lk.ss.WORK / f"game-look-{a.tag}-{a.view}"
    if not (g / "lodcache").exists() and not a.no_prime:
        print("priming the cache (one long run)...", flush=True)
        keep = a.warm
        a.warm = 2400
        lk.run(a, a.tag, "prime", scenes[0], [(2300, str(a.out / "_prime.png"))], True, a.n)
        a.warm = keep
    for sc in scenes:
        if a.flight:
            files = [(a.warm + 15 + 30 * k, str(out / f"{sc}-{a.label}-f{k}.png")) for k in range(8)]
            lk.run(a, a.tag, "F", sc, files, True, a.n, fly=260)
            continue
        lk.take(a, a.tag, "L", sc, out / f"{sc}-{a.label}.png", True, a.n)


main()
