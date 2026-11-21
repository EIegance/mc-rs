"""clivil_ab.py - CLIENT-VILLAGE-CPU's A/B: one client exe, the town scene (clivil_gen_scene.py) at a render distance, MC_CP3_OFF on (A) / off (B), interleaved.

    python -I tools/scripts/clivil_ab.py --exe EXE [--rounds 3] [--rd 16,32] [--scenes clivil_town,sod9_village] [--off name,name] [--n 120] [--size 1920x1080]
    python -I tools/scripts/clivil_ab.py --exe EXE --profile [--rd 16]      # one run, every frame-log column of the scene's steady frames

A = MC_CP3_OFF=<--off> (the savings put back), B = nothing; the same exe. Each run is `screens.render_rust` of the scene (the frame log, GPU timer, the frame limiter off, the
scene drawn offscreen with MC_SCENE_FBO=1). Per run: the median over its steady frames of the main thread's ms (`cpu_total`), the wall ms per frame, p99 of both, the
render thread's work (`#emu_worker_us`) and GPU ms, plus the spans named by --show. Needs the golden world of sod9_village / sg_village.
"""
import argparse
import json
import os
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import clivil_gen_scene as gen  # noqa: E402
import screens  # noqa: E402

SHOW = ("entities", "ent_wet", "ent_dry", "ent_skip", "particles", "w_blockent", "terrain", "world", "ticks", "gui")


def other_clients():
    if os.name != "nt":
        return 0
    out = subprocess.run(["tasklist", "/FI", "IMAGENAME eq mc-client.exe", "/NH"], capture_output=True, text=True).stdout
    return sum(1 for l in out.splitlines() if l.lower().startswith("mc-client"))


def read_rows(path):
    names, rows = None, []
    for l in Path(path).read_text(encoding="utf-8").splitlines():
        if l.startswith("names "):
            names = ["(wall per frame)"] + l[len("names "):].split()
        elif names and l[:1].isdigit():
            rows.append([float(v) for v in l.split()[1:]])
    return names, rows


def quant(v, f):
    v = sorted(v)
    return v[min(len(v) - 1, int(len(v) * f))] if v else 0.0


def stats(path):
    """Steady frames (after the first third of the run, `cpu_total` at least half the 90th percentile): medians, p99 and the span medians."""
    names, rows = read_rows(path)
    if not names:
        return {}
    steady = rows[len(rows) // 3:]
    k = names.index("cpu_total")
    p90 = quant([r[k] for r in steady], 0.9)
    steady = [r for r in steady if r[k] >= p90 * 0.5] or steady
    col = lambda n: [r[names.index(n)] for r in steady if len(r) > names.index(n)]  # noqa: E731
    out = {"frames": len(steady), "main_ms": statistics.median(col("cpu_total")), "main_p99": quant(col("cpu_total"), 0.99),
           "wall_ms": statistics.median(col("(wall per frame)")), "wall_p99": quant(col("(wall per frame)"), 0.99)}
    for n in names:
        if n in ("cpu_total", "(wall per frame)") or not col(n):
            continue
        out["m_" + n] = statistics.median(col(n))
    out["rt_ms"] = out.get("m_#emu_worker_us", 0) / 1000
    out["gpu_ms"] = out.get("m_#gpu_us", 0) / 1000
    return out


def one(scene, exe, off, rd, tag):
    log = screens.RUN / scene / "clivil.frames"
    log.unlink(missing_ok=True)
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_FRAME_LOG": str(log), "MC_GPU_TIMER": "1", "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1",
           "MC_GFX_RENDER_DISTANCE": str(rd), "MC_NO_FOCUS": "1"}
    saved = {k: os.environ.get(k) for k in [*env, "MC_CP3_OFF", "MC_EMU_PROFILE"]}
    os.environ.pop("MC_CP3_OFF", None)
    os.environ.pop("MC_EMU_PROFILE", None)
    os.environ.update(env)
    if off:
        os.environ["MC_CP3_OFF"] = off
    try:
        screens.render_rust(scene, exe)
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    png = screens.RUN / scene / "rust.png"
    if tag and png.exists():
        Path(tag).parent.mkdir(parents=True, exist_ok=True)
        Path(tag).write_bytes(png.read_bytes())
    return stats(log)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True, type=Path)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--rd", default="16,32")
    ap.add_argument("--scenes", default="clivil_town")
    ap.add_argument("--off", default="")
    ap.add_argument("--n", type=int, default=120)
    ap.add_argument("--mode", default="mixed")
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--profile", action="store_true")
    ap.add_argument("--shots", type=Path)
    ap.add_argument("--out", type=Path)
    a = ap.parse_args()
    w, h = a.size.split("x")
    scenes = a.scenes.split(",")
    result = {}
    with tempfile.TemporaryDirectory() as tmp:
        for sc in scenes:
            if sc == "clivil_town":
                text = gen.build(a.n, (w, h), a.mode)
            else:
                src = (gen.ROOT / "tools" / "screens" / "scenes" / f"{sc}.txt").read_text(encoding="utf-8").splitlines()
                import re
                text = "\n".join([l for l in src if not re.match(r"\s*(width|height)\s*=", l)] + [f"width={w}", f"height={h}"]) + "\n"
            (Path(tmp) / f"{sc}.txt").write_text(text, encoding="utf-8")
        screens.SCENES = Path(tmp)
        for sc in scenes:
            for rd in a.rd.split(","):
                key = f"{sc}@rd{rd}"
                rows = {"A": [], "B": []}
                noisy = []
                for rnd in range(a.rounds):
                    noisy.append(other_clients())
                    for side in ("A", "B"):
                        if a.profile and side == "A":
                            continue
                        shot = a.shots / f"{side}-{sc}-rd{rd}.png" if a.shots and rnd == 0 else None
                        st = one(sc, a.exe, a.off if side == "A" else "", rd, shot)
                        rows[side].append(st)
                        print(f"  {key} round {rnd + 1} {side}: main {st.get('main_ms', 0):.3f} p99 {st.get('main_p99', 0):.2f} wall {st.get('wall_ms', 0):.3f} p99 {st.get('wall_p99', 0):.2f} "
                              f"rt {st.get('rt_ms', 0):.3f} gpu {st.get('gpu_ms', 0):.3f} frames {st.get('frames', 0)}", flush=True)
                result[key] = rows
                if a.out:
                    a.out.write_text(json.dumps(result, indent=1), encoding="utf-8")
                print(f"\n{key}: medians over {a.rounds} rounds (other mc-client processes at each round's start: {noisy})")
                keys = ["main_ms", "main_p99", "wall_ms", "wall_p99", "rt_ms", "gpu_ms"] + ["m_" + s for s in SHOW]
                for n in keys:
                    cells = []
                    for side in ("A", "B"):
                        v = [r[n] for r in rows[side] if n in r]
                        cells.append(f"{side} {statistics.median(v):8.3f}" if v else f"{side}      n/a")
                    print(f"  {n:14} " + "   ".join(cells))
                if a.profile:
                    st = rows["B"][-1]
                    for n, v in sorted(((n[2:], v) for n, v in st.items() if n.startswith("m_")), key=lambda t: -abs(t[1]))[:70]:
                        print(f"    {n:22} {v:10.3f}")
                print()


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
