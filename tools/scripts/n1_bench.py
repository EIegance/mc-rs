"""The entity bench of slice N1: GL vs Vulkan with emulated entity parts vs Vulkan with native (instanced) entity parts, on a scene drawn for
many frames, medians of interleaved rounds (this machine is shared: only medians of alternating runs mean anything).

    python -I tools/scripts/n1_bench.py [--exe EXE] [--rounds 3] [--profile] [SCENE...]       (default scenes: n1_zoo2 n1_mobs)

The game's frame limiter (120 fps) holds every variant, and an unlimited run ends before the scene's world is loaded, so `fps` is alike for all and
the CPU columns are the comparison; `cpu-bound fps` = 1000 / CPU ms per frame is what the main thread could deliver.
Each run is `screens.render_rust` of the scene with `MC_FRAME_LOG` (the main thread's CPU time per frame and the wall time per frame, after the
first five frames), with `MC_GPU_TIMER=1` (the GPU time per frame where the renderer has a timer). Variants: `gl`, `vk-emu` (entity_path=emulated),
`vk-nat` (entity_path=native). Per variant the table gives the median over the rounds of: frames per second (1000 / median wall ms), CPU ms per
frame (median of `cpu_total`), the entity spans (`entities` + `block_entities` CPU ms), GPU ms.
With `--profile` one more Vulkan run per variant has `MC_EMU_PROFILE=100` and the last report's lines are printed (the emulator's ms per
frame and per subsystem, draws and calls); the profile's clock reads make that run slower, so it is not part of the medians.
"""
import argparse
import os
import re
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

VARIANTS = [("gl", {"MC_GFX_RENDERER": "gl"}),
            ("vk-emu", {"MC_GFX_RENDERER": "vulkan", "MC_GFX_ENTITY_PATH": "emulated"}),
            ("vk-nat", {"MC_GFX_RENDERER": "vulkan", "MC_GFX_ENTITY_PATH": "native"})]


def parse_log(path):
    """{span: median ms} and the median wall ms per frame of a frame log."""
    lines = Path(path).read_text(encoding="utf-8").splitlines()
    out = {}
    for l in lines:
        m = re.match(r"(.+?)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)$", l)
        if m:
            out[m.group(1)] = float(m.group(3))
    return out


def one(scene, exe, name, env, profile):
    log = screens.RUN / scene / f"n1bench-{name}.frames"
    if log.exists():
        log.unlink()
    saved = {k: os.environ.get(k) for k in ("MC_GFX_RENDERER", "MC_GFX_ENTITY_PATH", "MC_FRAME_LOG", "MC_GPU_TIMER", "MC_EMU_PROFILE")}
    for k in saved:
        os.environ.pop(k, None)
    os.environ.update(env)
    os.environ["MC_FRAME_LOG"] = str(log)
    os.environ["MC_GPU_TIMER"] = "1"
    if profile:
        os.environ["MC_EMU_PROFILE"] = "100"
    try:
        screens.render_rust(scene, exe)
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    text = (screens.RUN / scene / "rust.log").read_text(encoding="utf-8", errors="replace")
    return parse_log(log), text


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["n1_zoo2", "n1_mobs"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--profile", action="store_true")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    for scene in a.scenes:
        rows = {n: [] for n, _ in VARIANTS}
        for rnd in range(a.rounds):
            for name, env in VARIANTS:
                spans, _ = one(scene, exe, name, env, False)
                rows[name].append(spans)
                print(f"  {scene} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, cpu {spans.get('cpu_total', 0):.3f} ms", flush=True)
        print(f"\n{scene}: medians of {a.rounds} interleaved rounds")
        print(f"{'variant':8} {'fps':>6} {'cpu-bound fps':>13} {'wall ms':>8} {'cpu ms':>8} {'entities ms':>11} {'blk ent ms':>10} {'gpu ms':>7}")
        for name, _ in VARIANTS:
            med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
            wall = med("(wall per frame)")
            cpu = med("cpu_total")
            print(f"{name:8} {1000 / wall if wall else 0:6.0f} {1000 / cpu if cpu else 0:13.0f} {wall:8.3f} {cpu:8.3f} {med('entities'):11.3f} {med('block_entities'):10.3f} "
                  f"{med('#gpu_us') / 1000:7.3f}")
        if a.profile:
            for name, env in VARIANTS[1:]:
                _, text = one(scene, exe, name, env, True)
                lines = [l for l in text.splitlines() if "[emu-profile]" in l]
                last = max((i for i, l in enumerate(lines) if "ms/frame in the emulator" in l), default=None)
                print(f"\n{scene} {name} MC_EMU_PROFILE:")
                if last is not None:
                    print("\n".join(lines[last:last + 12]))
        print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
