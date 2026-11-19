"""The GPU bench of `vk_gpu_occlusion` (two-phase occlusion culling of the opaque terrain): off against on, same place, same render distance, Vulkan renderer.

    python -I tools/scripts/occlusion_bench.py [--exe EXE] [--rounds 2] [--views 12,16,24,32] [--places mountain,village] [--always]

Each run is `perf_bench.py run rust` in a world copied from a screens scene's capture (taken, with the chunks of the capture, from the screens scenes: `mountain` is sg_mountain's seed 25,
the camera standing on the hilltop, 1.62 above the surface; `village` is sg_village's seed 60, the camera on the village's ground), so the integrated server generates the terrain round
the camera. The camera stands still after the warm-up and looks round (spin); the client's render distance and the server's view distance are the
asked one. `MC_GPU_TIMER=1`, `MC_FRAME_LOG`, `MC_VK_TERRAIN_LOG=1`, `MC_VK_TERRAIN_OCCLUSION=0|1|always`. Per place, view and setting (medians over the rounds of
the measured phase): GPU ms of the whole frame, wall-clock frame ms (fps) and p99, and what the culling did (the last log line of the run: sections drawn
first / candidates / candidates found hidden, share of the listed quads hidden, whether the controller had it on). The rounds alternate the order.
"""
import argparse
import re
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import graph_bench as gb  # noqa: E402
import perf_bench as pb  # noqa: E402
import screens  # noqa: E402

# seed, scene whose capture holds the level.dat, x, y, z (the eye), warm, spin
PLACES = {
    "mountain": (25, "sg_mountain", -248.5, 97.62, 275.5, 3000, 400),
    "village": (60, "sg_village", 179.5, 71.62, 0.5, 3000, 400),
}


def make_world(seed, scene):
    d = pb.world_dir(seed)
    if (d / "level.dat").exists():
        return
    shutil.copytree(screens.gold_dir(scene) / "world", d)


def phase_stats(tag, warm, spin):
    lines = (pb.RESULTS / f"{tag}.frames").read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    ib = names.index("#bt")
    rows = []
    for l in lines[ni + 1:]:
        p = l.split()
        v = p[2:]
        if len(v) < len(names):
            v += ["0"] * (len(names) - len(v))
        if warm <= float(v[ib]) < warm + spin:
            rows.append((float(p[1]), dict(zip(names, map(float, v)))))
    if not rows:
        return None
    walls = sorted(r[0] for r in rows)
    return {
        "frames": len(rows),
        "wall": statistics.fmean(walls),
        "p99": walls[int((len(walls) - 1) * 0.99)],
        "gpu": statistics.fmean(r[1].get("#gpu_us", 0.0) for r in rows) / 1000.0,
    }


def occ_figures(tag):
    log = pb.RESULTS / f"{tag}.log"
    if not log.exists():
        return None
    last = None
    for l in log.read_text(errors="replace").splitlines():
        if "[terrain-log] occlusion" in l:
            last = l
    if last is None:
        return None
    g = lambda k: int(re.search(rf"{k}: (\d+)", last).group(1))  # noqa: E731
    return {"first": g("last_first"), "cand": g("last_candidates"), "vis": g("last_visible"), "share": float(re.search(r"hidden ([\d.]+) %", last).group(1)), "on": "on: true" in last}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(pb.s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=2)
    ap.add_argument("--views", default="12,16,24,32")
    ap.add_argument("--places", default="mountain,village")
    ap.add_argument("--always", action="store_true", help="the 'on' setting is MC_VK_TERRAIN_OCCLUSION=always (no self-disable)")
    ap.add_argument("--warm", type=int, default=0, help="override the warm-up ticks")
    a = ap.parse_args()
    on_value = "always" if a.always else "1"
    res, figs = {}, {}
    for place in a.places.split(","):
        seed, scene, *_ = PLACES[place]
        make_world(seed, scene)
    for rnd in range(a.rounds):
        for place in a.places.split(","):
            seed, scene, x, y, z, warm, spin = PLACES[place]
            warm = a.warm or warm
            for view in map(int, a.views.split(",")):
                order = ["0", on_value] if rnd % 2 == 0 else [on_value, "0"]
                for setting in order:
                    name = "off" if setting == "0" else "on"
                    tag = f"occ-{place}-{view}-{name}-{rnd}"
                    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", a.exe, "--tag", tag, "--seed", str(seed), "--view", str(min(view, 32)),
                           "--render", "0", "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm), "--spin", str(spin), "--fly", "0", "--timeout", "1500",
                           "--env", "MC_GFX_RENDERER=vulkan", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", "MC_GPU_TIMER=1", "--env", "MC_VK_TERRAIN_LOG=1",
                           "--env", f"MC_VK_TERRAIN_OCCLUSION={setting}"]
                    waited = gb.wait_idle(0)
                    if waited:
                        print(f"{tag}: another client still runs, measured anyway", flush=True)
                    r = subprocess.run(cmd, capture_output=True, text=True)
                    m = phase_stats(tag, warm, spin) if (pb.RESULTS / f"{tag}.frames").exists() else None
                    if m is None:
                        print(f"{tag}: no result\n{r.stdout[-1500:]}{r.stderr[-1500:]}", flush=True)
                        continue
                    key = (place, view, name)
                    res.setdefault(key, []).append(m)
                    if name == "on":
                        f = occ_figures(tag)
                        if f:
                            figs.setdefault(key, []).append(f)
                    print(f"{tag}: {m['frames']} frames, gpu {m['gpu']:.3f} ms, wall {m['wall']:.3f} ms ({1000 / m['wall']:.0f} fps), p99 {m['p99']:.2f} ms", flush=True)
    print()
    print("| place | RD | culling | GPU frame ms | wall ms (fps) | p99 ms | drawn first / candidates / hidden (sections) | quads hidden |")
    print("|---|---|---|---|---|---|---|---|")
    for (place, view, name), ms in sorted(res.items()):
        med = lambda k: statistics.median(m[k] for m in ms)  # noqa: E731
        f = figs.get((place, view, name))
        occ, share = "", ""
        if f:
            last = f[-1]
            occ = f"{last['first']} / {last['cand']} / {last['cand'] - last['vis']}" + ("" if last["on"] else " (self-disabled)")
            share = f"{last['share']:.0f} %"
        print(f"| {place} | {view} | {name} | {med('gpu'):.3f} | {med('wall'):.3f} ({1000 / med('wall'):.0f}) | {med('p99'):.2f} | {occ} | {share} |")
    print()
    for place in a.places.split(","):
        for view in map(int, a.views.split(",")):
            off, on = res.get((place, view, "off")), res.get((place, view, "on"))
            if off and on:
                o, n = statistics.median(m["gpu"] for m in off), statistics.median(m["gpu"] for m in on)
                ow, nw = statistics.median(m["wall"] for m in off), statistics.median(m["wall"] for m in on)
                print(f"{place} RD {view}: frame GPU {o:.3f} -> {n:.3f} ms ({(n / o - 1) * 100:+.1f} %), wall {ow:.2f} -> {nw:.2f} ms ({(nw / ow - 1) * 100:+.1f} %)" if o else f"{place} RD {view}: no GPU time")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
