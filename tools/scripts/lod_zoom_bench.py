"""LOD V2-3 (D1) A/B rig: the zoom cycle on a seed world, once with the retained-section LRU (default) and once with `MC_LOD_RETAIN_MB=0` (the old rule), same binary.

One run per (render distance, arm): the camera stands still on seed terrain (lod_seed on, cold distant-terrain cache), the zoom key is held from path tick Z1 to Z2 (the first zoom: the cone
refines from the store), let go until Z3, held again until Z4 (the second zoom: with the LRU the finer sections are still on the renderer), then let go and the camera stands to the end.

    python -I tools/scripts/lod_zoom_bench.py run --exe mc-client.exe [--views 12,16,24,32] [--zoom 4] [--arms lru,old] [--size 1920x1080] [--lod-distance 128]
    python -I tools/scripts/lod_zoom_bench.py table [--out DIR]                       (the numbers again from the logs)

Numbers per run, from the fine `[lod-ttd]` lines (`MC_LOD_LOG=fine`, one every 0.1 s) and the frame log (`MC_GPU_TIMER`): `ttd1` / `ttd2` = seconds from the key press until nothing in the plan waits (waiting 0, queued 0)
after the plan has the zoom cone; peak resident sections, retained / revived counters; GPU ms (median `#gpu_us`) over the zoomed windows and over the last third (normal view, after the cycle); the game's
peak working set (MB). The game runs through bgproc / pc_gate (one PC game session, benchmark: exclusive, low power off so the GPU ms is real). Output: `MC_ZOOM_OUT` (default U:/mcwt/reports/lod-v2-3),
work dir `MC_ZOOM_DIR` (default D:/mc-offload/scratch/agent-af5557145075a38db).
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
WORK = Path(os.environ.get("MC_ZOOM_DIR", "D:/mc-offload/scratch/agent-af5557145075a38db"))
os.environ.setdefault("MC_LFX_DIR", str(WORK))
os.environ.setdefault("MC_CI_DIR", str(WORK))
import lodfix3_shots as lf  # noqa: E402  (the seed world, its game folders and the helpers)

cb, pb, s, ls = lf.cb, lf.pb, lf.s, lf.ls
SETTLE = lf.SETTLE
OUT = Path(os.environ.get("MC_ZOOM_OUT", "U:/mcwt/reports/lod-v2-3"))
# the camera: a spot of the seed-26 world with a long view (lodfix3's pictures); looks along +z with a little down
CAM = dict(x=100.0, y=150.0, z=-300.0, yaw=0.0, pitch=3.0)
T = dict(z1=2400, z2=3000, z3=3400, z4=4000, end=4900)  # path ticks (20 per second)


def rows(text):
    out = []
    for line in text.splitlines():
        if not line.startswith("[lod-ttd] "):
            continue
        f = line.split()
        try:
            out.append({f[i]: int(f[i + 1]) for i in range(1, len(f) - 1, 2)})
        except ValueError:
            pass
    return out


def ttd(rs, press, settle=2):
    """Seconds from the press until the plan holds the zoom cone and has nothing left to wait for (settle lines in a row)."""
    after = [r for r in rs if r.get("bt", -1) >= press and "zoomed" in r]
    for i in range(len(after) - settle + 1):
        w = after[i:i + settle]
        if all(r["zoomed"] > 0 and r["waiting"] == 0 and r["queued"] == 0 for r in w) and len({r["uploads"] for r in w}) == 1:
            return (w[0]["bt"] - press) / 20.0
    return None


def gpu_rows(flog):
    names, out = None, []
    for l in Path(flog).read_text(encoding="utf-8").splitlines():
        if l.startswith("names "):
            names = ["(wall per frame)"] + l[len("names "):].split()
        elif names and l[:1].isdigit():
            out.append(dict(zip(names, (float(v) for v in l.split()[1:]))))
    return out


def median(v):
    v = sorted(v)
    return v[len(v) // 2] if v else None


def summarize(tag):
    log = OUT / f"run-{tag}.log"
    rs = rows(log.read_text(errors="replace"))
    d = {"ttd1": ttd(rs, T["z1"]), "ttd2": ttd(rs, T["z3"])}
    d["peak_resident"] = max((r["resident"] for r in rs), default=0)
    d["peak_retained"] = max((r.get("retained", 0) for r in rs), default=0)
    d["revived"] = max((r.get("revived", 0) for r in rs), default=0)
    d["zoomed_max"] = max((r.get("zoomed", 0) for r in rs), default=0)
    d["end_resident"] = rs[-1]["resident"] if rs else 0
    fl = OUT / f"frames-{tag}.log"
    if fl.exists():
        g = gpu_rows(fl)

        def win(a, b):
            return median([r["#gpu_us"] / 1000 for r in g if a <= r.get("#bt", -1e9) < b and r.get("#gpu_us", 0) > 0])

        d["gpu_normal0"] = win(T["z1"] - 400, T["z1"])
        d["gpu_zoom1"] = win(T["z1"] + 400, T["z2"])
        d["gpu_zoom2"] = win(T["z3"] + 300, T["z4"])
        d["gpu_end"] = win(T["end"] - 400, T["end"] + 1)
    return d


def run_one(a, view, arm):
    exe = str(Path(a.exe).resolve())
    base = lf.base_world(exe, a.seed)
    tag = f"rd{view}-{arm}"
    g = WORK / f"game-zoom-{view}-{arm}"
    pb.write_options(g, {"viewDistance": "0"})
    for name in ("rust-extensions.txt", "rust-extensions.txt.old", "rust-graphics.txt.old"):
        (g / name).unlink(missing_ok=True)
    shutil.rmtree(g / "lodcache", ignore_errors=True)  # a cold cache: both arms fill the same way
    save = g / "saves" / "lfx"
    shutil.rmtree(save, ignore_errors=True)
    shutil.copytree(base, save)
    # (the pinned camera body must not be pulled back by the server: a survival player at y=150 falls and the plan never settles; see rig_creative.py)
    ls.rig_creative.creative_world(save)
    (save / "lod-world-id.txt").write_text("zb\n" + "%016x\n" % (0x20B0F1 + a.seed), encoding="utf-8")
    dist = a.lod_distance or max(view + 24, 96)
    gfx = ["renderer=vulkan", f"render_distance={view}", "lod=on", f"lod_distance={dist}", "lod_quality=balanced", "client_relight=off", "terrain_path=native", "lod_seed=on", "clouds=off"]
    (g / "rust-graphics.txt").write_text("\n".join(gfx) + "\n", encoding="utf-8")
    spec = WORK / f"spec-zoom-{tag}.txt"
    spec.write_text(ls.spec_text(CAM["x"], CAM["y"], CAM["z"], T["end"], CAM["yaw"], CAM["pitch"],
                                 extra={"daytime": 6000, "clear": 1, "zoom": 1, "zoom_at": T["z1"], "zoom_off": T["z2"], "zoom2_at": T["z3"], "zoom2_off": T["z4"]}))
    OUT.mkdir(parents=True, exist_ok=True)
    flog = OUT / f"frames-{tag}.log"
    flog.unlink(missing_ok=True)
    env = dict(os.environ, **dict(x.split("=", 1) for x in cb.GFX))
    env.update(MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(view), MC_LOD_LOG="fine", MC_OPT_ZOOM_AMOUNT=str(a.zoom),
               MC_GPU_TIMER="1", MC_FRAME_LOG=str(flog), MC_GFX_FPS_LIMIT="unlimited")
    if arm == "old":
        env["MC_LOD_RETAIN_MB"] = "0"
    shots = [(SETTLE + t, str(OUT / f"zoom-rd{view}-{arm}-t{t}.png")) for t in ((T["z1"] - 20, T["z2"] - 20, T["z2"] + 60) if a.shots else ())]
    if shots:
        env["MC_SHOT_AGES"] = ",".join(f"{t}:{f}" for t, f in shots)
    cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(save), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(a.size[0]), "--height", str(a.size[1])]
    log = OUT / f"run-{tag}.log"
    t0 = time.time()
    cb.run_client(cmd, env, log, g, a.timeout)
    print(f"  {tag}: {time.time() - t0:.0f} s", flush=True)


def fmt(v, p=2):
    return "-" if v is None else (f"{v:.{p}f}" if isinstance(v, float) else str(v))


def table():
    lines = []
    for lg in sorted(OUT.glob("run-rd*-*.log")):
        tag = lg.stem[4:]
        try:
            d = summarize(tag)
        except Exception as e:  # noqa: BLE001
            lines.append(f"{tag}: {e}")
            continue
        lines.append(f"{tag:12} ttd1 {fmt(d['ttd1'])} s  ttd2 {fmt(d['ttd2'])} s | resident peak {d['peak_resident']} end {d['end_resident']} retained peak {d['peak_retained']} revived {d['revived']} "
                     f"cone max {d['zoomed_max']} | gpu ms normal {fmt(d.get('gpu_normal0'), 3)} zoom1 {fmt(d.get('gpu_zoom1'), 3)} zoom2 {fmt(d.get('gpu_zoom2'), 3)} end {fmt(d.get('gpu_end'), 3)}")
    txt = "\n".join(lines)
    (OUT / "numbers.txt").write_text(txt + "\n", encoding="utf-8")
    print(txt)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["run", "table"])
    ap.add_argument("--exe", default="mc-client.exe")
    ap.add_argument("--views", default="12,16,24,32")
    ap.add_argument("--arms", default="lru,old")
    ap.add_argument("--zoom", type=int, default=4)
    ap.add_argument("--seed", type=int, default=26)
    ap.add_argument("--lod-distance", type=int, default=0)
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--timeout", type=int, default=1500)
    ap.add_argument("--shots", action="store_true", help="a picture before the first zoom, in it, and after the release")
    a = ap.parse_args()
    a.size = tuple(int(v) for v in a.size.split("x"))
    OUT.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    if a.cmd == "run":
        for view in (int(v) for v in a.views.split(",")):
            for arm in a.arms.split(","):
                run_one(a, view, arm)
        table()
    else:
        table()


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench(full_power=True)  # a benchmark: exclusive PC game session, FULL power (low power never finishes the fill: ttd and GPU ms need the real CPU; both arms alike)
    main()
