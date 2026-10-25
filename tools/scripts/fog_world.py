"""LOWEND-FOG: the saved world of the scenes `fog_far` and `fog_far_nether` (a Rust-only golden dir, no oracle capture).

    python -I tools/scripts/fog_world.py [--radius 15] [--seed 4242] [--exe EXE] [--wait 900]

The scenes of the fog culling need terrain far past the fog end (the golden worlds of the visual oracle hold 10 chunks round the camera, which is less
than the fog's 256 blocks at the farthest render distance). The perf bench world (perf_bench.py gen: seed 4242, made by the original client) is completed
here: the Rust client plays it for `--wait` ticks at the single-player server's farthest view (15) standing at its origin, and leaves (the server saves
every chunk it made). The result is copied to the golden dir of the scene (the worktree's overlay) with `chunks.txt` listing the square of chunks
within `--radius` of the origin that the save holds.
"""
import argparse
import shutil
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import perf_bench as pb  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def present_chunks(world):
    out = set()
    for f in (world / "region").glob("r.*.*.mca"):
        _, rx, rz, _ = f.name.split(".")
        head = f.read_bytes()[:4096]
        for i in range(1024):
            if struct.unpack(">I", head[i * 4:i * 4 + 4])[0]:
                out.add((int(rx) * 32 + i % 32, int(rz) * 32 + i // 32))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--radius", type=int, default=15)
    ap.add_argument("--seed", type=int, default=4242)
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--wait", type=int, default=900)
    a = ap.parse_args()
    src = pb.world_dir(a.seed)
    if not src.exists():
        raise SystemExit(f"{src}: no bench world (perf_bench.py gen)")
    game = pb.WORK / "fogworld-game"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    save = game / "saves" / "bench"
    shutil.copytree(src, save)
    cmd = [str(Path(a.exe).resolve()), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(save), "--username", "Bench", "--no-tips",
           "--width", "854", "--height", "480", "--do", f"wait:{a.wait}|state|leave"]
    env = {**__import__("os").environ, "MC_NO_FOCUS": "1", "MC_INTEGRATED_VIEW": "15", "MC_GFX_RENDERER": "vulkan"}
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=1800, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    have = present_chunks(save)
    want = [(cx, cz) for cx in range(-a.radius, a.radius + 1) for cz in range(-a.radius, a.radius + 1)]
    missing = [c for c in want if c not in have]
    print(f"the save holds {len(have)} chunks; {len(missing)} of the {len(want)} within {a.radius} of the origin are missing")
    if missing:
        print(r.stdout[-1500:])
        raise SystemExit("incomplete: raise --wait")
    dst = screens.GOLD / "fog_far"
    if dst.exists():
        shutil.rmtree(dst)
    dst.mkdir(parents=True)
    shutil.copytree(save, dst / "world")
    (dst / "chunks.txt").write_text("\n".join(f"{cx} {cz}" for cx, cz in want) + "\n", encoding="utf-8")
    shutil.rmtree(game, ignore_errors=True)
    print(f"{dst}: {len(want)} chunks")


if __name__ == "__main__":
    main()
