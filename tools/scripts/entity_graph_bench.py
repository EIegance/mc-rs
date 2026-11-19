"""SOD-9's bench: entities and chests in sections the section graph did not reach drawn dry (`entity_graph_cull=on`) against C1's rule alone (`off`), Vulkan.

    python -I tools/scripts/entity_graph_bench.py [--exe EXE] [--rounds 5] [--sizes 1280x720,3840x2160] [--occlusion on|off] [SCENE...]
        (default scenes: occl_caves occl_zoo2 sod9_village)

Each run is `screens.render_rust` of the scene (a copy of its file with the size set, drawn offscreen with `MC_SCENE_FBO=1`; the world is the scene's
golden one) with `MC_FRAME_LOG`, `MC_GPU_TIMER=1` and the frame limiter off. The two variants alternate inside every round; the table gives the median
over the rounds of the per-frame medians: wall ms, the main thread's CPU ms, the emulator's render thread ms (`#emu_worker_us`: busy plus waits; `emu_worker_cpu`: its CPU time) and the GPU ms
(`#gpu_us`, the whole frame). `--profile` adds one run per variant with `MC_EMU_PROFILE=100` and prints draws per frame and indirect calls per frame.
The PC is shared (the user's game, other agents' clients): a line says how many other `mc-client` processes ran at the start of every round; mark such
rounds noisy.
"""
import argparse
import os
import re
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

VARIANTS = [("c1 only", "off"), ("graph", "on")]
OCCLUSION = "on"


def other_clients():
    """How many `mc-client` processes are running now (the bench's own run has not started)."""
    if os.name != "nt":
        return 0
    out = subprocess.run(["tasklist", "/FI", "IMAGENAME eq mc-client.exe", "/NH"], capture_output=True, text=True).stdout
    return sum(1 for l in out.splitlines() if l.lower().startswith("mc-client"))


def parse_log(path):
    """{column: median} over the rendered frames after the first third of the run, from the per-frame rows of a frame log: the spans in ms, the `#`
    counters as they are, `(wall per frame)` the frame's wall time. A run also has frames with no world to draw (loading, waiting: about 0.1 ms
    long), so only the frames whose `cpu_total` reaches half the run's 90th percentile count."""
    names, rows = None, []
    for l in Path(path).read_text(encoding="utf-8").splitlines():
        if l.startswith("names "):
            names = ["(wall per frame)"] + l[len("names "):].split()
        elif names and l[:1].isdigit():
            rows.append([float(v) for v in l.split()[1:]])
    out = {}
    if names:
        steady = rows[len(rows) // 3:]
        k = names.index("cpu_total")
        p90 = sorted(r[k] for r in steady)[int(len(steady) * 0.9)] if steady else 0.0
        steady = [r for r in steady if r[k] >= p90 * 0.5] or steady
        for k, n in enumerate(names):
            vals = [r[k] for r in steady if len(r) > k]
            if vals:
                out[n] = statistics.median(vals)
    return out


def one(scene, exe, indirect, profile):
    log = screens.RUN / scene / "entgraphbench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_GFX_ENTITY_GRAPH_CULL": indirect, "MC_GFX_SECTION_GRAPH": "on", "MC_OCCLUSION_CULLING": OCCLUSION, "MC_FRAME_LOG": str(log), "MC_GPU_TIMER": "1",
           "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1"}
    if profile:
        env["MC_EMU_PROFILE"] = "100"
    saved = {k: os.environ.get(k) for k in [*env, "MC_EMU_PROFILE", "MC_EMU_DRY_SINK"]}
    os.environ.pop("MC_EMU_PROFILE", None)
    os.environ.pop("MC_EMU_DRY_SINK", None)
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ.update(env)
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


def sized_scenes(sizes, scenes, tmp):
    """Copies of the scenes' files with the size set: tmp/<WxH>/<scene>.txt."""
    for size in sizes:
        w, h = size.split("x")
        d = Path(tmp) / size
        d.mkdir(parents=True, exist_ok=True)
        for sc in scenes:
            lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{sc}.txt").read_text(encoding="utf-8").splitlines() if not re.match(r"\s*(width|height)\s*=", l)]
            (d / f"{sc}.txt").write_text("\n".join([*lines, f"width={w}", f"height={h}"]) + "\n", encoding="utf-8")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", default=["occl_caves", "occl_zoo2", "sod9_village"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1280x720")
    ap.add_argument("--profile", action="store_true")
    ap.add_argument("--occlusion", choices=["on", "off"], default="on", help="occlusion_culling (C1) for both variants")
    a = ap.parse_args(argv)
    global OCCLUSION
    OCCLUSION = a.occlusion
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    sizes = a.sizes.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        sized_scenes(sizes, a.scenes, tmp)
        for size in sizes:
            screens.SCENES = Path(tmp) / size
            for scene in a.scenes:
                rows = {n: [] for n, _ in VARIANTS}
                noisy = []
                for rnd in range(a.rounds):
                    noisy.append(other_clients())
                    for name, flag in VARIANTS:
                        spans, _ = one(scene, exe, flag, False)
                        rows[name].append(spans)
                        print(f"  {scene} {size} round {rnd + 1} {name}: wall {spans.get('(wall per frame)', 0):.3f} ms, gpu {spans.get('#gpu_us', 0) / 1000:.3f} ms", flush=True)
                print(f"\n{scene} {size}: medians of {a.rounds} interleaved rounds (other mc-client processes at the start of each round: {noisy})")
                print(f"{'variant':9} {'wall ms':>8} {'cpu ms':>8} {'entities ms':>11} {'rthread ms':>10} {'rt cpu ms':>9} {'gpu ms':>7}")
                for name, _ in VARIANTS:
                    med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                    print(f"{name:9} {med('(wall per frame)'):8.3f} {med('cpu_total'):8.3f} {med('entities'):11.3f} {med('#emu_worker_us') / 1000:10.3f} {med('emu_worker_cpu'):9.3f} {med('#gpu_us') / 1000:7.3f}")
                if a.profile:
                    for name, flag in VARIANTS:
                        _, text = one(scene, exe, flag, True)
                        lines = [l for l in text.splitlines() if "[emu-profile]" in l]
                        last = max((i for i, l in enumerate(lines) if "ms/frame in the emulator" in l), default=None)
                        print(f"\n{scene} {size} {name} MC_EMU_PROFILE:")
                        if last is not None:
                            print("\n".join(lines[last:last + 12]))
                print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
