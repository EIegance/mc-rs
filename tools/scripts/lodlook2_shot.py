"""lodlook2_shot.py: the lod-look-2 shots (the cameras of the LOD look survey 2026-11-19) through the PC gate (bgproc, MC_NO_FOCUS=1), and the GPU ms bench.

    python -I tools/scripts/lodlook2_shot.py shot --exe EXE --spot forest --view 12 --y 120 --tag before [--warm 800 --debug N]
    python -I tools/scripts/lodlook2_shot.py gpu  --exe EXE --spot forest --view 32 --y 120 --tag before   (frame log with MC_GPU_TIMER; prints the median GPU ms)
Output: U:/mcwt/reports/lod-look2-shots/<spot>-rd<view>-y<y>-<tag>.png ; the game folders (with the LOD cache) are D:/mc-offload/scratch/agent-a89863b216ea2b0ee/game-<spot>.
"""
import argparse
import os
import shutil
import site
import statistics
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.append(site.getusersitepackages())
sys.path.insert(0, str(HERE))
SCR = Path(os.environ.get("MC_LL2_DIR", "D:/mc-offload/scratch/agent-a89863b216ea2b0ee"))
os.environ.setdefault("MC_CI_DIR", str(SCR / "work"))
import chunk_insert_bench as cb  # noqa: E402
import lod_seam_shots as ls  # noqa: E402
import perf_bench as pb  # noqa: E402
import rig_creative  # noqa: E402
import setup_reference as s  # noqa: E402

SRC_WORLD = Path("D:/mc-offload/scratch/stress/rdx/world80")
OUT = Path(os.environ.get("MC_LL2_OUT", "U:/mcwt/reports/lod-look2-shots"))
SETTLE = ls.SETTLE
# spot -> (x, z, yaw)  (the survey's cameras)
SPOTS = {
    "plains": (232.0, 648.0, -90.0),
    "forest": (-728.0, 808.0, 135.0),
    "jungle": (-24.0, 296.0, 180.0),
    "mountains": (1000.0, -248.0, 0.0),
    "desert": (-984.0, 72.0, -135.0),
    "coast": (968.0, 328.0, -45.0),
    "taiga": (-280.0, 1288.0, 90.0),
    "village": (143.9, 1330.9, 135.0),
}
PITCH = {70: 2.0, 120: 6.0, 250: 14.0}


def run(a):
    x, z, yaw = SPOTS[a.spot]
    if a.yaw is not None:
        yaw = a.yaw
    import lod_spots as sp
    an = sp.Anvil(SRC_WORLD)
    top = max((an.collide_top(int(x) + dx, int(z) + dz) or 0) for dx in (-1, 0, 1) for dz in (-1, 0, 1))
    y_asked = a.y
    y = max(a.y, float(top + 3))
    g = SCR / f"game-{a.spot}"
    pb.write_options(g, {"viewDistance": "0", "hideGui": "true"})
    for name in ("rust-extensions.txt", "rust-extensions.txt.old", "rust-graphics.txt.old"):
        (g / name).unlink(missing_ok=True)
    save = g / "saves" / "survey"
    if not save.exists():
        shutil.copytree(SRC_WORLD, save)
        (save / "session.lock").unlink(missing_ok=True)
        rig_creative.creative_world(save)
        (save / "lod-world-id.txt").write_text("lodlook2-" + a.spot + "\n" + "%016x\n" % 0x5EA11C0DE, encoding="utf-8")
    extra = "".join(kv + "\n" for kv in os.environ.get("MC_LL2_EXTRA", "").split(";") if kv)  # (more settings words, e.g. lod_ring_chunks=2)
    (g / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.view}\nlod=on\n" + extra, encoding="utf-8")
    pitch = a.pitch if a.pitch is not None else PITCH.get(int(y_asked), 6.0)
    spec = SCR / "work" / f"spec-{a.spot}-{a.view}-{int(y)}-{a.cmd}.txt"
    spec.parent.mkdir(parents=True, exist_ok=True)
    spec.write_text(ls.spec_text(x, y, z, a.warm, yaw, pitch, extra={"daytime": 6000, "clear": 1, "tail": 0}))
    OUT.mkdir(parents=True, exist_ok=True)
    png = OUT / f"{a.spot}-rd{a.view}-y{int(y_asked)}-{a.tag}.png"
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1", **dict(k.split("=", 1) for k in cb.GFX))
    frames = SCR / "work" / f"frames-{a.spot}-{a.view}-{a.tag}.log"
    if a.cmd == "shot":
        png.unlink(missing_ok=True)
        env["MC_SHOT_AGES"] = f"{SETTLE + a.warm - 40}:{png}"
    else:
        frames.unlink(missing_ok=True)
        env.update(MC_FRAME_LOG=str(frames), MC_GPU_TIMER="1", MC_GFX_FPS_LIMIT="unlimited")
    if a.debug:
        env["MC_LOD_DEBUG"] = str(a.debug)
    exe = Path(a.exe)
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(save), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    log = SCR / "work" / f"run-{a.spot}-{a.view}-{int(y)}-{a.tag}.log"
    cb.run_client(cmd, env, log, g, a.timeout)
    if a.cmd == "shot":
        print(f"{png} {'OK' if png.exists() else 'MISSING'}")
    else:
        names, rows = None, []
        for l in frames.read_text(encoding="utf-8").splitlines():
            if l.startswith("names "):
                names = ["(wall per frame)"] + l[len("names "):].split()
            elif names and l[:1].isdigit():
                rows.append(dict(zip(names, (float(v) for v in l.split()[1:]))))
        gpu = [r["#gpu_us"] for r in rows[int(len(rows) * 0.6):] if r.get("#gpu_us", 0) > 0]
        med = statistics.median(gpu) / 1000 if gpu else 0.0
        print(f"GPU {a.spot} rd{a.view} y{int(y)} {a.tag}: {med:.3f} ms over {len(gpu)} frames")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["shot", "gpu"])
    ap.add_argument("--exe", required=True)
    ap.add_argument("--spot", required=True, choices=list(SPOTS))
    ap.add_argument("--view", type=int, required=True)
    ap.add_argument("--y", type=float, required=True)
    ap.add_argument("--yaw", type=float)
    ap.add_argument("--pitch", type=float)
    ap.add_argument("--debug", type=int, default=0)
    ap.add_argument("--tag", default="before")
    ap.add_argument("--warm", type=int, default=900)
    ap.add_argument("--width", type=int, default=1920)
    ap.add_argument("--height", type=int, default=1080)
    ap.add_argument("--timeout", type=int, default=1500)
    a = ap.parse_args()
    run(a)


if __name__ == "__main__":
    if "gpu" in sys.argv[1:2]:
        import bgproc
        bgproc.mark_bench()
    main()
