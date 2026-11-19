"""The entity bench of slice N1c: GL vs the N1b build vs this build on the baseline tier vs this build on the modern tier (bindless textures; one
direct draw per run of one mesh, or with `MC_EMU_ENTITY_INDIRECT=1` one indirect call per batch), on a scene drawn for many frames, medians of interleaved rounds (this machine is shared: only medians of alternating
runs mean anything).

    python -I tools/scripts/n1c_bench.py --ref-exe EXE [--exe EXE] [--rounds 5] [--profile] [SCENE...]     (default scenes: n1_zoo2 n1_mobs occl_zoo2)

Runs go through `n1_bench.one` (`screens.render_rust` of the scene with `MC_FRAME_LOG`, the main thread's CPU time per frame, and the GPU timer).
Variants: `gl` (this build), `n1b` (`--ref-exe`, renderer=vulkan), `base` (this build, `vk_tier=baseline`), `modern` (`vk_tier=modern`), `indirect`
(`modern` with the indirect call).
Per variant the median over the rounds of: frames per second, CPU ms per frame, the entity spans (`entities` + `block_entities`), GPU ms.
With `--profile` one more Vulkan run per variant has `MC_EMU_PROFILE=100` and the last report's lines are printed.
"""
import argparse
import os
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import n1_bench  # noqa: E402
import setup_reference as s  # noqa: E402

VARIANTS = [("gl", "new", {"MC_GFX_RENDERER": "gl"}),
            ("n1b", "ref", {"MC_GFX_RENDERER": "vulkan"}),
            ("base", "new", {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "baseline"}),
            ("modern", "new", {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern"}),
            ("indirect", "new", {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_EMU_ENTITY_INDIRECT": "1"})]


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["n1_zoo2", "n1_mobs", "occl_zoo2"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--ref-exe", required=True)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--profile", action="store_true")
    a = ap.parse_args(argv)
    exes = {"new": Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client"), "ref": Path(a.ref_exe)}
    saved = os.environ.pop("MC_GFX_VK_TIER", None)
    for scene in a.scenes:
        rows = {n: [] for n, _, _ in VARIANTS}
        for rnd in range(a.rounds):
            # (the order of the variants rotates from round to round: a variant that always ran after the same one would carry its clock / cache state)
            for name, which, env in VARIANTS[rnd % len(VARIANTS):] + VARIANTS[:rnd % len(VARIANTS)]:
                os.environ.pop("MC_GFX_VK_TIER", None)
                os.environ.pop("MC_EMU_ENTITY_INDIRECT", None)
                spans, _ = n1_bench.one(scene, exes[which], name, env, False)
                rows[name].append(spans)
                print(f"  {scene} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, cpu {spans.get('cpu_total', 0):.3f} ms", flush=True)
        print(f"\n{scene}: medians of {a.rounds} interleaved rounds")
        print(f"{'variant':8} {'fps':>6} {'cpu-bound fps':>13} {'wall ms':>8} {'cpu ms':>8} {'entities ms':>11} {'blk ent ms':>10} {'gpu ms':>7}")
        for name, _, _ in VARIANTS:
            med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
            wall = med("(wall per frame)")
            cpu = med("cpu_total")
            print(f"{name:8} {1000 / wall if wall else 0:6.0f} {1000 / cpu if cpu else 0:13.0f} {wall:8.3f} {cpu:8.3f} {med('entities'):11.3f} {med('block_entities'):10.3f} "
                  f"{med('#gpu_us') / 1000:7.3f}")
        if a.profile:
            for name, which, env in VARIANTS[1:]:
                os.environ.pop("MC_GFX_VK_TIER", None)
                _, text = n1_bench.one(scene, exes[which], name, env, True)
                lines = [l for l in text.splitlines() if "[emu-profile]" in l]
                last = max((i for i, l in enumerate(lines) if "ms/frame in the emulator" in l), default=None)
                print(f"\n{scene} {name} MC_EMU_PROFILE:")
                if last is not None:
                    print("\n".join(lines[last:last + 12]))
        print()
    if saved is not None:
        os.environ["MC_GFX_VK_TIER"] = saved
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
