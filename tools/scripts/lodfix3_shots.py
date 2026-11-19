"""lod-fix3 before / after pictures: the real game on a world of one seed (--seed, 26 default) (single player, the distant terrain made from the seed), one fixed camera, one picture.

    python -I tools/scripts/lodfix3_shots.py shot --exe before/mc-client.exe --tag before --x 100 --y 150 --z -300 --yaw 0 --pitch 3 --out U:/mcwt/reports/lodfix3-shots/x.png
                                              [--view 6] [--dist 128] [--warm 3000] [--debug 1] [--fov 70]

The world "Preview <seed>" is made once (a short run) and copied for every picture (the same sky: day time 6000, clear weather). Each --tag has its own game folder (the
distant-terrain cache of a build must not be read by the other). The game runs through bgproc (no focus, no cursor; one PC game session at a time).
"""
import argparse
import os
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
WORK = Path(os.environ.get("MC_LFX_DIR", "D:/mc-offload/scratch/agent-a7f253e073ed3f32e/work"))
os.environ.setdefault("MC_CI_DIR", str(WORK))
import chunk_insert_bench as cb  # noqa: E402
import lod_seam_shots as ls  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

SETTLE = ls.SETTLE


def base_world(exe, seed):
    """The 4242 world with its spawn chunks, made once."""
    base = WORK / f"world{seed}"
    if (base / "level.dat").exists():
        return base
    game = WORK / "game-gen"
    shutil.rmtree(game, ignore_errors=True)
    pb.write_options(game, {"viewDistance": "0"})
    (WORK / "results").mkdir(parents=True, exist_ok=True)
    sp = WORK / "spec-gen.txt"
    sp.write_text(cb.spec(0.5, 100, 0.5, 60))
    cb.run_client(cb.client_cmd(exe, game) + ["--open", f"new:{seed}"], cb.env_for(sp, WORK / "results" / "gen.frames", 4, ["MC_INTEGRATED_VIEW=4"]), WORK / "results" / "gen.log", game, 300)
    src = game / "saves" / f"Preview {seed}"
    if not src.exists():
        raise SystemExit("no world made: " + (WORK / "results" / "gen.log").read_text(errors="replace")[-1200:])
    shutil.copytree(src, base)
    return base


def shot(a):
    exe = str(Path(a.exe).resolve())
    base = base_world(exe, a.seed)
    g = WORK / f"game-{a.tag}"
    pb.write_options(g, {"viewDistance": "0"})
    for name in ("rust-extensions.txt", "rust-extensions.txt.old", "rust-graphics.txt.old"):
        (g / name).unlink(missing_ok=True)
    save = g / "saves" / "lfx"
    shutil.rmtree(save, ignore_errors=True)
    shutil.copytree(base, save)
    (save / "lod-world-id.txt").write_text("lfx\n" + "%016x\n" % (0x10D0F1 + a.seed), encoding="utf-8")
    gfx = ["renderer=vulkan", f"render_distance={a.view}", "lod=on", f"lod_distance={a.dist}", f"lod_quality={a.quality}", "client_relight=off", "terrain_path=native", "lod_seed=on", "clouds=off"]
    if a.fov:
        gfx.append(f"fov={a.fov}")
    (g / "rust-graphics.txt").write_text("\n".join(gfx) + "\n", encoding="utf-8")
    spec = WORK / f"spec-{a.tag}.txt"
    spec.write_text(ls.spec_text(a.x, a.y, a.z, a.warm, a.yaw, a.pitch, extra={"daytime": 6000, "clear": 1}))
    out = Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.unlink(missing_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1", MC_SHOT_AGES=f"{SETTLE + a.warm - 40}:{out}",
               **dict(x.split("=", 1) for x in cb.GFX))
    if a.debug:
        env["MC_LOD_DEBUG"] = str(a.debug)
    flog = WORK / f"frames-{a.tag}-{Path(a.out).stem}.log"
    if a.gpu:
        # GPU ms of the standing camera: the frame log's `#gpu_us` column, the median of the last third of the frames (the far field is loaded by then)
        flog.unlink(missing_ok=True)
        env.update(MC_GPU_TIMER="1", MC_FRAME_LOG=str(flog), MC_GFX_FPS_LIMIT="unlimited")
    cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(save), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    log = WORK / f"run-{a.tag}-{out.stem}.log"
    cb.run_client(cmd, env, log, g, a.timeout)
    print("picture:", out, "exists" if out.exists() else "MISSING", "log", log)
    if a.gpu:
        names, rows = None, []
        for l in flog.read_text(encoding="utf-8").splitlines():
            if l.startswith("names "):
                names = ["(wall per frame)"] + l[len("names "):].split()
            elif names and l[:1].isdigit():
                rows.append(dict(zip(names, (float(v) for v in l.split()[1:]))))
        tail = [r["#gpu_us"] for r in rows[len(rows) * 2 // 3:] if r.get("#gpu_us", 0) > 0]
        tail.sort()
        print(f"gpu_ms {a.tag} {out.stem}: median {tail[len(tail) // 2] / 1000:.3f} over {len(tail)} frames" if tail else f"gpu_ms {a.tag}: no readings")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("shot")
    p.add_argument("--exe", required=True)
    p.add_argument("--tag", required=True)
    p.add_argument("--seed", type=int, default=26)
    p.add_argument("--x", type=float, required=True)
    p.add_argument("--y", type=float, default=150.0)
    p.add_argument("--z", type=float, required=True)
    p.add_argument("--yaw", type=float, default=0.0)
    p.add_argument("--pitch", type=float, default=3.0)
    p.add_argument("--view", type=int, default=6)
    p.add_argument("--quality", default="balanced")
    p.add_argument("--dist", type=int, default=128)
    p.add_argument("--warm", type=int, default=3000)
    p.add_argument("--debug", type=int, default=0)
    p.add_argument("--fov", type=int, default=0)
    p.add_argument("--width", type=int, default=1920)
    p.add_argument("--height", type=int, default=1080)
    p.add_argument("--timeout", type=int, default=900)
    p.add_argument("--gpu", action="store_true", help="MC_GPU_TIMER + frame log: print the median GPU ms of the last third of the frames")
    p.add_argument("--out", required=True)
    p.set_defaults(fn=shot)
    a = ap.parse_args()
    a.fn(a)


if __name__ == "__main__":
    main()
