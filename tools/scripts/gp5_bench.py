"""GP-5's bench: what the weather pass costs (rain / snow against clear) and the GP-5 A/B (MC_CP3_OFF=gp5 against on), Vulkan, offscreen scenes.

    python -I tools/scripts/gp5_bench.py [--exe EXE] [--rounds 3] [--rds 12,32] [--mode weather|ab] [--size 1920x1080] [SCENE...]
        (default scenes: rain perf_rain_snow; `weather` mode: rain vs clear on the same camera; `ab` mode: gp5 off vs on, rain AND clear)

Every run is `screens.render_rust` of a scene copy (render distance MC_GFX_RENDER_DISTANCE, a longer wait) with MC_FRAME_LOG, MC_GPU_TIMER, MC_GPU_PASS, the
limiter off and the terrain's GPU culling off. The variants alternate inside every round (the order flips every round). Medians over the rounds of the
per-frame medians: wall ms, main cpu_total, the weather lap (`l_weather`), the render thread (`#emu_worker_us`, `emu_worker_cpu`), the weather GPU
(`#g_l_weather`) and the whole frame's GPU (`#gpu_us`).
"""
import argparse
import os
import re
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dry_sink_bench as base  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

COLS = ["(wall per frame)", "cpu_total", "l_weather", "#emu_worker_us", "emu_worker_cpu", "#g_l_weather", "#gpu_us"]


def scene_text(sc, weather, size, wait):
    w, h = size.split("x")
    lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{sc}.txt").read_text(encoding="utf-8").splitlines()
             if not re.match(r"\s*(width|height|wait)\s*=", l)]
    if weather == "clear":
        lines = [l for l in lines if not l.startswith("env.MC_SCENE_RAIN") and not l.startswith("weather=")] + ["weather=clear"]
    return "\n".join([*lines, f"width={w}", f"height={h}", f"wait={wait}"]) + "\n"


def one(scene, exe, env_extra, rd):
    log = screens.RUN / scene / "gp5bench.frames"
    if log.exists():
        log.unlink()
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_GFX_GPU_CULLING": "off", "MC_FRAME_LOG": str(log), "MC_GPU_TIMER": "1", "MC_GPU_PASS": "1",
           "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1", "MC_GFX_RENDER_DISTANCE": str(rd)}
    env.update(env_extra)
    keys = [*env, "MC_CP3_OFF", "MC_EMU_PROFILE"]
    saved = {k: os.environ.get(k) for k in keys}
    os.environ.pop("MC_CP3_OFF", None)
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
    ap.add_argument("scenes", nargs="*", default=["rain", "perf_rain_snow"])
    ap.add_argument("--exe", default=None)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--rds", default="12,32")
    ap.add_argument("--mode", default="weather")
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--wait", type=int, default=300)
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / "mc-client.exe"
    if a.mode == "weather":
        variants = [("weather", "weather", {}), ("clear", "clear", {})]
    else:
        variants = [("rain-off", "weather", {"MC_CP3_OFF": "gp5"}), ("rain-on", "weather", {}), ("clear-off", "clear", {"MC_CP3_OFF": "gp5"}), ("clear-on", "clear", {})]
    with tempfile.TemporaryDirectory() as tmp:
        for sc in a.scenes:
            for wth in ("weather", "clear"):
                d = Path(tmp) / wth
                d.mkdir(exist_ok=True)
                (d / f"{sc}.txt").write_text(scene_text(sc, wth, a.size, a.wait), encoding="utf-8")
        for sc in a.scenes:
            for rd in [int(x) for x in a.rds.split(",")]:
                rows = {n: [] for n, _, _ in variants}
                noisy = []
                for rnd in range(a.rounds):
                    noisy.append(base.other_clients())
                    for name, wth, env in (variants if rnd % 2 == 0 else variants[::-1]):
                        screens.SCENES = Path(tmp) / wth
                        sp = one(sc, exe, env, rd)
                        rows[name].append(sp)
                        print(f"  {sc} RD{rd} round {rnd + 1} {name}: " + ", ".join(f"{c} {sp.get(c, 0):.3f}" for c in COLS), flush=True)
                print(f"\n{sc} RD{rd} {a.size}: medians of {a.rounds} interleaved rounds (other mc-client at round starts: {noisy}); gpu columns in us")
                print(f"{'variant':10} " + " ".join(f"{c[:14]:>14}" for c in COLS))
                for name, _, _ in variants:
                    print(f"{name:10} " + " ".join(f"{statistics.median(r.get(c, 0.0) for r in rows[name]):14.3f}" for c in COLS))
                print(flush=True)
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()
    sys.exit(main(sys.argv[1:]))
