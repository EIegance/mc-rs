"""The LOD look rig (LOD-LOOK LK-0, docs/extensions/lod/LOOK-PLAN.md section 4): the real game on the bench world, the same camera three ways, and numbers.

  T   truth: `lod` off, render distance R (real chunks to R * 16 blocks)
  T2  the same again (the noise floor: leaf flicker, animated water)
  L   test: R, `lod` + the full detail ring with N chunks (distant terrain from N * 16 blocks)
  M   L drawn with `MC_LOD_DEBUG=10`: the distant terrain as flat class / distance-band colours (the masks of the metrics, lod_look_metrics.py)
  L<k>  L with `MC_LOD_DEBUG_LEVEL=k`: the finest drawn level forced to k (a level sweep: level k next to the real chunks)
  D<n>  L with `MC_LOD_DEBUG=n` (1 level colours, 2 light only, 3 face id, 4 quad edges, 6 distance, 8 water tops only, 9 water sides only, 11 light): the diagnosis views

LOD v2 (V2-0, docs/extensions/lod/V2-PLAN.md): five more scenes, found once on the bench world (`spots`, lod_spots.py) and pinned in `spots.json` next to the pictures:
OS ocean shore (eye 4 above sea level), DS sand terraces (10 up), FS slope (30 up), ZF = FS with the zoom key held (`--zoom k`, default 4x), PL plains (3 up), HO high ocean
(40 above the sea, open water ahead: the user's shot 60). Every camera is clear of solid blocks (lod_spots.py `CLEAR`) and a run whose `[lod-ring]` lines name another column than the camera's
fails (the server pushed the player back to the spawn). `--settle N` primes the distant-terrain cache with up to N long runs per scene until the LOD reports settled (waiting 0, queued 0). They run
with the world's day time pinned (6000) and clear weather, so two runs of a build see the same sky. `--v2` = those five scenes with the diagnosis views 8,9,1,3,11.
Per scene the numbers include the seam faults of the 0.7.13 screenshots (fault 1 water streaks, fault 2 pale-blue shore outline, fault 3 dark lines on terrain), the level
step (mean |dY| across the edges of the debug-view-1 level colours) and `ttd`, the seconds from joining until the drawn detail stops changing (the `[lod-ttd]` lines of the
run log; `--ttd-cold` wipes the game folder's distant-terrain cache first: a cold fill). The last line printed is one line of numbers per run.

    python -I tools/scripts/lod_look_shots.py gen    --exe mc-client.exe                    (the bench world of lod_seam_shots.py / chunk_insert_bench.py, once)
    python -I tools/scripts/lod_look_shots.py shots  --exe mc-client.exe --slice lk0-base [--tag base] [--scenes S,E,N,W] [--n 4] [--view 32]
                                                     [--levels 1,2,3 --level-scenes E] [--diag 3,8,9,1 --diag-scenes E] [--pans --pan-scene E] [--size 1920x1080] [--warm 2000]
    python -I tools/scripts/lod_look_shots.py shots  --exe mc-client.exe --slice v2-0-base --v2 [--zoom 4] [--ttd-cold]     (the V2-0 spots; MC_NO_FOCUS=1 is set for the game)
    python -I tools/scripts/lod_look_shots.py spots  [--radius 384]                         (find the five spots on the bench world: spots.json)
    python -I tools/scripts/lod_look_shots.py report --slice lk0-base [--scenes ...]         (numbers again from the pictures)
    python -I tools/scripts/lod_look_shots.py selftest                                       (the metrics, the spot finder and the summary line on synthetic data)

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
import lod_spots as sp  # noqa: E402

cb, pb, s, bgproc = ss.cb, ss.pb, ss.s, ss.bgproc
ROOT = Path(os.environ.get("MC_LOOK_OUT", "U:/mcwt/reports/lod-look"))
SCENES = ss.SCENES
V2_SCENES = list(sp.SPOT_RULES)  # OS, DS, FS, ZF, PL
V2_DIAG = "8,9,1,3,11,6"  # (6 = the distance picture the fixed level-step metric skips the fog with)
# LOD-BORDER-METRIC: HC = a high camera over the spawn (200 up, pitch 12, looking +x) at lod_distance 256: with `--quality fast` the levels start at 386 / 771 / 1542 blocks and the
# fog at 3072, so the L1|L2 and L2|L3 borders are drawn and unfogged. A scene of its own `lod_distance` goes through `scene_lod_distance`.
HC_SCENES = {"HC": (-90.0, 12.0, 200.0)}
SCENE_LOD_DISTANCE = {"HC": 256}
SKY = {"daytime": 6000, "clear": 1}  # the pinned world time (noon) and clear weather of the V2 scenes


def load_spots(fresh=False):
    """The spots: `spots.json` (made once by `spots`, or here when it is missing or of an older rule set)."""
    import json

    f = ROOT / "spots.json"
    if not fresh and f.exists() and json.loads(f.read_text(encoding="utf-8")).get("_v") != sp.RIG_VERSION:
        fresh = True  # (pinned by an older rule set: cameras inside blocks, no HO)
    if fresh or not f.exists():
        ROOT.mkdir(parents=True, exist_ok=True)
        spawn = cb.spawn()
        print(f"finding the V2 spots on the bench world round the spawn {spawn} ...", flush=True)
        spots = sp.find(cb.WORLD, spawn, out=f)
        missing = [k for k in V2_SCENES if k not in spots]
        if missing:
            raise SystemExit("the bench world has no spot for " + ", ".join(missing) + " (see lod_spots.py; widen --radius)")
        return spots
    return json.loads(f.read_text(encoding="utf-8"))


def pose(a, scene):
    """(x, y, z, yaw, pitch, extra spec keys, extra env) of a scene: today's S / E / N / W stand at the spawn, the V2 spots at their pinned place."""
    if scene in V2_SCENES:
        p = load_spots()[scene]
        extra, env = dict(SKY), {}
        if p.get("zoom"):
            # (the zoom key goes down 15 s before the picture: the distant terrain has the zoomed view long enough to answer)
            extra.update(zoom=1, zoom_at=max(0, a.warm - 300))
            env["MC_OPT_ZOOM_AMOUNT"] = str(a.zoom)
        return p["x"], p["y"], p["z"], p["yaw"], p["pitch"], extra, env
    x, z = cb.spawn()
    yaw, pitch, y = (HC_SCENES.get(scene) or SCENES[scene])
    return x, y, z, yaw, pitch, {}, {}


def scene_lod_distance(a, scene):
    """`lod_distance` (chunks) of a scene's runs: `--lod-distance` when given, else the scene's own (HC: 256), else view + 24 (the rig's default)."""
    return getattr(a, "lod_distance", None) or SCENE_LOD_DISTANCE.get(scene) or min(256, a.view + 24)


def first_fogged_level(quality, fog_start):
    """The first level that starts inside the fog (the debug-6 picture saturates at 1023 blocks, so the metric cannot see the fog of the far levels): `fast` quality starts level k
    at 386 * 2^(k-1) blocks (select.rs `level_for_distance`, 4 px voxels); other qualities: None (D6 only)."""
    if quality != "fast":
        return None
    k = 1
    while 386.0 * 2 ** (k - 1) < fog_start:
        k += 1
    return k


def gfx_text(view, lod, n, plants=None, quality="balanced", lod_distance=None):
    lines = ["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native", "clouds=off"]
    if lod:
        lines += ["lod=on", f"lod_distance={lod_distance or min(256, view + 24)}", f"lod_quality={quality}", "lod_ring=on", f"lod_ring_chunks={n}"]
        # (Distant Plants is on by default since slice 5; `--no-plants` is the A/B without them)
        lines.append("lod_plants=off" if plants is False else "lod_plants=on")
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
    (g / "rust-graphics.txt").write_text(gfx_text(a.view, lod, n, False if getattr(a, "no_plants", False) else None, getattr(a, "quality", "balanced"), scene_lod_distance(a, scene)), encoding="utf-8")
    x, y, z, yaw, pitch, extra, extra_env = pose(a, scene)
    spec = ss.WORK / f"spec-look-{tag}-{variant}-{scene}.txt"
    spec.write_text(ss.spec_text(x, y, z, a.warm, yaw, pitch, fly=fly, flyyaw=yaw + 90.0, extra=extra))
    w, h = a.size
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1",
               MC_SHOT_AGES=",".join(f"{ss.SETTLE + t}:{f}" for t, f in shots), **dict(kv.split("=", 1) for kv in cb.GFX), **extra_env, **(env_extra or {}))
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
    tv = getattr(a, "truth_view", None) or a.view  # (the leaf probe runs a small view with the truth of a big one)
    return {"T": t / f"{scene}-rd{tv}-w{a.warm}-T.png", "T2": t / f"{scene}-rd{tv}-w{a.warm}-T2.png", "L": a.out / f"{scene}-L.png", "M": a.out / f"{scene}-M@10.png"}


def sheet(p, out):
    T, L = lm.Img.load(p["T"]), lm.Img.load(p["L"])
    h = lm.heat(T, L)
    big = lm.hstack([lm.half(T), lm.half(L), lm.half(h)])
    screendiff_write(out, big)


def screendiff_write(path, img):
    ss.screendiff.write_png(path, img.w, img.h, img.rgb)


summary = {}


def summary_line(slice_name, results):
    """One line: per scene the seam-fault counts (water streaks, pale-blue outline runs, dark lines on terrain), the level step excess and the ttd."""
    parts = []
    for scene, r in results.items():
        if not r:
            continue
        step = r.get("level_step", (None, None, 0))
        step2 = r.get("level_step2")
        ttd = r.get("ttd", {}).get("sharp_s")
        if step2 is not None:
            # (the fixed metric: top|top excess, and the signed coarse - fine step; the legacy number only counted face folds)
            shown = f"{step2['across'] - step2['beside']:+.1f}/{step2['signed']:+.1f} n{step2['n']}" if step2["n"] else f"- n0"
        else:
            shown = f"{step[0] - step[1]:+.1f}" if step[0] is not None else "-"
        parts.append(f"{scene} streaks {r['streak']['L'][0]} blue {r['blue']['L'][0]} gaps {r['streak_terrain']['L'][0]} step " + shown + " ttd " + (f"{ttd:.0f}s" if ttd is not None else "-"))
    return f"LOD-V2 rig {slice_name}: " + (" | ".join(parts) if parts else "no scene measured")


def ring_columns(text, x, z):
    """The `[lod-ring] n N player (cx, cz)` lines of a run that name another chunk column than the camera's (x, z), counted from the first line that names it (the
    join, before the player is put at the camera, does not count). Returns (lines naming it, lines naming another column, the other columns seen)."""
    want = (int(x // 16), int(z // 16))
    ok = bad = 0
    seen = set()
    for line in text.splitlines():
        if not line.startswith("[lod-ring] ") or " player (" not in line:
            continue
        try:
            c = tuple(int(v) for v in line.split(" player (", 1)[1].split(")", 1)[0].split(","))
        except ValueError:
            continue
        if c == want:
            ok += 1
        elif ok:
            bad += 1
            seen.add(c)
    return ok, bad, sorted(seen)


def settle_scene(a, scene):
    """`--settle N`: up to N long runs of this scene (the cache of the game folder keeps what each one filled) until the run's `[lod-ttd]` lines say the plan has nothing left
    to wait for (waiting 0, queued 0): the pictures then see a settled distant terrain."""
    keep = a.warm
    a.warm = 2400
    for k in range(a.settle):
        f = a.out / f"_settle-{scene}.png"
        run(a, a.tag, "settle", scene, [(2390, str(f))], True, a.n)
        f.unlink(missing_ok=True)
        log = a.out / f"run-settle-{scene}.log"
        t = lm.ttd_from_log(log.read_text(errors="replace")) if log.exists() else {"sharp_s": None, "last_waiting": None}
        print(f"  settle {scene} round {k + 1}/{a.settle}: " + (f"settled at {t['sharp_s']:.1f} s" if t["sharp_s"] is not None else f"waiting {t['last_waiting']}"), flush=True)
        if t["sharp_s"] is not None:
            break
    a.warm = keep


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
    d1 = a.out / f"{scene}-D1@1.png"
    if d1.exists():
        step = lm.level_step(L, lm.Img.load(d1), codes)
        r["level_step"] = step
        lines.append(f"[{scene}] level step |dY| across / beside the edges of the drawn levels: " + (f"{step[0]:.2f} / {step[1]:.2f} ({step[2]} edge pixels): excess {step[0] - step[1]:+.2f}" if step[0] is not None else "no level edge in this picture"))
    d6 = a.out / f"{scene}-D6@6.png"
    if d1.exists():
        # the fixed metric: top|top borders only, classified by the debug hue, not in the fog (fog from 75 % of the distant terrain's distance; needs the D6 picture)
        fog_start = scene_lod_distance(a, scene) * 16 * 0.75
        r2 = lm.level_step2(L, lm.Img.load(d1), codes, lm.Img.load(d6) if d6.exists() else None, fog_start, fog_level=first_fogged_level(getattr(a, "quality", "balanced"), fog_start))
        r["level_step2"] = r2
        lines.append(f"[{scene}] level step, fixed (lod_distance {scene_lod_distance(a, scene)}, fog from {fog_start:.0f} blocks" + ("" if d6.exists() else "; NO D6 picture: fog not filtered") + "): " + lm.format_step2(r2)[0])
        lines.extend(lm.format_step2(r2)[1:])
        # (the leaf lead: the same borders between foliage pixels only)
        rf = lm.level_step2(L, lm.Img.load(d1), codes, lm.Img.load(d6) if d6.exists() else None, fog_start, fog_level=first_fogged_level(getattr(a, "quality", "balanced"), fog_start), only_class=1)
        r["level_step2_foliage"] = rf
        lines.append(f"[{scene}] level step, foliage pixels only: " + lm.format_step2(rf)[0])
        lines.extend(lm.format_step2(rf)[1:])
    log = a.out / f"run-L-{scene}.log"
    if log.exists():
        px, _, pz, *_ = pose(a, scene)
        ok, bad, seen = ring_columns(log.read_text(errors="replace"), px, pz)
        if bad or not ok:
            lines.append(f"[{scene}] RIG FAIL: the LOD ring named the camera's column in {ok} lines and other columns {seen} in {bad} (the player was pushed back: move the spot clear of solid blocks)")
        t = lm.ttd_from_log(log.read_text(errors="replace"))
        r["ttd"] = t
        lines.append(f"[{scene}] ttd (join to settled detail): " + (f"{t['sharp_s']:.1f} s" if t["sharp_s"] is not None else f"not settled in {t['last_age_s']} s (waiting nodes {t['last_waiting']})") + f" from {t['samples']} samples")
    if a.pans:
        frames = [a.out / f"{scene}-pan-L-{k}.png" for k in range(9)]
        tframes = [ROOT / "truth" / f"{scene}-rd{a.view}-pan-T-{k}.png" for k in range(9)]
        for name, fl in (("L", frames), ("T", tframes)):
            if all(f.exists() for f in fl):
                t = lm.temporal([lm.Img.load(f) for f in fl], codes)
                lines.append(f"[{scene}] pan {name}: mean |dY| between neighbours in the distant-terrain pixels " + ", ".join(f"{v:.2f}" for v in t) + f" (mean {sum(t) / len(t):.2f})")
    sheet(p, a.out / f"{scene}-sheet.png")
    summary[scene] = r
    return r


def shots(a):
    a.out = ROOT / a.slice
    a.out.mkdir(parents=True, exist_ok=True)
    (ROOT / "truth").mkdir(parents=True, exist_ok=True)
    g = ss.WORK / f"game-look-{a.tag}-{a.view}"
    if not (g / "lodcache").exists() and not a.ttd_cold:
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
        if a.settle and not a.ttd_cold:
            settle_scene(a, scene)
        if a.ttd_cold:
            # a cold fill: this game folder's distant-terrain cache goes first, so the join -> settled time includes seeding and meshing everything
            shutil.rmtree(g / "lodcache", ignore_errors=True)
        run(a, a.tag, "L", scene, seq, True, a.n)
        print(f"  L+M+diag {scene}: {sum(Path(f).exists() for _, f in seq)} of {len(seq)} pictures", flush=True)
        if scene in a.level_scenes_list:
            for k in a.levels_list:
                take(a, a.tag, f"L{k}", scene, a.out / f"{scene}-L{k}.png", True, a.n, {"MC_LOD_DEBUG_LEVEL": k})
        if a.pans and scene == a.pan_scene:
            pan(a, scene)
        measure_scene(a, scene, lines)
    line = summary_line(a.slice, summary)
    lines.append(line)
    (a.out / "numbers.txt").open("a", encoding="utf-8").write("\n".join(lines) + "\n")
    print(line, flush=True)


def leaf_probe(a):
    """`leaf`: the brightness of foliage per forced level (`MC_LOD_DEBUG_LEVEL=k`: every distant voxel at level >= k), same camera, one run a level with the normal picture and the
    mask: mean luminance of the foliage-class pixels per distance band. Levels 0..2 keep the hashed leaf holes (LEAF_OPEN_SCALE), levels >= 3 are opaque far leaves: the
    step 2 -> 3 is the lead of the lod-border-step root-cause report (a forest 8-10 % brighter at level 3)."""
    a.out = ROOT / a.slice
    a.out.mkdir(parents=True, exist_ok=True)
    scene = a.scenes_list[0]
    g = ss.WORK / f"game-look-{a.tag}-{a.view}"
    if not (g / "lodcache").exists():
        print("priming the distant-terrain cache (one long run)...", flush=True)
        keep = a.warm
        a.warm = 2400
        run(a, a.tag, "prime", scene, [(2300, str(a.out / "_prime.png"))], True, a.n)
        a.warm = keep
        (a.out / "_prime.png").unlink(missing_ok=True)
    lines = [f"== leaf probe {a.slice} (tag {a.tag}, exe {a.exe}, scene {scene}, view {a.view}, quality {a.quality}) " + time.strftime("%Y-%m-%d %H:%M")]
    table = {}
    for k in a.levels_list:
        fl, fm = a.out / f"{scene}-leaf{k}-L.png", a.out / f"{scene}-leaf{k}-M@10.png"
        for f in (fl, fm):
            f.unlink(missing_ok=True)
        run(a, a.tag, f"leaf{k}", scene, [(a.warm - 14, str(fl)), (a.warm - 10, str(fm))], True, a.n, {"MC_LOD_DEBUG_LEVEL": k})
        if not (fl.exists() and fm.exists()):
            lines.append(f"level {k}: pictures missing")
            continue
        codes = lm.decode_mask(lm.Img.load(fm))
        means = lm.class_band_means(lm.Img.load(fl), codes, 1)
        table[k] = means
        lines.append(f"forced level {k}: foliage mean Y per band (px) " + ", ".join(f"{lm.BANDS[b] if b < 3 else '512+'}: {v[0]:.1f} ({v[1]})" for b, v in means.items()))
        tp = paths(a, scene)["T"]
        if tp.exists():
            # (the truth at the same pixels: the real chunks' foliage, to 512 blocks)
            tm = lm.class_band_means(lm.Img.load(tp), codes, 1)
            lines.append(f"   truth at those pixels: " + ", ".join(f"{lm.BANDS[b] if b < 3 else '512+'}: {v[0]:.1f}" for b, v in tm.items()) + "; L / truth: " + ", ".join(f"{lm.BANDS[b] if b < 3 else '512+'}: {means[b][0] / v[0]:.3f}" for b, v in tm.items() if b in means and v[0] > 0))
    for k in a.levels_list:
        k1 = str(int(k) + 1)
        if k in table and k1 in table:
            for b in sorted(set(table[k]) & set(table[k1])):
                lines.append(f"level {k} -> {k1}, band {lm.BANDS[b] if b < 3 else '512+'}: {table[k1][b][0] / table[k][b][0] - 1:+.1%} (mean Y {table[k][b][0]:.1f} -> {table[k1][b][0]:.1f})")
    print("\n".join(lines), flush=True)
    (a.out / "leaf-numbers.txt").open("a", encoding="utf-8").write("\n".join(lines) + "\n")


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
    line = summary_line(a.slice, summary)
    lines.append(line)
    (a.out / "numbers.txt").open("a", encoding="utf-8").write("\n".join(lines) + "\n")
    print(line, flush=True)


def selftest_summary():
    """The summary line on a made-up result."""
    r = {"streak": {"L": (2, 30, 900)}, "blue": {"L": (1, 9, 900)}, "streak_terrain": {"L": (3, 40, 900)}, "level_step": (9.0, 4.5, 10), "ttd": {"sharp_s": 38.0}}
    line = summary_line("self", {"OS": r, "DS": None, "FS": dict(r, ttd={"sharp_s": None}, level_step=(None, None, 0))})
    assert line == "LOD-V2 rig self: OS streaks 2 blue 1 gaps 3 step +4.5 ttd 38s | FS streaks 2 blue 1 gaps 3 step - ttd -", line
    fixed = {"n": 120, "across": 7.0, "beside": 6.5, "signed": -0.8, "pairs": {}, "fogged": 3}
    line = summary_line("self", {"HC": dict(r, level_step2=fixed), "DS": dict(r, level_step2={"n": 0, "across": None, "beside": None, "signed": None, "pairs": {}, "fogged": 9})})
    assert line == "LOD-V2 rig self: HC streaks 2 blue 1 gaps 3 step +0.5/-0.8 n120 ttd 38s | DS streaks 2 blue 1 gaps 3 step - n0 ttd 38s", line
    assert summary_line("x", {}) == "LOD-V2 rig x: no scene measured"
    # the ring check: the join at the spawn column is fine, the later flips back to it are not
    spawn_line, cam_line = "[lod-ring] n 8 player (10, 16): 0 columns left", "[lod-ring] n 8 player (22, 25): 0 columns left"
    log = "\n".join([spawn_line] + [cam_line] * 3 + [spawn_line]) + "\n"
    assert ring_columns(log, 364.5, 407.5) == (3, 1, [(10, 16)]), ring_columns(log, 364.5, 407.5)
    assert first_fogged_level("fast", 672.0) == 2 and first_fogged_level("fast", 3072.0) == 4 and first_fogged_level("balanced", 672.0) is None
    assert ring_columns(cam_line + "\n", 364.5, 407.5) == (1, 0, [])
    print("lod_look_shots selftest OK")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--warm", type=int, default=2400)
    for name in ("shots", "report", "leaf"):
        r = sub.add_parser(name)
        r.add_argument("--exe", default="")
        r.add_argument("--slice", required=True)
        r.add_argument("--tag", default="base")
        r.add_argument("--scenes", default="FS" if name == "leaf" else "S,E,N,W")
        r.add_argument("--n", type=int, default=4)
        r.add_argument("--view", type=int, default=32)
        r.add_argument("--levels", default="2,3" if name == "leaf" else "")
        r.add_argument("--level-scenes", default="E")
        r.add_argument("--diag", default="")
        r.add_argument("--diag-scenes", default="E")
        r.add_argument("--pans", action="store_true")
        r.add_argument("--pan-scene", default="E")
        r.add_argument("--retake-truth", action="store_true")
        r.add_argument("--quality", default="balanced", help="lod_quality of the L runs (fast = coarser levels nearer: more level borders in view)")
        r.add_argument("--truth-view", type=int, default=None, help="the view distance of the kept truth pictures (leaf probe: --view 12 with the rd32 truth; the pictures must exist)")
        r.add_argument("--lod-distance", type=int, default=None, help="lod_distance in chunks of every scene (default: view + 24, HC 256)")
        r.add_argument("--no-plants", action="store_true", help="lod_plants=off (the A/B without the real plants past the seam)")
        r.add_argument("--warm", type=int, default=2000)
        r.add_argument("--size", default="1920x1080")
        r.add_argument("--timeout", type=int, default=1800)
        r.add_argument("--v2", action="store_true", help="the five V2-0 scenes (OS,DS,FS,ZF,PL) with the diagnosis views " + V2_DIAG)
        r.add_argument("--zoom", type=int, default=4, help="the zoom amount of the ZF scene")
        r.add_argument("--settle", type=int, default=0, help="up to N long priming runs per scene until the LOD reports settled (waiting 0, queued 0) before the pictures")
        r.add_argument("--ttd-cold", action="store_true", help="wipe the game folder's distant-terrain cache before the L run (a cold fill's ttd)")
    sp_ = sub.add_parser("spots")
    sp_.add_argument("--radius", type=int, default=384)
    sub.add_parser("selftest")
    a = ap.parse_args()
    if a.cmd == "selftest":
        lm.selftest()
        sp.selftest()
        return selftest_summary()
    if a.cmd == "spots":
        spots = sp.find(cb.WORLD, cb.spawn(), a.radius, out=ROOT / "spots.json")
        print(__import__("json").dumps(spots, indent=1))
        return 0 if all(k in spots for k in V2_SCENES) else 1
    if a.cmd == "gen":
        return cb.gen(a)
    a.size = tuple(int(v) for v in a.size.split("x"))
    if a.v2:
        a.scenes = ",".join(V2_SCENES)
        a.diag = a.diag or V2_DIAG
        a.diag_scenes = ",".join(V2_SCENES)
    a.scenes_list = a.scenes.split(",")
    a.levels_list = [v for v in a.levels.split(",") if v]
    a.level_scenes_list = a.level_scenes.split(",")
    a.diag_list = [v for v in a.diag.split(",") if v]
    a.diag_scenes_list = a.diag_scenes.split(",")
    if a.cmd == "leaf":
        return leaf_probe(a)
    return shots(a) if a.cmd == "shots" else report(a)


if __name__ == "__main__":
    sys.exit(main())
