"""The live repro of the native Vulkan terrain's distant garbage (P8-4; `docs/decisions/pending/p8-4-5.md`).

    python -I tools/scripts/check_vk_terrain_live.py --exe EXE --label before|after [--render-distance 24] [--speed 1.5] [--fly 900]
        [--check 1] [--gpu-cull off|on] [--no-validation] [--shots 6] [--timeout 1500]

Runs the Rust client (`--features vulkan`, the player build's features) on a copy of the bench world (`perf_bench.py gen`, `run/perf` seed 4242),
renderer Vulkan at the given render distance, through the integrated server, on the PC's GPU. The scripted path (`bench.rs`, `MC_BENCH_SPEC`, with
`back=1`): stand while the terrain fills, then fly out at `--speed` blocks per tick for half of `--fly` ticks and back along the same line, so the
window loads columns ahead and unloads the ones behind twice, at render distance 24 / 32 with regions coming and going and arenas growing under
the uploads. The game runs with

  MC_VK_TERRAIN_CHECK=N          the terrain self-check (`terrain/check.rs`): every Nth frame the arenas are copied back after the uploads and every
                                 live range is compared with the mesh it was uploaded for; violations go to the log as `[terrain-check] ...`
  MC_VK_VALIDATION=1 + VK_LAYER_PATH + VK_LAYER_ENABLES   the Khronos validation layer with synchronization validation (`SYNC-HAZARD-...`)
  MC_SHOT_AGES                   screenshots at ticks of the way back (`shot-<tick>.png`), kept in the output folder

and the verdict is the count of `[terrain-check]` lines (the self-check) and of validation errors: `P8-4 LIVE OK` when both are 0 (exit 0), else
`P8-4 LIVE FAILED` (exit 1). The log, the options and the screenshots go to `docs/reports/vk-choices/p8-4/<label>/`.

The validation layer is the PC's conda copy (`U:/mcwt/n1-vklayer/x/Library/bin`, see the vk5 note) unless `VK_LAYER_PATH` is set.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

OUT = s.ROOT / "docs" / "reports" / "vk-choices" / "p8-4"
LAYER = Path("U:/mcwt/n1-vklayer/x/Library/bin")
SYNC = "VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT"
SETTLE = 40  # the ticks bench.rs counts before the path's tick 0


def spec_text(a):
    lines = {
        "seed": a.seed, "save": "bench", "view": a.render_distance or 10, "x": a.x, "y": a.y, "z": a.z, "warm": a.warm, "spin": 0, "fly": a.fly,
        "speed": a.speed, "flyyaw": -90, "back": 1, "width": a.width, "height": a.height, "mode": "bench",
    }
    return "".join(f"{k}={v}\n" for k, v in lines.items())


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--label", required=True)
    ap.add_argument("--seed", type=int, default=4242)
    ap.add_argument("--render-distance", type=int, default=24, help="chunks (the `render_distance` key); 0: no key, the preset of options.txt (Far, 16)")
    ap.add_argument("--speed", type=float, default=1.5, help="blocks per tick (20 ticks a second)")
    ap.add_argument("--fly", type=int, default=900, help="ticks of flight: half out, half back")
    ap.add_argument("--warm", type=int, default=600)
    ap.add_argument("--x", type=float, default=0.5)
    ap.add_argument("--y", type=float, default=100.0)
    ap.add_argument("--z", type=float, default=0.5)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--check", type=int, default=1, help="MC_VK_TERRAIN_CHECK: every Nth frame (0: off)")
    ap.add_argument("--gpu-cull", choices=["off", "on"], default="off")
    ap.add_argument("--renderer", choices=["vulkan", "gl"], default="vulkan", help="gl: the OpenGL renderer on the same path (no check, no validation; render distance up to 16)")
    ap.add_argument("--no-validation", action="store_true")
    ap.add_argument("--shots", type=int, default=6, help="screenshots on the way back")
    ap.add_argument("--timeout", type=int, default=1500)
    ap.add_argument("--env", action="append", default=[], help="KEY=VALUE for the client")
    a = ap.parse_args()

    if not pb.world_dir(a.seed).exists():
        raise SystemExit(f"no bench world {pb.world_dir(a.seed)}: run `perf_bench.py gen` first")
    out = OUT / a.label
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    game = pb.WORK / f"game-p8-{a.label}"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    shutil.copytree(pb.world_dir(a.seed), game / "saves" / "bench")
    (game / "rust-graphics.txt").write_text(
        f"renderer={a.renderer}\n" + (f"render_distance={a.render_distance}\n" if a.render_distance else "") + f"gpu_culling={a.gpu_cull}\nclient_relight=off\nterrain_path=native\n",
        encoding="utf-8")
    spec = pb.WORK / f"spec-p8-{a.label}.txt"
    spec.write_text(spec_text(a))
    # the way back: shots at ticks of the second half of the flight (game ticks: SETTLE + warm + fly / 2 + ...)
    shots = []
    if a.shots > 0:
        first = SETTLE + a.warm + a.fly // 2 + 10
        step = max(1, (a.fly // 2 - 20) // a.shots)
        shots = [(first + i * step, out / f"shot-{first + i * step}.png") for i in range(a.shots)]
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.render_distance or 15)),
               MC_VK_TERRAIN_CHECK=str(a.check), **dict(kv.split("=", 1) for kv in a.env))
    if a.check <= 0 or a.renderer == "gl":
        env.pop("MC_VK_TERRAIN_CHECK")
    if not a.no_validation and a.renderer == "vulkan":
        env.setdefault("VK_LAYER_PATH", str(LAYER))
        env["MC_VK_VALIDATION"] = "1"
        env["VK_LAYER_ENABLES"] = SYNC
    if shots:
        env["MC_SHOT_AGES"] = ",".join(f"{t}:{p}" for t, p in shots)
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "bench"),
           "--graphics", str(game / "rust-graphics.txt"), "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    log = out / "client.log"
    t0 = time.time()
    proc = None
    try:
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
    text = log.read_text(encoding="utf-8", errors="replace")
    violations = [l for l in text.splitlines() if l.startswith("[terrain-check]") and "] on:" not in l]
    val = re.findall(r"\[render-vk\] validation: (\d+) errors?, (\d+) warnings?", text)
    hazards = len(re.findall(r"hazard detected", text))
    made = sorted(p.name for _, p in shots if p.exists())
    (out / "summary.txt").write_text(
        f"label {a.label}\nexe {a.exe}\nrender_distance {a.render_distance} speed {a.speed} fly {a.fly} gpu_cull {a.gpu_cull} check {a.check}\n"
        f"run {time.time() - t0:.0f} s\nterrain-check violations {len(violations)}\nvalidation {val[-1] if val else 'n/a'} sync hazards {hazards}\n"
        f"shots {made}\n" + "".join(l + "\n" for l in violations[:20]), encoding="utf-8")
    print((out / "summary.txt").read_text(encoding="utf-8"))
    ran = "[bench]" in text and (a.check <= 0 or a.renderer == "gl" or any("[terrain-check] on:" in l for l in text.splitlines()))
    errors = int(val[-1][0]) if val else 0
    if not ran:
        print("P8-4 LIVE FAILED (the run did not start the path or the check)\n" + text[-1500:])
        return 1
    if violations or errors or hazards:
        print(f"P8-4 LIVE FAILED ({len(violations)} terrain-check lines, {errors} validation errors, {hazards} sync hazards)")
        return 1
    print("P8-4 LIVE OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
