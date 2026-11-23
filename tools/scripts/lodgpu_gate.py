"""lodgpu_gate.py - the picture gate of LOD-GPU-COST: the same exe draws a LOD scene of lodgpu_survey.py with the camera still, once with `MC_CP3_OFF=<switches>` (side B: the old code) and twice
without (A, A2: the run-to-run noise floor), and the pictures are compared pixel by pixel.

    python -I tools/scripts/lodgpu_gate.py --exe EXE --off lodindex,lodplace [--scenes forest,plains,mountains] [--view 32] [--size 1920x1080] [--warm 1500]

Prints per scene: A against A2 (noise), A against B (the change): pixels that differ, pixels, max channel difference. The LOD cache of the scene's game folder is shared by the runs.
"""
import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lodgpu_survey as ls  # noqa: E402  (sets MC_CI_DIR, imports the bench helpers)
import rd80_mem_ab  # noqa: E402

cb, pb, s = ls.cb, ls.pb, ls.s
import lod_seam_shots as ss  # noqa: E402


def shot(a, label, scene, off):
    seed, x, y, z, yaw, pitch = ls.SCENES[scene]
    cb.WORLD = ls.world_dir(scene)
    g = ls.ROOT / f"gate-{scene}-{a.view}"
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    gfx = {"renderer": "vulkan", "render_distance": str(a.view), "lod": "on", "lod_distance": str(min(256, a.view + 24)), "client_relight": "off", "terrain_path": "native"}
    (g / "rust-graphics.txt").write_text("".join(f"{k}={v}\n" for k, v in gfx.items()), encoding="utf-8")
    spec = ls.ROOT / f"spec-gate-{scene}.txt"
    spec.write_text(ss.spec_text(x, y, z, a.warm, yaw, pitch, extra={"daytime": 6000, "clear": 1}))
    out = ls.ROOT / "gate" / f"{scene}-{a.view}-{a.size[0]}x{a.size[1]}-{label}.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.unlink(missing_ok=True)
    frames = ls.ROOT / "results" / f"gate-{scene}-{label}.frames"
    env = cb.env_for(spec, frames, a.view, [f"MC_INTEGRATED_VIEW={a.view}"])
    env["MC_SHOT_AGES"] = f"{ss.SETTLE + a.warm - 10}:{out}"
    env.pop("MC_CP3_OFF", None)
    if off:
        env["MC_CP3_OFF"] = off
    w, h = a.size
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    cb.wait_idle(120)
    cb.run_client(cmd, env, ls.ROOT / "results" / f"gate-{scene}-{label}.log", g, 1800)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--off", required=True, help="the MC_CP3_OFF list of side B")
    ap.add_argument("--scenes", default="forest,plains,mountains")
    ap.add_argument("--view", type=int, default=32)
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--warm", type=int, default=1500)
    a = ap.parse_args()
    a.size = tuple(int(v) for v in a.size.split("x"))
    bad = 0
    for scene in a.scenes.split(","):
        pa, pa2, pb_ = shot(a, "A", scene, None), shot(a, "A2", scene, None), shot(a, "B", scene, a.off)
        if not all(p.exists() for p in (pa, pa2, pb_)):
            print(f"{scene}: no picture")
            bad += 1
            continue
        n, c = rd80_mem_ab.png_diff(pa, pa2), rd80_mem_ab.png_diff(pa, pb_)
        print(f"{scene}: noise A/A2 {n[0]} of {n[1]} px (max {n[2]}); A/B {c[0]} of {c[1]} px (max {c[2]})", flush=True)
        bad += c[0] > n[0]
    print("GATE OK" if not bad else f"GATE: {bad} scene(s) differ beyond the noise")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()
    main()
