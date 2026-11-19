"""LOWEND-5's bench: the rain and snow over the fancy radius (`rain_radius=fancy`, 21 x 21 columns) against the Fast radius (`fast`, 11 x 11), both renderers.

    python -I tools/scripts/rain_radius_bench.py [--exe EXE] [--rounds 5] [--sizes 1920x1080,3840x2160] [--renderers gl,vulkan] [SCENE...]
        (default scene: rain; any scene of tools/screens/scenes works)

Each run is `screens.render_rust` of the scene (a copy of its file with the size set, drawn offscreen with `MC_SCENE_FBO=1`) with `MC_FRAME_LOG`,
`MC_GPU_TIMER=1`, `MC_GPU_PASS=1` (the GPU ms of every frame-log lap, `#g_<lap>`), the frame limiter off and the terrain's GPU culling off. The two
variants alternate inside every round (the order flips every round); the table gives the median over the rounds of the per-frame medians: wall ms,
the weather lap's CPU ms (`l_weather`), its GPU ms (`#g_l_weather`) and the whole frame's GPU ms (`#gpu_us`). The PC is shared (the user's game, other
agents' clients): a line says how many other `mc-client` processes ran at the start of every round; mark such rounds noisy.
"""
import argparse
import os
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dry_sink_bench as base  # noqa: E402  (the log parser, the sized scene copies and the client count)
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

VARIANTS = [("fancy", "fancy"), ("fast", "fast")]


def one(scene, exe, renderer, radius):
    log = screens.RUN / scene / "rainbench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": renderer, "MC_GFX_GPU_CULLING": "off", "MC_GFX_RAIN_RADIUS": radius, "MC_FRAME_LOG": str(log), "MC_GPU_TIMER": "1",
           "MC_GPU_PASS": "1", "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1"}
    if renderer == "vulkan":
        env["MC_GFX_VK_TIER"] = "modern"
    saved = {k: os.environ.get(k) for k in [*env, "MC_OPT_RAIN_RADIUS", "MC_EMU_PROFILE", "MC_GFX_VK_TIER"]}
    os.environ.pop("MC_OPT_RAIN_RADIUS", None)
    os.environ.pop("MC_EMU_PROFILE", None)
    os.environ.update(env)
    try:
        screens.render_rust(scene, exe)
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    return base.parse_log(log)


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["rain"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    ap.add_argument("--renderers", default="gl,vulkan")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    sizes = a.sizes.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        base.sized_scenes(sizes, a.scenes, tmp)
        for renderer in a.renderers.split(","):
            for size in sizes:
                screens.SCENES = Path(tmp) / size
                for scene in a.scenes:
                    rows = {n: [] for n, _ in VARIANTS}
                    noisy = []
                    for rnd in range(a.rounds):
                        noisy.append(base.other_clients())
                        for name, flag in (VARIANTS if rnd % 2 == 0 else VARIANTS[::-1]):
                            spans = one(scene, exe, renderer, flag)
                            rows[name].append(spans)
                            print(f"  {renderer} {scene} {size} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, weather cpu {spans.get('l_weather', 0):.3f} ms, "
                                  f"weather gpu {spans.get('#g_l_weather', 0) / 1000:.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                    print(f"\n{renderer} {scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                    print(f"{'variant':8} {'wall ms':>8} {'weather cpu':>11} {'weather gpu':>11} {'gpu ms':>7}")
                    for name, _ in VARIANTS:
                        med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                        print(f"{name:8} {med('(wall per frame)'):8.3f} {med('l_weather'):11.3f} {med('#g_l_weather') / 1000:11.3f} {med('#gpu_us') / 1000:7.3f}")
                    print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
