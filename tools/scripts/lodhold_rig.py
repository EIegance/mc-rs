"""LOD-SEAM-HOLD rig: scripted flight / teleport over the bench world with the LOD on (ring off), a picture every few ticks, and the count of clear-colour ("sky / void") pixels
in the terrain part of each picture. A/B through `MC_LOD_HOLD=0|1` (one exe).

    python -I tools/scripts/lodhold_rig.py gen   --exe mc-client.exe                         (the bench world, once; MC_CI_DIR = its folder)
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene fly --hold 0 [--view 12] [--speed 1.0] [--out DIR]
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene tp  --hold 1 [--view 12] [--jump 160]
    python -I tools/scripts/lodhold_rig.py count --dir DIR --label fly-hold0 [--clear R,G,B] [--tol 10]

The camera looks forward and steeply down (pitch 50 from 60 blocks up: every pixel is below the horizon, the real-chunk window's edge is in the upper part of the picture), so a
pixel of the clear colour is a hole. `fly`: a straight flight at `--speed` blocks a tick. `tp`: the standing camera jumps `--jump` blocks along x after the warm-up (a teleport).
"""
import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_look_shots as lk  # noqa: E402

ss, cb, bgproc = lk.ss, lk.cb, lk.bgproc
s = lk.s
pb = lk.pb


def gfx_text(view):
    return "\n".join(["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native", "clouds=off",
                      "lod=on", f"lod_distance={min(256, view + 24)}", "lod_quality=balanced", "lod_plants=on"]) + "\n"


def run(a):
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    g = ss.WORK / f"game-hold-{a.view}"
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    (g / "rust-graphics.txt").write_text(gfx_text(a.view), encoding="utf-8")
    sx, sz = cb.spawn()
    x, y, z = sx + a.dx, a.y, sz + a.dz
    yaw = a.yaw
    warm = a.warm
    extra = {"daytime": 6000, "clear": 1}
    if a.scene == "fly":
        fly, speed = a.ticks, a.speed
        shots = [warm + k * a.every for k in range(1, a.ticks // a.every + 1)]
    else:
        fly, speed = a.ticks, 0.0
        extra.update(jump_at=warm + 10, jump_dx=a.jump, jump_dz=0.0)
        shots = [warm + 10 + k * a.every for k in range(0, a.ticks // a.every + 1)]
    spec = ss.WORK / f"spec-hold-{a.scene}-{a.hold}.txt"
    spec.write_text(ss.spec_text(x, y, z, warm, yaw, a.pitch, fly=fly, speed=speed, flyyaw=yaw, extra=extra))
    files = [(t, str(out / f"{a.scene}-hold{a.hold}-{t - warm:04d}.png")) for t in shots]
    for _, f in files:
        Path(f).unlink(missing_ok=True)
    w, h = (int(v) for v in a.size.split("x"))
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1", MC_LOD_HOLD=str(a.hold),
               MC_SHOT_AGES=",".join(f"{ss.SETTLE + t}:{f}" for t, f in files), **dict(kv.split("=", 1) for kv in cb.GFX))
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    log = out / f"run-{a.scene}-hold{a.hold}.log"
    cb.wait_idle(60)
    cb.run_client(cmd, env, log, g, a.timeout)
    made = [f for _, f in files if Path(f).exists()]
    print(f"{len(made)} of {len(files)} pictures in {out}")


def count(a):
    sys.path.insert(0, str(HERE))
    import screendiff
    cr = tuple(int(v) for v in a.clear.split(","))
    tol = a.tol
    rows = []
    for f in sorted(Path(a.dir).glob(f"{a.label}-*.png")):
        w, h, rgb = screendiff.read_png(str(f))[:3]
        n = 0
        # (rows are sampled every 2nd line, columns every 2nd: a hole is many pixels wide)
        for yy in range(0, h, 2):
            base = yy * w * 3
            row = rgb[base:base + w * 3]
            for xx in range(0, w, 2):
                i = xx * 3
                # (the clear colour is the sky's gradient: pale blue, red 120+ (water's blue has red under 90), blue 225+)
                r_, g_, b_ = row[i], row[i + 1], row[i + 2]
                if r_ >= 120 and b_ >= 225 and g_ >= 150 and b_ - r_ >= 40 and b_ - r_ <= 130:
                    n += 1
        rows.append((f.name, n * 4))
    for name, n in rows:
        print(f"{name}\t{n}")
    tot = [n for _, n in rows]
    if tot:
        print(f"SUMMARY {a.label}: frames {len(tot)} frames-with-holes {sum(1 for n in tot if n > a.min)} mean {sum(tot) / len(tot):.0f} max {max(tot)}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--warm", type=int, default=2400)
    r = sub.add_parser("run")
    r.add_argument("--exe", required=True)
    r.add_argument("--scene", choices=["fly", "tp"], default="fly")
    r.add_argument("--hold", type=int, default=1)
    r.add_argument("--view", type=int, default=12)
    r.add_argument("--speed", type=float, default=1.0)
    r.add_argument("--ticks", type=int, default=240)
    r.add_argument("--every", type=int, default=8)
    r.add_argument("--warm", type=int, default=1500)
    r.add_argument("--jump", type=float, default=160.0)
    r.add_argument("--dx", type=float, default=0.0)
    r.add_argument("--dz", type=float, default=0.0)
    r.add_argument("--y", type=float, default=130.0)
    r.add_argument("--yaw", type=float, default=180.0)
    r.add_argument("--pitch", type=float, default=50.0)
    r.add_argument("--size", default="1280x720")
    r.add_argument("--timeout", type=int, default=1200)
    r.add_argument("--out", default="U:/mcwt/reports/lod-seam-hold-shots")
    c = sub.add_parser("count")
    c.add_argument("--dir", required=True)
    c.add_argument("--label", required=True)
    c.add_argument("--clear", default="191,217,255")
    c.add_argument("--tol", type=int, default=10)
    c.add_argument("--min", type=int, default=200, help="a frame has holes above this many pixels")
    a = ap.parse_args()
    if a.cmd == "gen":
        cb.gen(a)
    elif a.cmd == "run":
        run(a)
    else:
        count(a)


main()
