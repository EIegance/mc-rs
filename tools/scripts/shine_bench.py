"""SHINE's GPU bench: the emissive glow on (`shine_emissive=on`) against off on the same scene, Vulkan.

    python -I tools/scripts/shine_bench.py [--exe EXE] [--rounds 5] [--sizes 1920x1080,3840x2160] [SCENE...]   (default scene: shine_dark)

Like clouds_far_bench.py: each run is `screens.render_rust` of a copy of the scene (size set, the option switched, offscreen with `MC_SCENE_FBO=1`) with
`MC_FRAME_LOG`, `MC_GPU_TIMER=1`, the frame limiter off and the terrain's GPU culling off; the variants alternate inside every round; the table gives the
median over the rounds of the per-frame medians: wall ms, the main thread's CPU ms and the GPU ms (`#gpu_us`, the whole frame).
"""
import argparse
import os
import re
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import clouds_far_bench as cfb  # noqa: E402  (the log parser)
import dry_sink_bench as base  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402
import shine_shots  # noqa: E402

VARIANTS = [("off", False), ("glow", True)]


def scene_copy(scene, size, on, tmp, log):
    """tmp/<WxH>/<scene>_<variant>.txt: the scene with the size, the option and the bench's environment; returns the new scene's name."""
    w, h = size.split("x")
    name = f"{scene}_{'glow' if on else 'off'}"
    lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{scene}.txt").read_text(encoding="utf-8").splitlines()
             if not re.match(r"\s*(width|height)\s*=", l) and "MC_GFX_SHINE" not in l and not l.startswith("env.MC_FRAME_LOG")]
    lines += [f"width={w}", f"height={h}", f"env.MC_FRAME_LOG={log}"] + [f"env.{k}={v}" for k, v in cfb.BENCH_ENV.items()]
    if on:
        lines += ["env.MC_GFX_SHINE_EMISSIVE=on", "env.MC_GFX_SHINE_GLOW=100"]
    d = Path(tmp) / size
    d.mkdir(parents=True, exist_ok=True)
    (d / f"{name}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return name


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["shine_dark"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    for scene in a.scenes:
        shine_shots.ensure_world(scene)
    real_scenes = screens.SCENES
    with tempfile.TemporaryDirectory() as tmp:
        for size in a.sizes.split(","):
            for scene in a.scenes:
                rows = {n: [] for n, _ in VARIANTS}
                noisy = []
                for rnd in range(a.rounds):
                    noisy.append(base.other_clients())
                    for name, on in (VARIANTS if rnd % 2 == 0 else VARIANTS[::-1]):
                        log = Path(tmp) / f"{scene}_{name}.frames"
                        if log.exists():
                            log.unlink()
                        sc = scene_copy(scene, size, on, tmp, str(log).replace("\\", "/"))
                        screens.SCENES = Path(tmp) / size
                        # (the copy names the same world: its capture dir is the original scene's)
                        shutil_copy_gold(scene, sc)
                        screens.render_rust(sc, exe)
                        screens.SCENES = real_scenes
                        spans = cfb.parse(log)
                        rows[name].append(spans)
                        print(f"  {scene} {size} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                print(f"\n{scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                print(f"{'variant':8} {'wall ms':>8} {'cpu ms':>8} {'gpu ms':>7}")
                for name, _ in VARIANTS:
                    med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                    print(f"{name:8} {med('(wall per frame)'):8.3f} {med('cpu_total'):8.3f} {med('#gpu_us') / 1000:7.3f}")
                print()
    return 0


def shutil_copy_gold(scene, copy):
    """The copy's capture dir is the original's world and chunk list (a scene reads `oracle/golden*/screens/<name>/`)."""
    import shutil
    src, dst = screens.GOLD / scene, screens.GOLD / copy
    if not dst.exists():
        shutil.copytree(src, dst)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
