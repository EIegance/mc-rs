"""SOD-22's bench: the sky after the opaque terrain (`vk_sky_after_opaque=on`) against the sky first (`off`), Vulkan.

    python -I tools/scripts/sky_late_bench.py [--exe EXE] [--rounds 5] [--sizes 1920x1080,3840x2160] [--clouds] [SCENE...]
        (default scenes: sg_village vkd_sky; any scene of tools/screens/scenes works)

Each run is `screens.render_rust` of the scene (a copy of its file with the size set and the clouds off - with clouds drawn before the terrain the sky keeps its
place and the option does nothing; `--clouds` leaves them as the scene has them - drawn offscreen with `MC_SCENE_FBO=1`) with `MC_FRAME_LOG`,
`MC_GPU_TIMER=1`, the frame limiter off and the terrain's GPU culling off. The two variants alternate inside every round; the table gives the median
over the rounds of the per-frame medians: wall ms, the main thread's CPU ms and the GPU ms (`#gpu_us`, the whole frame). The PC is shared: a line says
how many other `mc-client` processes ran at the start of every round; mark such rounds noisy.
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

VARIANTS = [("first", "off"), ("after", "on")]


def sized_scenes(sizes, scenes, tmp, clouds):
    """Copies of the scenes' files with the size set (and the clouds off): tmp/<WxH>/<scene>.txt."""
    for size in sizes:
        w, h = size.split("x")
        d = Path(tmp) / size
        d.mkdir(parents=True, exist_ok=True)
        for sc in scenes:
            lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{sc}.txt").read_text(encoding="utf-8").splitlines() if not re.match(r"\s*(width|height)\s*=", l)]
            extra = [] if clouds else ["opt.clouds=false"]
            (d / f"{sc}.txt").write_text("\n".join([*lines, f"width={w}", f"height={h}", *extra]) + "\n", encoding="utf-8")


def one(scene, exe, switch):
    log = screens.RUN / scene / "skybench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_GFX_GPU_CULLING": "off", "MC_GFX_VK_SKY_AFTER_OPAQUE": switch, "MC_FRAME_LOG": str(log),
           "MC_GPU_TIMER": "1", "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1"}
    saved = {k: os.environ.get(k) for k in [*env, "MC_EMU_SKY_LATE", "MC_EMU_PROFILE"]}
    os.environ.pop("MC_EMU_SKY_LATE", None)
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
    ap.add_argument("scenes", nargs="*", default=["sg_village", "vkd_sky"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    ap.add_argument("--clouds", action="store_true", help="leave the scenes' clouds on (the option then does nothing below the cloud layer)")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    sizes = a.sizes.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        sized_scenes(sizes, a.scenes, tmp, a.clouds)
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
                        print(f"  {scene} {size} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                print(f"\n{scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                print(f"{'variant':8} {'wall ms':>8} {'cpu ms':>8} {'gpu ms':>7}")
                for name, _ in VARIANTS:
                    med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                    print(f"{name:8} {med('(wall per frame)'):8.3f} {med('cpu_total'):8.3f} {med('#gpu_us') / 1000:7.3f}")
                print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
