"""LOD-SEAM-HOLD rig (LOD-FIX-B: scenes back / vert / rd, the flash metric, the server mode): scripted flight / teleport / vertical move / render distance drop over the bench
world with the LOD on (ring off), a picture every few ticks, and the count of clear-colour ("sky / void") pixels in the terrain part of each picture. A/B through
`MC_LOD_HOLD=0|1` (one exe), `--nohiz` (`MC_LOD_NO_HIZ=1`: the occlusion retest off), `--lod 0` (the noise floor: no distant terrain at all).

    python -I tools/scripts/lodhold_rig.py gen   --exe mc-client.exe                         (the bench world, once; MC_CI_DIR = its folder)
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene fly --hold 0 [--view 12] [--speed 1.0] [--out DIR]
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene tp  --hold 1 [--view 12] [--jump 160]
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene back --speed 1.5 --every 1 --size 640x360 [--mode mp --serve mc_serve.exe]
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene vert --vamp 40 --vspeed 0.5 --every 1 [--nohiz]
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene rd --view 32 --rd-to 8 --ticks 220 --every 1 [--mode mp --serve mc_serve.exe]
    python -I tools/scripts/lodhold_rig.py count --dir DIR --label fly-hold0 [--clear R,G,B] [--tol 10] [--flash 20]
    python -I tools/scripts/lodhold_rig.py run   --exe mc-client.exe --scene fly --speed 0.25 --every 1 --tag band0 --env MC_LOD_BAND=0 [--lod-distance 80]
    python -I tools/scripts/lodhold_rig.py pops  --dir DIR --label fly-band0 [--thr 6] [--rows-to 0.5]     (V2-6: the level pops of a slow flight)

The camera looks forward and steeply down (pitch 50 from 60 blocks up: every pixel is below the horizon, the real-chunk window's edge is in the upper part of the picture), so a
pixel of the clear colour is a hole. `fly`: a straight flight at `--speed` blocks a tick, the camera aimed along it. `back`: the same flight with the camera aimed the other way
(walking backwards: the window's trailing edge, where the x-ray of P19-2 showed, is in front of the camera). `tp`: the standing camera jumps `--jump` blocks along x after the
warm-up (a teleport). `vert`: no horizontal move, the eye rises `--vamp` blocks and sinks again at `--vspeed` blocks a tick (P19-6: holes after a vertical-only move). `rd`: standing,
and `--rd-at` ticks after the warm-up the render distance is set to `--rd-to` chunks (P19-9; the picture count follows `--ticks`).

A picture is taken every `--every` ticks (1: one a tick; the window steps of the real terrain happen in the first frame after a tick, which is the frame the picture is taken in). The
numbers: clear px (the sky colour inside the terrain picture = a hole), and with `--flash T` the flash px: pixels whose colour is T or more away (mean absolute RGB) from both the
previous and the next picture while those two agree to within T / 2: a one-frame excursion (an x-ray, a popped node). Run the same scene with `--lod 0` for the floor of the
flash count (the real terrain alone: animated water, leaves) and compare.

`pops` (V2-6, the level crossfade): per pair of consecutive pictures, the 8 x 8 blocks whose mean colour steps by `--thr` or more (mean absolute RGB) and then stays
(the next picture within thr / 2 of the new mean): a patch of the picture that changes at once and keeps the change, which is what a hard level switch looks like; a
dithered crossfade spreads the same change over many frames, so its block means move by less than the threshold a frame. `--tag` names an arm's pictures, `--env K=V`
(repeatable) sets the game's environment for it (`MC_LOD_BAND=0`: the hard switch), `--lod-distance` the distant terrain's range in chunks. `--mode mp` plays on a local server (127.0.0.1; `--serve` = mc_serve.exe): the plan cover, the served radius and
the trailing ring of P19-2 exist only there.
"""
import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_look_shots as lk  # noqa: E402

ss, cb, bgproc = lk.ss, lk.cb, lk.bgproc
s = lk.s
pb = lk.pb


def gfx_text(view, lod=1, lod_distance=0):
    lines = ["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native", "clouds=off"]
    lines += ["lod=on", f"lod_distance={lod_distance or min(256, view + 24)}", "lod_quality=balanced", "lod_plants=on"] if lod else ["lod=off"]
    return "\n".join(lines) + "\n"


def run(a):
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    g = ss.WORK / f"game-hold-{a.view}"
    pb.write_options(g, {"viewDistance": "0", "clouds": "false"})
    ss.fresh_world(g)
    (g / "rust-graphics.txt").write_text(gfx_text(a.view, a.lod, a.lod_distance), encoding="utf-8")
    tag = a.tag or f"hold{a.hold}"
    sx, sz = cb.spawn()
    x, y, z = sx + a.dx, a.y, sz + a.dz
    yaw = a.yaw
    warm = a.warm
    extra = {"daytime": 6000, "clear": 1}
    if a.scene == "tp":
        fly, speed = a.ticks, 0.0
        extra.update(jump_at=warm + 10, jump_dx=a.jump, jump_dz=0.0)
        shots = [warm + 10 + k * a.every for k in range(0, a.ticks // a.every + 1)]
    else:
        # (vert and rd stand still horizontally: the flight phase carries the vertical wave and the timed render distance)
        fly, speed = a.ticks, (a.speed if a.scene in ("fly", "back") else 0.0)
        shots = [warm + k * a.every for k in range(1, a.ticks // a.every + 1)]
    flyyaw = yaw
    if a.scene == "back":
        # (walking backwards: the camera keeps its aim while the flight goes the other way)
        flyyaw = yaw + 180.0
    elif a.scene == "vert":
        extra.update(vamp=a.vamp, vspeed=a.vspeed)
    elif a.scene == "rd":
        extra.update(rd_at=warm + a.rd_at, rd_to=a.rd_to)
    spec = ss.WORK / f"spec-hold-{a.scene}-{a.hold}.txt"
    spec.write_text(ss.spec_text(x, y, z, warm, yaw, a.pitch, fly=fly, speed=speed, flyyaw=flyyaw, extra=extra))
    files = [(t, str(out / f"{a.scene}-{tag}-{t - warm:04d}.png")) for t in shots]
    for _, f in files:
        Path(f).unlink(missing_ok=True)
    w, h = (int(v) for v in a.size.split("x"))
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1", MC_LOD_HOLD=str(a.hold), **({"MC_LOD_NO_HIZ": "1"} if a.nohiz else {}),
               MC_SHOT_AGES=",".join(f"{ss.SETTLE + t}:{f}" for t, f in files), **dict(kv.split("=", 1) for kv in cb.GFX))
    env.update(dict(kv.split("=", 1) for kv in a.env))
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--graphics", str(g / "rust-graphics.txt"), "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    log = out / f"run-{a.scene}-{tag}.log"
    cb.wait_idle(60)
    server = None
    try:
        if a.mode == "mp":
            # (a local server on 127.0.0.1 with the bench world, the render distance's view distance; the client connects: the plan cover and the served radius exist only here)
            files = ss.WORK / f"files-hold-{a.view}"
            shutil.rmtree(files, ignore_errors=True)
            files.mkdir(parents=True)
            shutil.copytree(cb.WORLD, files / "world")
            ss.rig_creative.creative_world(files / "world")
            (files / "server.properties").write_text(cb.SERVER_PROPS.format(port=cb.PORT, view=max(a.view, a.server_view or 0)))
            slog = open(out / f"server-{a.scene}-hold{a.hold}.log", "w", encoding="utf-8")
            server = bgproc.popen_background([a.serve, "--host", "127.0.0.1", "--port", str(cb.PORT), "--world", str(files / "world"), "--files", str(files), "--jar", str(s.GAME / "client.jar")],
                                             cwd=files, stdout=slog, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
            time.sleep(8)
            cmd += ["--connect", f"127.0.0.1:{cb.PORT}"]
        else:
            cmd += ["--integrated", str(g / "saves" / "bench")]
        cb.run_client(cmd, env, log, g, a.timeout)
    finally:
        if server is not None and server.poll() is None:
            server.kill()
            server.wait()
    made = [f for _, f in files if Path(f).exists()]
    print(f"{len(made)} of {len(files)} pictures in {out}")


def is_clear(r_, g_, b_):
    # (the clear colour is the sky's gradient: pale blue, red 120+ (water's blue has red under 90), blue 225+)
    return r_ >= 120 and b_ >= 225 and g_ >= 150 and 40 <= b_ - r_ <= 130


def clear_px(w, h, rgb, from_row=0.0):
    """Pixels of the sky colour (rows and columns sampled every 2nd: a hole is many pixels wide), scaled to the full picture. `from_row`: only the rows from this fraction of the
    picture's height down (a view near the horizon has real sky above the terrain: count below it)."""
    n = 0
    for yy in range(int(h * from_row) // 2 * 2, h, 2):
        row = rgb[yy * w * 3:(yy + 1) * w * 3]
        for xx in range(0, w, 2):
            i = xx * 3
            if is_clear(row[i], row[i + 1], row[i + 2]):
                n += 1
    return n * 4


def flash_px(prev, cur, nxt, w, h, thr):
    """Pixels (sampled every 2nd row and column) whose colour is `thr` or more away (mean absolute RGB) from both neighbouring pictures while those agree to within thr / 2."""
    n = 0
    for yy in range(0, h, 2):
        base = yy * w * 3
        for xx in range(0, w, 2):
            i = base + xx * 3
            dp = abs(cur[i] - prev[i]) + abs(cur[i + 1] - prev[i + 1]) + abs(cur[i + 2] - prev[i + 2])
            if dp < 3 * thr:
                continue
            dn = abs(cur[i] - nxt[i]) + abs(cur[i + 1] - nxt[i + 1]) + abs(cur[i + 2] - nxt[i + 2])
            if dn < 3 * thr:
                continue
            dpn = abs(prev[i] - nxt[i]) + abs(prev[i + 1] - nxt[i + 1]) + abs(prev[i + 2] - nxt[i + 2])
            if dpn * 2 <= 3 * thr:
                n += 1
    return n * 4


def count(a):
    sys.path.insert(0, str(HERE))
    import screendiff
    imgs = []
    for f in sorted(Path(a.dir).glob(f"{a.label}-*.png")):
        w, h, rgb = screendiff.read_png(str(f))[:3]
        imgs.append((f.name, w, h, rgb))
    rows = []
    for k, (name, w, h, rgb) in enumerate(imgs):
        fl = flash_px(imgs[k - 1][3], rgb, imgs[k + 1][3], w, h, a.flash) if a.flash and 0 < k < len(imgs) - 1 else 0
        rows.append((name, clear_px(w, h, rgb, a.rows_from), fl))
    for name, n, fl in rows:
        print(f"{name}\t{n}\t{fl}")
    tot = [n for _, n, _ in rows]
    fls = [fl for _, _, fl in rows]
    if tot:
        print(f"SUMMARY {a.label}: frames {len(tot)} frames-with-holes {sum(1 for n in tot if n > a.min)} mean {sum(tot) / len(tot):.0f} max {max(tot)} | "
              f"flash frames {sum(1 for n in fls if n > a.min)} flash mean {sum(fls) / len(fls):.0f} max {max(fls)} | last-10 clear mean {sum(tot[-10:]) / len(tot[-10:]):.0f}")


def block_means(w, h, rgb, rows_to=1.0, bs=8):
    """The mean colour (r, g, b sums / count) of every `bs` x `bs` block of the picture's top `rows_to` share, as a flat list of (r, g, b)."""
    out = []
    for by in range(0, int(h * rows_to) - bs + 1, bs):
        for bx in range(0, w - bs + 1, bs):
            r = g = b = 0
            for yy in range(by, by + bs):
                i = (yy * w + bx) * 3
                row = rgb[i:i + bs * 3]
                r += sum(row[0::3])
                g += sum(row[1::3])
                b += sum(row[2::3])
            n = bs * bs
            out.append((r / n, g / n, b / n))
    return out


def pop_blocks(prev, cur, nxt, thr):
    """Blocks (from `block_means`) whose mean steps by `thr` or more (mean absolute RGB) from `prev` to `cur` and stays: `nxt` within thr / 2 of `cur`."""
    n = 0
    for p, c, x in zip(prev, cur, nxt):
        if (abs(c[0] - p[0]) + abs(c[1] - p[1]) + abs(c[2] - p[2])) >= 3 * thr and (abs(x[0] - c[0]) + abs(x[1] - c[1]) + abs(x[2] - c[2])) * 2 < 3 * thr:
            n += 1
    return n


def pops(a):
    """V2-6: the level pops of a scripted flight: per picture the popped blocks (`pop_blocks`), and a summary line."""
    sys.path.insert(0, str(HERE))
    import screendiff
    means = []
    for f in sorted(Path(a.dir).glob(f"{a.label}-*.png")):
        w, h, rgb = screendiff.read_png(str(f))[:3]
        means.append((f.name, block_means(w, h, rgb, a.rows_to)))
    rows = [(means[k][0], pop_blocks(means[k - 1][1], means[k][1], means[k + 1][1], a.thr)) for k in range(1, len(means) - 1)]
    for name, n in rows:
        print(f"{name}\t{n}")
    if rows:
        v = [n for _, n in rows]
        print(f"POPS {a.label}: pictures {len(v)} popped blocks total {sum(v)} mean {sum(v) / len(v):.1f} max {max(v)} pictures-with-pops {sum(1 for n in v if n > 0)}")


def diff_px(a, b, w, h, thr):
    """Pixels (sampled every 2nd row and column) whose colour differs by `thr` or more (mean absolute RGB) between two pictures."""
    n = 0
    for yy in range(0, h, 2):
        base = yy * w * 3
        for xx in range(0, w, 2):
            i = base + xx * 3
            if abs(a[i] - b[i]) + abs(a[i + 1] - b[i + 1]) + abs(a[i + 2] - b[i + 2]) >= 3 * thr:
                n += 1
    return n * 4


def diff(a):
    """A/B of two runs of the same scripted path: per picture, the pixels that differ between DIR_A / LABEL_A-* and DIR_B / LABEL_B-* (same file index): what one arm draws and the other does not."""
    sys.path.insert(0, str(HERE))
    import screendiff
    fa = sorted(Path(a.dir).glob(f"{a.label}-*.png"))
    fb = sorted(Path(a.dir_b).glob(f"{a.label_b}-*.png"))
    out = []
    for x, y in zip(fa, fb):
        wa, ha, ra = screendiff.read_png(str(x))[:3]
        wb, hb, rb = screendiff.read_png(str(y))[:3]
        out.append((x.name, diff_px(ra, rb, wa, ha, a.flash or 30) if (wa, ha) == (wb, hb) else -1))
    for name, n in out:
        print(f"{name}\t{n}")
    v = [n for _, n in out if n >= 0]
    if v:
        print(f"DIFF {a.label} vs {a.label_b}: pictures {len(v)} mean {sum(v) / len(v):.0f} max {max(v)} pictures-over-{a.min} {sum(1 for n in v if n > a.min)}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--warm", type=int, default=2400)
    r = sub.add_parser("run")
    r.add_argument("--exe", required=True)
    r.add_argument("--scene", choices=["fly", "tp", "back", "vert", "rd"], default="fly")
    r.add_argument("--mode", choices=["sp", "mp"], default="sp")
    r.add_argument("--serve", default="mc_serve.exe", help="the server exe of --mode mp")
    r.add_argument("--server-view", type=int, default=0, help="--mode mp: the server's view distance when more than --view")
    r.add_argument("--lod", type=int, default=1, help="0: the real terrain alone (the floor of the flash count)")
    r.add_argument("--nohiz", action="store_true", help="MC_LOD_NO_HIZ=1 (P19-6 (a): the occlusion retest off)")
    r.add_argument("--vamp", type=float, default=40.0, help="vert: blocks the eye rises (and sinks again)")
    r.add_argument("--vspeed", type=float, default=0.5, help="vert: blocks a tick")
    r.add_argument("--rd-to", type=int, default=8, help="rd: the render distance (chunks) the game is set to")
    r.add_argument("--rd-at", type=int, default=20, help="rd: ticks after the warm-up that the drop happens")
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
    r.add_argument("--tag", default="", help="the arm's name in the picture files (default hold<N>)")
    r.add_argument("--env", action="append", default=[], help="K=V for the game's environment (repeatable)")
    r.add_argument("--lod-distance", type=int, default=0, help="the distant terrain's range, chunks (default render distance + 24)")
    pp = sub.add_parser("pops")
    pp.add_argument("--dir", required=True)
    pp.add_argument("--label", required=True)
    pp.add_argument("--thr", type=float, default=6.0, help="the block mean's step (mean absolute RGB) that counts as a pop")
    pp.add_argument("--rows-to", type=float, default=1.0, help="only the top share of the picture (the far terrain: 0.5)")
    c = sub.add_parser("count")
    c.add_argument("--dir", required=True)
    c.add_argument("--label", required=True)
    c.add_argument("--clear", default="191,217,255")
    c.add_argument("--tol", type=int, default=10)
    c.add_argument("--min", type=int, default=200, help="a frame has holes above this many pixels")
    c.add_argument("--rows-from", type=float, default=0.0, help="count the clear colour only from this fraction of the picture's height down (a horizon view: 0.5)")
    c.add_argument("--flash", type=int, default=0, help="the flash px metric's colour threshold (mean absolute RGB step, e.g. 20); 0: off")
    d = sub.add_parser("diff")
    d.add_argument("--dir", required=True)
    d.add_argument("--label", required=True)
    d.add_argument("--dir-b", required=True)
    d.add_argument("--label-b", required=True)
    d.add_argument("--flash", type=int, default=30, help="the colour step (mean absolute RGB) that counts as a difference")
    d.add_argument("--min", type=int, default=200)
    a = ap.parse_args()
    if a.cmd == "diff":
        diff(a)
    elif a.cmd == "pops":
        pops(a)
    elif a.cmd == "gen":
        cb.gen(a)
    elif a.cmd == "run":
        run(a)
    else:
        count(a)


if __name__ == "__main__":
    main()
