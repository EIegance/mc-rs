"""The A/B bench of the merged draws (slices N2 / N5, docs/CLIENT_PERF_VULKAN.md 6.1a): the Vulkan renderer with the native 2D and sky paths off
and on, and GL for reference, on scenes drawn for many frames, medians of interleaved rounds (the PC is shared: only medians of alternating runs
mean anything).

    python -I tools/scripts/n2_bench.py [--exe EXE] [--rounds 5] [--profile] [--variants gl,emu,gui,sky,nat] [SCENE...]
        (default scenes: alloc_f3 inv_creative_tab occl_chests occl_open explore)

Variants: `gl` (renderer=gl), `emu` (gui_path=emulated, sky_path=emulated), `gui` (gui native, sky emulated), `sky` (gui emulated, sky native),
`nat` (both native, the default). Each run is `n1_bench.one` (`screens.render_rust` with `MC_FRAME_LOG`: the main thread's CPU time per frame,
the wall time, the GPU timer); the order of the variants rotates from round to round. Per variant: the median over the rounds of the CPU ms per
frame, the `l_clouds` and `gui` spans, GPU ms. `--profile`: one more run per Vulkan variant with `MC_EMU_PROFILE=100`, its last report printed.
"""
import argparse
import os
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import n1_bench  # noqa: E402
import setup_reference as s  # noqa: E402

ALL = {
    "gl": {"MC_GFX_RENDERER": "gl", "MC_GFX_GUI_PATH": "native", "MC_GFX_SKY_PATH": "native"},
    "emu": {"MC_GFX_RENDERER": "vulkan", "MC_GFX_GUI_PATH": "emulated", "MC_GFX_SKY_PATH": "emulated"},
    "gui": {"MC_GFX_RENDERER": "vulkan", "MC_GFX_GUI_PATH": "native", "MC_GFX_SKY_PATH": "emulated"},
    "sky": {"MC_GFX_RENDERER": "vulkan", "MC_GFX_GUI_PATH": "emulated", "MC_GFX_SKY_PATH": "native"},
    "nat": {"MC_GFX_RENDERER": "vulkan", "MC_GFX_GUI_PATH": "native", "MC_GFX_SKY_PATH": "native"},
}


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["alloc_f3", "inv_creative_tab", "occl_chests", "occl_open", "explore"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--profile", action="store_true")
    ap.add_argument("--variants", default="gl,emu,gui,sky,nat")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    variants = [(v, ALL[v]) for v in a.variants.split(",")]
    saved = {k: os.environ.pop(k, None) for k in ("MC_GFX_GUI_PATH", "MC_GFX_SKY_PATH")}
    for scene in a.scenes:
        rows = {n: [] for n, _ in variants}
        for rnd in range(a.rounds):
            k = rnd % len(variants)
            for name, env in variants[k:] + variants[:k]:
                spans, _ = n1_bench.one(scene, exe, name, env, False)
                rows[name].append(spans)
                print(f"  {scene} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, cpu {spans.get('cpu_total', 0):.3f} ms", flush=True)
        print(f"\n{scene}: medians of {a.rounds} interleaved rounds")
        print(f"{'variant':8} {'cpu ms':>8} {'cpu-bound fps':>13} {'l_clouds':>9} {'l_sky':>7} {'gui ms':>7} {'gpu ms':>7}")
        for name, _ in variants:
            med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
            cpu = med("cpu_total")
            print(f"{name:8} {cpu:8.3f} {1000 / cpu if cpu else 0:13.0f} {med('l_clouds'):9.3f} {med('l_sky'):7.3f} {med('gui'):7.3f} {med('#gpu_us') / 1000:7.3f}", flush=True)
        if a.profile:
            for name, env in variants:
                if name == "gl":
                    continue
                _, text = n1_bench.one(scene, exe, name, env, True)
                lines = [l for l in text.splitlines() if "[emu-profile]" in l]
                last = max((i for i, l in enumerate(lines) if "ms/frame in the emulator" in l), default=None)
                print(f"\n{scene} {name} MC_EMU_PROFILE:")
                if last is not None:
                    print("\n".join(l for l in lines[last:last + 16] if "BlendKey" not in l and "cull " not in l and "flags 0x" not in l))
        print(flush=True)
    for k, v in saved.items():
        if v is not None:
            os.environ[k] = v
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
