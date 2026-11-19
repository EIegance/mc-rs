"""The A/B bench of `emu_thread` (EP2, docs/decisions/pending/ep-entity-path.md): the Vulkan renderer with the GL emulator's work on the main
thread (`off`) and on a worker thread (`on`), and GL for reference, on scenes drawn for many frames, medians of interleaved rounds (the PC is
shared: only medians of alternating runs mean anything).

    python -I tools/scripts/emu_thread_bench.py [--exe EXE] [--rounds 5] [--variants gl,off,on] [--define NAME=KEY=V,...] [SCENE...]
        (default scenes: occl_open n1_mobs occl_chests alloc_f3 inv_creative_tab)

Each run is `n1_bench.one` (`screens.render_rust` with `MC_FRAME_LOG`); the order of the variants rotates from round to round. Per variant: the
median over the rounds of the main thread's CPU ms per frame (`cpu_total`: thread cycles, so a wait for the worker that sleeps is not in it;
the GL thread spins at a sync point, so it is), the emulator worker's busy ms per frame (`#emu_worker_us`), the main thread's waits for it
(`#emu_wait_us`), the sync points per frame, and `main + worker` (the CPU both threads spend). The frame limiter (120 fps) holds the wall time,
so the frame rate is the bench path's (`perf_ab.py`), not this.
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
    "gl": {"MC_GFX_RENDERER": "gl"},
    "off": {"MC_GFX_RENDERER": "vulkan", "MC_EMU_THREAD": "0"},
    "on": {"MC_GFX_RENDERER": "vulkan", "MC_EMU_THREAD": "1"},
}


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["occl_open", "n1_mobs", "occl_chests", "alloc_f3", "inv_creative_tab"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--variants", default="gl,off,on")
    ap.add_argument("--define", action="append", default=[], help="NAME=KEY=V,KEY=V: one more variant (Vulkan with these variables), e.g. a knob of the queue")
    a = ap.parse_args(argv)
    for d in a.define:
        name, spec = d.split("=", 1)
        ALL[name] = {"MC_GFX_RENDERER": "vulkan", **dict(kv.split("=", 1) for kv in spec.split(",") if kv)}
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    names = a.variants.split(",")
    for scene in a.scenes:
        rows = {n: [] for n in names}
        for rnd in range(a.rounds):
            order = names[rnd % len(names):] + names[:rnd % len(names)]
            for name in order:
                spans, _ = n1_bench.one(scene, exe, name, ALL[name], False)
                rows[name].append(spans)
                print(f"  {scene} round {rnd + 1} {name}: cpu {spans.get('cpu_total', 0):.3f} ms, worker {spans.get('#emu_worker_us', 0) / 1000:.3f} ms", flush=True)
        print(f"\n{scene}: medians of {a.rounds} interleaved rounds")
        print(f"{'variant':8} {'main cpu ms':>11} {'worker ms':>9} {'main+worker':>11} {'wait ms':>8} {'syncs':>6} {'wall ms':>8} {'gpu ms':>7}")
        for name in names:
            med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
            both = statistics.median(r.get("cpu_total", 0.0) + r.get("#emu_worker_us", 0.0) / 1000 for r in rows[name])
            print(f"{name:8} {med('cpu_total'):11.3f} {med('#emu_worker_us') / 1000:9.3f} {both:11.3f} {med('#emu_wait_us') / 1000:8.3f} {med('#emu_syncs'):6.0f} "
                  f"{med('(wall per frame)'):8.3f} {med('#gpu_us') / 1000:7.3f}")
        print(flush=True)
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
