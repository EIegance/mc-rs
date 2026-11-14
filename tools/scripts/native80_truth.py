"""ONE-TIME set of reference pictures at native render distance 80 for the LOD look (docs/extensions/lod/LOOK-PLAN.md, "native 80 truth").

    python -I tools/scripts/native80_truth.py --exe mc-client.exe --world <a world made by rd_extreme_bench.py gen> [--scenes S,E,N,W] [--warm 3000]

The same cameras as the LOD look rig (`lod_look_shots.py`, scenes S / E / N / W round the bench world's spawn, 100 blocks up, 1920x1080), but with the real
chunks to 80 chunks (`extended_view_distance=on`, `render_distance=80`, `lod` off): the truth the 80-chunk LOD is compared with. Pictures go to
`U:/mcwt/reports/lod-look/native80/<scene>-rd80-T.png`. Not a benchmark and not a per-run step.
"""
import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_look_shots as lk  # noqa: E402
import lod_seam_shots as ss  # noqa: E402

OUT = lk.ROOT / "native80"


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--world", required=True, help="the world with the 80-chunk window already generated")
    ap.add_argument("--scenes", default="S,E,N,W")
    ap.add_argument("--warm", type=int, default=3000)
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--timeout", type=int, default=1800)
    a = ap.parse_args(argv)
    a.view, a.n, a.tag = 80, 4, "native80"
    a.size = tuple(int(v) for v in a.size.split("x"))
    a.out = OUT
    OUT.mkdir(parents=True, exist_ok=True)
    ss.cb.WORLD = Path(a.world)
    orig = ss.fresh_world

    def fresh_world(g):
        orig(g)
        # (Extended View Distance on: the Render Dist. slider and the integrated server go to 80)
        (g / "rust-extensions.txt").write_text("# written by the launcher\nextended_view_distance=on\n", encoding="utf-8")

    ss.fresh_world = fresh_world
    lk.ss.fresh_world = fresh_world
    for scene in a.scenes.split(","):
        f = OUT / f"{scene}-rd80-w{a.warm}-T.png"
        lk.take(a, a.tag, "T", scene, f, False, a.n)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
