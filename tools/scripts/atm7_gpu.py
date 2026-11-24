"""GPU milliseconds of the ATM-7 light shafts, A/B interleaved on the bench world (the rig of `gpu_gate.py`, the bench world of `chunk_insert_bench.py gen`).

    python -I tools/scripts/atm7_gpu.py --exe EXE [--view 16] [--size 1920x1080] [--rounds 3] [--warm 900] [--tail 400]

Three arms, one client run each per round (interleaved: round, arm), all the same mode (Vulkan, modern tier, no anti-aliasing, render scale 100, the bench world's day
pinned to sunrise, clear weather, the camera standing still):
  off          light_shafts=off, looking east into the sun (the shafts are never recorded: the plain frame)
  on-sun       light_shafts=on, looking east into the sun (the world target, the blur at quarter resolution, the composite, the copy to the frame)
  on-away      light_shafts=on, looking west with the sun behind the camera (the world target and the copy only; no shaft pass)
Per arm: the median and p99 of `#gpu_us` (the whole frame's GPU time) over the window. Runs go through `bgproc` (the gate: below normal, background window, one session).
"""
import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
WORK = Path(os.environ.get("MC_SEAM_DIR", "U:/mcwt/agent-a75ff05a546223829-bench"))
os.environ.setdefault("MC_CI_DIR", str(WORK))
import chunk_insert_bench as cb  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

ARMS = [("off", "off", 270), ("on-sun", "on", 270), ("on-away", "on", 90)]
# the world's day time: 23700 is the sun ~8 degrees above the eastern horizon (`SkyEnv::time_of_day`)
DAYTIME = 23700


def one(a, label, shafts, yaw, rnd):
    import lod_seam_shots as ss  # the fresh world of every run

    g = WORK / f"game-atm7-{label}"
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    gfx = {"renderer": "vulkan", "render_distance": str(a.view), "lod_distance": str(min(256, a.view + 24)), "client_relight": "off", "terrain_path": "native", "light_shafts": shafts}
    (g / "rust-graphics.txt").write_text("".join(f"{k}={v}\n" for k, v in gfx.items()), encoding="utf-8")
    x, z = cb.spawn()
    spec = WORK / f"spec-atm7-{label}.txt"
    spec.write_text(f"x={x}\ny=80\nz={z}\nwarm={a.warm}\nspin=0\nfly=0\ntail={a.tail}\nyaw={yaw}\npitch=-4\ndaytime={DAYTIME}\nclear=1\n")
    frames = cb.RESULTS / f"atm7-{label}-{rnd}.frames"
    cb.RESULTS.mkdir(parents=True, exist_ok=True)
    frames.unlink(missing_ok=True)
    w, h = a.size
    env = cb.env_for(spec, frames, a.view, [f"MC_INTEGRATED_VIEW={a.view}", "MC_GPU_TIMER=1"])
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    cb.run_client(cmd, env, cb.RESULTS / f"atm7-{label}-{rnd}.log", g, a.timeout)
    if not frames.exists():
        print(f"  {label}: no frame log")
        return None
    rows = [(wall, c) for wall, c in cb.read_frames(frames) if a.warm <= c.get("#bt", 0) <= a.warm + a.tail]
    if len(rows) < 30:
        print(f"  {label}: only {len(rows)} frames in the window")
        return None
    gpu = [c.get("#gpu_us", 0.0) / 1000.0 for _, c in rows]
    return {"frames": len(rows), "gpu_p50": cb.q(gpu, 0.5), "gpu_p99": cb.q(gpu, 0.99), "wall_p50": cb.q([wl for wl, _ in rows], 0.5)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--view", type=int, default=16)
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--warm", type=int, default=900)
    ap.add_argument("--tail", type=int, default=400)
    ap.add_argument("--timeout", type=int, default=900)
    a = ap.parse_args()
    a.size = tuple(int(v) for v in a.size.split("x"))
    head = {"size": f"{a.size[0]}x{a.size[1]}", "view": a.view, "daytime": DAYTIME, "device_env": os.environ.get("MC_VK_DEVICE", "(default)"), "other_clients_at_start": cb.clients_running()}
    print("atm7 gpu:", json.dumps(head))
    out = {}
    for rnd in range(a.rounds):
        for label, shafts, yaw in ARMS:
            cb.wait_idle(120)
            r = one(a, label, shafts, yaw, rnd)
            if r:
                out.setdefault(label, []).append(r)
                print(f"  round {rnd} {label:8}: gpu p50 {r['gpu_p50']:6.3f} p99 {r['gpu_p99']:6.3f} ms  wall p50 {r['wall_p50']:6.2f} ms  ({r['frames']} frames)", flush=True)
    print(f"\nmedian over {a.rounds} rounds, RD {a.view}, {head['size']}, Vulkan modern tier, no AA, scale 100:")
    base = None
    for label, _, _ in ARMS:
        rs = out.get(label)
        if not rs:
            continue
        p50 = statistics.median(r["gpu_p50"] for r in rs)
        base = p50 if base is None else base
        print(f"  {label:8} gpu p50 {p50:6.3f} ms  ({p50 - base:+.3f} ms against off)  p99 {statistics.median(r['gpu_p99'] for r in rs):6.3f} ms")
    res = cb.RESULTS / f"atm7-gpu-{time.strftime('%Y%m%d-%H%M%S')}.json"
    res.write_text(json.dumps({"head": head, "runs": out}, indent=1), encoding="utf-8")
    print("results:", res)


if __name__ == "__main__":
    main()
