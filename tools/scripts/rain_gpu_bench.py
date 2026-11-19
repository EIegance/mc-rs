"""PERF-RAIN's bench: the weather pass (rain, snow) GPU and CPU ms with a lossless option off and on, Vulkan.

    python -I tools/scripts/rain_gpu_bench.py [--exe EXE] [--rounds 5] [--sizes 1920x1080,3840x2160] [--wait 900] [--variants early_alpha] [SCENE...]
        (default scenes: rain)

Each run is `screens.render_rust` of the scene (a copy of its file with the size and a longer `wait` set, drawn offscreen with `MC_SCENE_FBO=1`) with
`MC_FRAME_LOG`, `MC_GPU_TIMER=1`, `MC_GPU_PASS=1` (the GPU ms of every frame-log lap, `#g_<lap>`), the frame limiter off and the terrain's GPU culling off.
The off and on runs alternate inside every round (the order flips every round); the table gives the median over the rounds of the per-frame medians:
the weather lap's CPU ms (`l_weather`), its GPU ms (`#g_l_weather`) and the whole frame's GPU ms (`#gpu_us`). A line says how many other `mc-client`
processes ran at the start of every round; mark such rounds noisy. A round whose weather GPU is 0 (the world had not loaded) is dropped.
"""
import argparse
import os
import re
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dry_sink_bench as base  # noqa: E402  (the log parser and the client count)
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

# name: the environment of (off, on)
VARIANTS = {
    "early_alpha": ({"MC_EMU_EARLY_ALPHA": "0"}, {"MC_EMU_EARLY_ALPHA": "1"}),
}


def sized_scenes(sizes, scenes, tmp, wait):
    for size in sizes:
        w, h = size.split("x")
        d = Path(tmp) / size
        d.mkdir(parents=True, exist_ok=True)
        for sc in scenes:
            lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{sc}.txt").read_text(encoding="utf-8").splitlines()
                     if not re.match(r"\s*(width|height|wait)\s*=", l)]
            (d / f"{sc}.txt").write_text("\n".join([*lines, f"width={w}", f"height={h}", f"wait={wait}"]) + "\n", encoding="utf-8")


def one(scene, exe, env_extra):
    log = screens.RUN / scene / "rainbench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_GPU_CULLING": "off", "MC_FRAME_LOG": str(log), "MC_GPU_TIMER": "1", "MC_GPU_PASS": "1",
           "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1", "MC_GFX_VK_TIER": "modern", **env_extra}
    saved = {k: os.environ.get(k) for k in [*env, "MC_EMU_PROFILE"]}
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
    ap.add_argument("--wait", type=int, default=900)
    ap.add_argument("--variants", default="early_alpha")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    sizes = a.sizes.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        sized_scenes(sizes, a.scenes, tmp, a.wait)
        for variant in a.variants.split(","):
            envs = dict(zip(("off", "on"), VARIANTS[variant]))
            for size in sizes:
                screens.SCENES = Path(tmp) / size
                for scene in a.scenes:
                    rows = {n: [] for n in envs}
                    noisy = []
                    for rnd in range(a.rounds):
                        noisy.append(base.other_clients())
                        for name in (list(envs) if rnd % 2 == 0 else list(envs)[::-1]):
                            spans = one(scene, exe, envs[name])
                            if spans.get("#g_l_weather", 0) <= 0:
                                print(f"  round {rnd + 1} {name}: no weather GPU time (world not loaded?), dropped", flush=True)
                                continue
                            rows[name].append(spans)
                            print(f"  {variant} {scene} {size} round {rnd + 1} {name}: weather cpu {spans.get('l_weather', 0):.3f} ms, weather gpu "
                                  f"{spans.get('#g_l_weather', 0) / 1000:.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                    print(f"\n{variant} {scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                    print(f"{'variant':8} {'n':>2} {'weather cpu':>11} {'weather gpu':>11} {'gpu ms':>7}")
                    for name in envs:
                        if not rows[name]:
                            continue
                        med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                        print(f"{name:8} {len(rows[name]):2} {med('l_weather'):11.3f} {med('#g_l_weather') / 1000:11.3f} {med('#gpu_us') / 1000:7.3f}")
                    print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
