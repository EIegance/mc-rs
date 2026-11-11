"""The LOD look rig (LOD-LOOK LK-0, docs/extensions/lod/LOOK-PLAN.md section 4): the real game on the bench world, the same camera three ways, and numbers.

  T   truth: `lod` off, render distance R (real chunks to R * 16 blocks)
  T2  the same again (the noise floor: leaf flicker, animated water)
  L   test: R, `lod` + the full detail ring with N chunks (distant terrain from N * 16 blocks)
  M   L drawn with `MC_LOD_DEBUG=10`: the distant terrain as flat class / distance-band colours (the masks of the metrics, lod_look_metrics.py)
  L<k>  L with `MC_LOD_DEBUG_LEVEL=k`: the finest drawn level forced to k (a level sweep: level k next to the real chunks)
  D<n>  L with `MC_LOD_DEBUG=n` (1 level colours, 2 light only, 3 face id, 4 quad edges, 6 distance, 8 water tops only, 9 water sides only): the diagnosis views

    python -I tools/scripts/lod_look_shots.py gen    --exe mc-client.exe                    (the bench world of lod_seam_shots.py / chunk_insert_bench.py, once)
    python -I tools/scripts/lod_look_shots.py shots  --exe mc-client.exe --slice lk0-base [--tag base] [--scenes S,E,N,W] [--n 4] [--view 32]
                                                     [--levels 1,2,3 --level-scenes E] [--diag 3,8,9,1 --diag-scenes E] [--pans --pan-scene E] [--size 1920x1080] [--warm 2000]
    python -I tools/scripts/lod_look_shots.py report --slice lk0-base [--scenes ...]         (numbers again from the pictures)
    python -I tools/scripts/lod_look_shots.py selftest                                       (the metrics on synthetic pictures)

Output `U:/mcwt/reports/lod-look/<slice>/`: `<scene>-{L,M@10,D<n>@<n>}.png` (one run a scene), `<scene>-sheet.png` (T | L | heat |L - T| x 8, half size), the sweep / diagnosis pictures,
`numbers.txt`. T and T2 do not depend on the build: they are kept in `lod-look/truth/` and reused (`--retake-truth` makes them again). The game runs through
bgproc (no focus, no cursor); `--tag` names the game folder (the distant-terrain cache of a game folder is kept between runs and the cache format differs
between builds: a build of another format needs its own tag). The scenes are cameras round the spawn of the bench world (a compass direction each, 100 blocks up).
"""
import argparse
import os
import shutil
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_look_metrics as lm  # noqa: E402
import lod_seam_shots as ss  # noqa: E402

cb, pb, s, bgproc = ss.cb, ss.pb, ss.s, ss.bgproc
ROOT = Path(os.environ.get("MC_LOOK_OUT", "U:/mcwt/reports/lod-look"))
SCENES = ss.SCENES


def gfx_text(view, lod, n):
    lines = ["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native", "clouds=off"]
    if lod:
        lines += ["lod=on", f"lod_distance={min(256, view + 24)}", "lod_quality=balanced", "lod_ring=on", f"lod_ring_chunks={n}"]
    return "\n".join(lines) + "\n"


def game_dir(tag, view):
    g = ss.WORK / f"game-look-{tag}-{view}"
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    # (a first run of a tag starts from the cache of the plain seam rig where there is one: the old format only; `base` builds)
    cache, src = g / "lodcache", ss.WORK / f"game-seam-{view}" / "lodcache"
    if tag == "base" and not cache.exists() and src.exists():
        shutil.copytree(src, cache)
    return g


def run(a, tag, variant, scene, shots, lod, n, env_extra=None, fly=0):
    """One game run; `shots` is [(tick, file)]; returns the files made."""
    g = game_dir(tag, a.view)
    (g / "rust-graphics.txt").write_text(gfx_text(a.view, lod, n), encoding="utf-8")
    x, z = cb.spawn()
    yaw, pitch, y = SCENES[scene]
    spec = ss.WORK / f"spec-look-{tag}-{variant}-{scene}.txt"
    spec.write_text(ss.spec_text(x, y, z, a.warm, yaw, pitch, fly=fly, flyyaw=yaw + 90.0))
    w, h = a.size
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1",
               MC_SHOT_AGES=",".join(f"{ss.SETTLE + t}:{f}" for t, f in shots), **dict(kv.split("=", 1) for kv in cb.GFX), **(env_extra or {}))
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    log = a.out / f"run-{variant}-{scene}.log"
    cb.run_client(cmd, env, log, g, a.timeout)
    made = [f for _, f in shots if Path(f).exists()]
    if len(made) != len(shots):
        print(f"  {variant}/{scene}: only {len(made)} of {len(shots)} pictures; log tail:\n" + log.read_text(errors="replace")[-600:], flush=True)
    return made


def take(a, tag, variant, scene, file, lod, n, env_extra=None):
    f = Path(file)
    f.parent.mkdir(parents=True, exist_ok=True)
    f.unlink(missing_ok=True)
    other = cb.wait_idle(60)
    t0 = time.time()
    run(a, tag, variant, scene, [(a.warm - 10, str(f))], lod, n, env_extra)
    print(f"  {variant} {scene}: {'ok' if f.exists() else 'MISSING'} ({time.time() - t0:.0f} s{', other clients: %d' % other if other else ''})", flush=True)
    return f if f.exists() else None


def paths(a, scene):
    t = ROOT / "truth"
    return {"T": t / f"{scene}-rd{a.view}-w{a.warm}-T.png", "T2": t / f"{scene}-rd{a.view}-w{a.warm}-T2.png", "L": a.out / f"{scene}-L.png", "M": a.out / f"{scene}-M@10.png"}


def sheet(p, out):
    T, L = lm.Img.load(p["T"]), lm.Img.load(p["L"])
    h = lm.heat(T, L)
    big = lm.hstack([lm.half(T), lm.half(L), lm.half(h)])
    screendiff_write(out, big)


def screendiff_write(path, img):
    ss.screendiff.write_png(path, img.w, img.h, img.rgb)


def measure_scene(a, scene, lines):
    p = paths(a, scene)
    if not all(p[k].exists() for k in ("T", "L", "M")):
        lines.append(f"[{scene}] pictures missing")
        return None
    T, L, M = lm.Img.load(p["T"]), lm.Img.load(p["L"]), lm.Img.load(p["M"])
    T2 = lm.Img.load(p["T2"]) if p["T2"].exists() else None
    codes = lm.decode_mask(M)
    r = lm.measure(T, L, M, T2, codes)
    text = lm.format_scene(f"{scene} rd{a.view} n{a.n}", r)
    lines.append(text)
    print(text, flush=True)
    for k in a.levels_list if scene in a.level_scenes_list else []:
        f = a.out / f"{scene}-L{k}.png"
        if f.exists():
            rk = lm.measure(T, lm.Img.load(f), M, None, codes)
            lines.append(lm.format_scene(f"{scene} level sweep: finest level forced to {k}", rk))
    for k in a.diag_list if scene in a.diag_scenes_list else []:
        f = a.out / f"{scene}-D{k}@{k}.png"
        if f.exists() and k in ("8", "9"):
            im = lm.Img.load(f)
            runs = lm.streaks(im, codes)
            lines.append(f"[{scene}] diagnosis view {k} ({'water tops only' if k == '8' else 'water sides only'}): water streaks {runs[0]} runs ({runs[1]} px of {runs[2]})")
    if a.pans:
        frames = [a.out / f"{scene}-pan-L-{k}.png" for k in range(9)]
        tframes = [ROOT / "truth" / f"{scene}-rd{a.view}-pan-T-{k}.png" for k in range(9)]
        for name, fl in (("L", frames), ("T", tframes)):
            if all(f.exists() for f in fl):
                t = lm.temporal([lm.Img.load(f) for f in fl], codes)
                lines.append(f"[{scene}] pan {name}: mean |dY| between neighbours in the distant-terrain pixels " + ", ".join(f"{v:.2f}" for v in t) + f" (mean {sum(t) / len(t):.2f})")
    sheet(p, a.out / f"{scene}-sheet.png")
    return r


def shots(a):
    a.out = ROOT / a.slice
    a.out.mkdir(parents=True, exist_ok=True)
    (ROOT / "truth").mkdir(parents=True, exist_ok=True)
    g = ss.WORK / f"game-look-{a.tag}-{a.view}"
    if not (g / "lodcache").exists():
        # a cold cache of this game folder: one long run fills it (the pictures of the real runs then see all the distant terrain)
        print("priming the distant-terrain cache (one long run)...", flush=True)
        keep = a.warm
        a.warm = 2400
        run(a, a.tag, "prime", a.scenes_list[0], [(2300, str(a.out / "_prime.png"))], True, a.n)
        a.warm = keep
        (a.out / "_prime.png").unlink(missing_ok=True)
    lines = [f"== {a.slice} (tag {a.tag}, exe {a.exe}, view {a.view}, n {a.n}, {a.size[0]}x{a.size[1]}, warm {a.warm}) " + time.strftime("%Y-%m-%d %H:%M")]
    for scene in a.scenes_list:
        p = paths(a, scene)
        for v in ("T", "T2"):
            if a.retake_truth or not p[v].exists():
                take(a, a.tag, v, scene, p[v], False, a.n)
        # one run takes the normal picture and the mask / diagnosis pictures: the distant terrain streams in while the camera stands, so pictures of
        # separate runs would not show the same columns (`name@n.png` switches the debug view to n for that picture, see main.rs)
        diag = a.diag_list if scene in a.diag_scenes_list else []
        names = [p["L"], p["M"]] + [a.out / f"{scene}-D{k}@{k}.png" for k in diag]
        seq = [(a.warm - 10 - 4 * (len(names) - 1 - i), str(f)) for i, f in enumerate(names)]  # (the run ends at tick `warm`: the last picture is the one at warm - 10)
        for _, f in seq:
            Path(f).unlink(missing_ok=True)
        run(a, a.tag, "L", scene, seq, True, a.n)
        print(f"  L+M+diag {scene}: {sum(Path(f).exists() for _, f in seq)} of {len(seq)} pictures", flush=True)
        if scene in a.level_scenes_list:
            for k in a.levels_list:
                take(a, a.tag, f"L{k}", scene, a.out / f"{scene}-L{k}.png", True, a.n, {"MC_LOD_DEBUG_LEVEL": k})
        if a.pans and scene == a.pan_scene:
            pan(a, scene)
        measure_scene(a, scene, lines)
    (a.out / "numbers.txt").open("a", encoding="utf-8").write("\n".join(lines) + "\n")


def pan(a, scene):
    """Nine pictures a block apart along a line (the camera flies), T once (kept) and L."""
    for variant, lod, fl in (("T", False, ROOT / "truth" / f"{scene}-rd{a.view}-pan-T-%d.png"), ("L", True, a.out / f"{scene}-pan-L-%d.png")):
        files = [Path(str(fl) % k) for k in range(9)]
        if variant == "T" and all(f.exists() for f in files) and not a.retake_truth:
            continue
        for f in files:
            f.unlink(missing_ok=True)
        run(a, a.tag, f"pan{variant}", scene, [(a.warm + 2 + k, str(f)) for k, f in enumerate(files)], lod, a.n, fly=40)
        print(f"  pan {variant} {scene}: {sum(f.exists() for f in files)} of 9", flush=True)


def report(a):
    a.out = ROOT / a.slice
    lines = []
    for scene in a.scenes_list:
        measure_scene(a, scene, lines)
    (a.out / "numbers.txt").open("a", encoding="utf-8").write("\n".join(lines) + "\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--warm", type=int, default=2400)
    for name in ("shots", "report"):
        r = sub.add_parser(name)
        r.add_argument("--exe", default="")
        r.add_argument("--slice", required=True)
        r.add_argument("--tag", default="base")
        r.add_argument("--scenes", default="S,E,N,W")
        r.add_argument("--n", type=int, default=4)
        r.add_argument("--view", type=int, default=32)
        r.add_argument("--levels", default="")
        r.add_argument("--level-scenes", default="E")
        r.add_argument("--diag", default="")
        r.add_argument("--diag-scenes", default="E")
        r.add_argument("--pans", action="store_true")
        r.add_argument("--pan-scene", default="E")
        r.add_argument("--retake-truth", action="store_true")
        r.add_argument("--warm", type=int, default=2000)
        r.add_argument("--size", default="1920x1080")
        r.add_argument("--timeout", type=int, default=1800)
    sub.add_parser("selftest")
    a = ap.parse_args()
    if a.cmd == "selftest":
        return lm.selftest()
    if a.cmd == "gen":
        return cb.gen(a)
    a.size = tuple(int(v) for v in a.size.split("x"))
    a.scenes_list = a.scenes.split(",")
    a.levels_list = [v for v in a.levels.split(",") if v]
    a.level_scenes_list = a.level_scenes.split(",")
    a.diag_list = [v for v in a.diag.split(",") if v]
    a.diag_scenes_list = a.diag_scenes.split(",")
    return shots(a) if a.cmd == "shots" else report(a)


if __name__ == "__main__":
    sys.exit(main())
