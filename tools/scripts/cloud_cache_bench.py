"""SOD-20's bench: the fancy clouds from the cached mesh (`vk_cached_clouds=on`) against the tesselator batch built every frame (`off`), Vulkan.

    python -I tools/scripts/cloud_cache_bench.py [--exe EXE] [--rounds 5] [--sizes 1920x1080,3840x2160] [SCENE...]
        (default scene: vkd_clouds, the saved plains world looking up at the clouds; any scene of tools/screens/scenes works)

Each run is `screens.render_rust` of the scene (a copy of its file with the size set, drawn offscreen with `MC_SCENE_FBO=1`) with `MC_FRAME_LOG`,
`MC_GPU_TIMER=1`, the frame limiter off and the terrain's GPU culling off (its draw order varies from frame to frame; it does not change the cost
of the clouds). The two variants alternate inside every round; the table gives the median over the rounds of the per-frame medians: wall ms, the main
thread's CPU ms, its clouds laps (`l_clouds` + `l_clouds2`), the emulator's render thread ms (`#emu_worker_us`: busy plus waits; `emu_worker_cpu`:
its CPU time) and the GPU ms (`#gpu_us`, the whole frame). The PC is shared (the user's game, other agents' clients): a line says how many other
`mc-client` processes ran at the start of every round; mark such rounds noisy.
"""
import argparse
import os
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dry_sink_bench as base  # noqa: E402  (the log parser, the sized scene copies and the client count)
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

VARIANTS = [("batch", "off"), ("cached", "on")]


def one(scene, exe, switch):
    log = screens.RUN / scene / "cloudbench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_GFX_GPU_CULLING": "off", "MC_GFX_VK_CACHED_CLOUDS": switch, "MC_FRAME_LOG": str(log),
           "MC_GPU_TIMER": "1", "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1"}
    saved = {k: os.environ.get(k) for k in [*env, "MC_EMU_CLOUD_CACHE", "MC_EMU_PROFILE"]}
    os.environ.pop("MC_EMU_CLOUD_CACHE", None)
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
    ap.add_argument("scenes", nargs="*", default=["vkd_clouds"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    sizes = a.sizes.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        base.sized_scenes(sizes, a.scenes, tmp)
        for size in sizes:
            screens.SCENES = Path(tmp) / size
            for scene in a.scenes:
                rows = {n: [] for n, _ in VARIANTS}
                noisy = []
                for rnd in range(a.rounds):
                    noisy.append(base.other_clients())
                    # (the order of the two alternates, so a trend of the machine does not favour one)
                    for name, flag in (VARIANTS if rnd % 2 == 0 else VARIANTS[::-1]):
                        spans = one(scene, exe, flag)
                        rows[name].append(spans)
                        print(f"  {scene} {size} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, clouds {spans.get('l_clouds', 0) + spans.get('l_clouds2', 0):.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                print(f"\n{scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                print(f"{'variant':8} {'wall ms':>8} {'cpu ms':>8} {'clouds ms':>9} {'rthread ms':>10} {'rt cpu ms':>9} {'gpu ms':>7}")
                for name, _ in VARIANTS:
                    med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                    clouds = statistics.median(r.get("l_clouds", 0.0) + r.get("l_clouds2", 0.0) for r in rows[name])
                    print(f"{name:8} {med('(wall per frame)'):8.3f} {med('cpu_total'):8.3f} {clouds:9.3f} {med('#emu_worker_us') / 1000:10.3f} {med('emu_worker_cpu'):9.3f} {med('#gpu_us') / 1000:7.3f}")
                print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
