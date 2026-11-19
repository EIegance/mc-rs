"""GP-3 C8's bench: the plain mobs' commands made by worker threads (`MC_ENTITY_PAR=1`, `entity_parallel`) against the frame's thread making them all (`0`), Vulkan.

    python -I tools/scripts/entity_par_bench.py [--exe EXE] [--rounds 5] [--sizes 1280x720] [--profile] [--ab KEY] [--par 0|1] [SCENE...]
        (default scenes: par_mobs_50 par_mobs_150 par_mobs_400: that many mobs in the open, all in view)

`--ab KEY` (E2): the two variants are an environment variable KEY (`MC_EMU_GPU_POSE`) at 0 and at 1 instead of `MC_ENTITY_PAR`; `--par` then fixes
`MC_ENTITY_PAR` for both (0: the frame's thread makes the commands, the <= 8-core case). The table adds `#gp_ent` and `#gp_pose` (the GPU time of the entity
batches and of the pose pass, ms; read back a few frames late: compare averages).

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

VARIANTS = [("serial", "0"), ("parallel", "1")]
AB_KEY = None
PAR = "0"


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


def one(scene, exe, flag, profile):
    log = screens.RUN / scene / "parbench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_ENTITY_PAR": flag, "MC_ENTITY_PAR_MIN": "6", "MC_FRAME_LOG": str(log), "MC_GPU_TIMER": "1",
           "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1"}
    if AB_KEY:
        env["MC_ENTITY_PAR"] = PAR
        env[AB_KEY] = flag
    if profile:
        env["MC_EMU_PROFILE"] = "100"
    saved = {k: os.environ.get(k) for k in [*env, "MC_EMU_PROFILE"]}
    os.environ.pop("MC_EMU_PROFILE", None)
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
    ap.add_argument("scenes", nargs="*", default=["par_mobs_50", "par_mobs_150", "par_mobs_400"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--sizes", default="1280x720")
    ap.add_argument("--profile", action="store_true")
    ap.add_argument("--ab", default=None, help="an environment variable whose 0 / 1 are the two variants (MC_EMU_GPU_POSE)")
    ap.add_argument("--par", default="0", help="with --ab: MC_ENTITY_PAR for both variants")
    a = ap.parse_args(argv)
    global VARIANTS, AB_KEY, PAR
    if a.ab:
        AB_KEY, PAR = a.ab, a.par
        VARIANTS = [("off", "0"), ("on", "1")]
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
                print(f"{'variant':9} {'wall ms':>8} {'cpu ms':>8} {'entities ms':>11} {'rthread ms':>10} {'rt cpu ms':>9} {'gpu ms':>7} {'gp_ent':>7} {'gp_pose':>7} {'drawn':>6} {'jobs':>6} {'used':>6}")
                for name, _ in VARIANTS:
                    med = lambda key: statistics.median(r.get(key, 0.0) for r in rows[name])  # noqa: E731
                    print(f"{name:9} {med('(wall per frame)'):8.3f} {med('cpu_total'):8.3f} {med('entities'):11.3f} {med('#emu_worker_us') / 1000:10.3f} {med('emu_worker_cpu'):9.3f} {med('#gpu_us') / 1000:7.3f} {med('#gp_ent') / 1000:7.3f} {med('#gp_pose') / 1000:7.3f} {med('#occ_tested'):6.0f} {med('#par_jobs'):6.0f} {med('#par_used'):6.0f}")
                if a.profile:
                    for name, flag in VARIANTS:
                        _, text = one(scene, exe, flag, True)
                        lines = [l for l in text.splitlines() if "[emu-profile]" in l]
                        last = max((i for i, l in enumerate(lines) if "ms/frame in the emulator" in l), default=None)
                        print(f"\n{scene} {size} {name} MC_EMU_PROFILE:")
                        if last is not None:
                            print("\n".join(lines[last:last + 20]))
                print()
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
