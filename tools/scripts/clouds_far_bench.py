"""CLOUDS-FAR's bench: the clouds with `clouds_far=on` (distance 32, fade 70) against the vanilla clouds (`off`) on the same scene, Vulkan.

    python -I tools/scripts/clouds_far_bench.py [--exe EXE] [--rounds 5] [--sizes 1920x1080,3840x2160] [SCENE...]
        (default scenes: cloudsfar_vk_fancy, cloudsfar_vk_fast; any scene of tools/screens/scenes with the `env.MC_GFX_CLOUDS_FAR*` lines works)

Each run is `screens.render_rust` of a copy of the scene (the size set, the option switched, drawn offscreen with `MC_SCENE_FBO=1`) with `MC_FRAME_LOG`,
`MC_GPU_TIMER=1`, the frame limiter off and the terrain's GPU culling off. The two variants alternate inside every round; the table gives the median
over the rounds of the per-frame medians (see `dry_sink_bench.parse_log`): wall ms, the main thread's CPU ms, its clouds laps, the render thread's ms
and the GPU ms (`#gpu_us`, the whole frame). A line says how many other `mc-client` processes ran at the start of every round.
"""
import argparse
import re
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dry_sink_bench as base  # noqa: E402  (the log parser and the client count)
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

VARIANTS = [("vanilla", False), ("far", True)]
BENCH_ENV = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_GFX_GPU_CULLING": "off", "MC_GPU_TIMER": "1", "MC_GFX_FPS_LIMIT": "unlimited",
             "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1"}


def scene_copy(scene, size, far, tmp, log):
    """tmp/<WxH>/<scene>_<variant>.txt: the scene with the size, the option and the bench's environment; returns the new scene's name."""
    w, h = size.split("x")
    name = f"{scene}_{'far' if far else 'vanilla'}"
    lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{scene}.txt").read_text(encoding="utf-8").splitlines()
             if not re.match(r"\s*(width|height)\s*=", l) and "MC_GFX_CLOUDS_FAR" not in l and not l.startswith("env.MC_FRAME_LOG")]
    lines += [f"width={w}", f"height={h}", f"env.MC_FRAME_LOG={log}"] + [f"env.{k}={v}" for k, v in BENCH_ENV.items()]
    if far:
        lines += ["env.MC_GFX_CLOUDS_FAR=on", "env.MC_GFX_CLOUDS_FAR_DISTANCE=32", "env.MC_GFX_CLOUDS_FAR_FADE=70"]
    d = Path(tmp) / size
    d.mkdir(parents=True, exist_ok=True)
    (d / f"{name}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return name


def parse(path):
    """{column: median} over the frames that drew the clouds (the log also holds thousands of frames that drew no world); `#gpu_us` over those with a reading."""
    names, rows = None, []
    for l in Path(path).read_text(encoding="utf-8").splitlines():
        if l.startswith("names "):
            names = ["(wall per frame)"] + l[len("names "):].split()
        elif names and l[:1].isdigit():
            rows.append(dict(zip(names, (float(v) for v in l.split()[1:]))))
    steady = rows[len(rows) // 3:]
    drawn = [r for r in steady if r.get("l_clouds", 0) + r.get("l_clouds2", 0) > 0] or steady
    out = {k: statistics.median(r.get(k, 0.0) for r in drawn) for k in names or []}
    gpu = [r["#gpu_us"] for r in drawn if r.get("#gpu_us", 0) > 0]
    out["#gpu_us"] = statistics.median(gpu) if gpu else 0.0
    out["(frames)"] = len(drawn)
    return out


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["cloudsfar_vk_fancy", "cloudsfar_vk_fast"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    a = ap.parse_args(argv)
    import os
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    with tempfile.TemporaryDirectory() as tmp:
        for size in a.sizes.split(","):
            for scene in a.scenes:
                rows = {n: [] for n, _ in VARIANTS}
                noisy = []
                for rnd in range(a.rounds):
                    noisy.append(base.other_clients())
                    for name, far in (VARIANTS if rnd % 2 == 0 else VARIANTS[::-1]):
                        log = Path(tmp) / f"{scene}_{name}.frames"
                        if log.exists():
                            log.unlink()
                        sc = scene_copy(scene, size, far, tmp, str(log).replace("\\", "/"))
                        screens.SCENES = Path(tmp) / size
                        screens.render_rust(sc, exe)
                        spans = parse(log)
                        rows[name].append(spans)
                        print(f"  {scene} {size} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, "
                              f"clouds {spans.get('l_clouds', 0) + spans.get('l_clouds2', 0):.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                print(f"\n{scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                print(f"{'variant':8} {'wall ms':>8} {'cpu ms':>8} {'clouds ms':>9} {'rthread ms':>10} {'gpu ms':>7}")
                for name, _ in VARIANTS:
                    med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                    clouds = statistics.median(r.get("l_clouds", 0.0) + r.get("l_clouds2", 0.0) for r in rows[name])
                    print(f"{name:8} {med('(wall per frame)'):8.3f} {med('cpu_total'):8.3f} {clouds:9.3f} {med('#emu_worker_us') / 1000:10.3f} {med('#gpu_us') / 1000:7.3f}")
                print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
