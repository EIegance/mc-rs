"""GPU ms of the terrain's anisotropic filtering (16x, 4 mip levels) on the edge-line scenes, several executables A/B on the same scene, Vulkan.

    python -I tools/scripts/af_bench.py --exe NAME=PATH [--exe NAME=PATH ...] [--rounds 5] [--sizes 1920x1080] [SCENE ...]   (default: el_dirt_a el_cactus_c af_walls)

Like shine_bench.py: each run is `screens.render_rust` of a copy of the scene (size set, `MC_GFX_MIPMAP_LEVELS=4`, `MC_GFX_ANISOTROPIC=16`, offscreen with
`MC_SCENE_FBO=1`, `MC_FRAME_LOG`, `MC_GPU_TIMER=1`, frame limiter off, GPU culling off); the executables alternate inside every round; the table gives the median
over the rounds of the per-frame medians (the whole frame's GPU ms).
"""
import argparse
import re
import shutil
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import clouds_far_bench as cfb  # noqa: E402  (the log parser)
import dry_sink_bench as base  # noqa: E402
import edge_line_shots  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

AF = {"MC_GFX_MIPMAP_LEVELS": "4", "MC_GFX_ANISOTROPIC": "16"}


def scene_copy(scene, size, tag, tmp, log):
    w, h = size.split("x")
    name = f"{scene}_{tag}"
    lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{scene}.txt").read_text(encoding="utf-8").splitlines()
             if not re.match(r"\s*(width|height)\s*=", l) and not l.startswith("env.")]
    lines += [f"width={w}", f"height={h}", f"env.MC_FRAME_LOG={log}"] + [f"env.{k}={v}" for k, v in {**cfb.BENCH_ENV, **AF}.items()]
    d = Path(tmp) / size
    d.mkdir(parents=True, exist_ok=True)
    (d / f"{name}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return name


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["el_dirt_a", "el_cactus_c", "af_walls"])
    ap.add_argument("--exe", action="append", required=True, help="NAME=PATH")
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1920x1080")
    a = ap.parse_args(argv)
    exes = [tuple(e.split("=", 1)) for e in a.exe]
    real = screens.SCENES
    for scene in a.scenes:
        if scene.startswith("el_"):
            edge_line_shots.ensure_world(scene)
    with tempfile.TemporaryDirectory() as tmp:
        for size in a.sizes.split(","):
            for scene in a.scenes:
                rows = {n: [] for n, _ in exes}
                for rnd in range(a.rounds):
                    for name, exe in (exes if rnd % 2 == 0 else exes[::-1]):
                        log = Path(tmp) / f"{scene}_{name}.frames"
                        if log.exists():
                            log.unlink()
                        sc = scene_copy(scene, size, name, tmp, str(log).replace("\\", "/"))
                        screens.SCENES = Path(tmp) / size
                        src, dst = screens.GOLD / scene, screens.GOLD / sc
                        if not dst.exists():
                            shutil.copytree(src, dst)
                        screens.render_rust(sc, Path(exe))
                        screens.SCENES = real
                        rows[name].append(cfb.parse(log))
                        print(f"  {scene} {size} round {rnd + 1} {name}: gpu {rows[name][-1].get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                print(f"\n{scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes now: {base.other_clients()})")
                for name, _ in exes:
                    print(f"{name:10} gpu {statistics.median(r.get('#gpu_us', 0.0) for r in rows[name]) / 1000:7.3f} ms")
                print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
