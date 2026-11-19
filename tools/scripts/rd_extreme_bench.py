"""Native render distance 32 / 48 / 64 / 80 (Extended View Distance on): one-off measurements for the RD 80 slice (docs/decisions/pending/native-rd-80.md).

    python -I tools/scripts/rd_extreme_bench.py gen   --exe mc-client.exe [--view 80]       make the world once: the integrated server generates and saves the window
    python -I tools/scripts/rd_extreme_bench.py run   --exe mc-client.exe [--views 32,48,64,80] [--warm 4000]

A run copies the generated world into a fresh game folder (`rust-graphics.txt` with `render_distance=N`), starts the
client with `MC_FRAME_LOG`, `MC_GPU_TIMER=1`, no focus, and a bench spec that keeps the player at the spawn while the world fills and then looks around. While it runs
the script samples the client's working set (RAM) and its GPU memory (the Windows `GPU Process Memory` counter, VRAM). Output: one line per view: the fill (first to
last bulk chunk packet), the steady frames after it (wall / main-thread CPU / render thread / GPU ms), RAM and VRAM peak.
"""
import argparse
import os
import re
import shutil
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import chunk_insert_bench as ci  # noqa: E402
import perf_bench as pb  # noqa: E402

SCRATCH = Path(os.environ.get("MC_RDX_DIR", "D:/mc-offload/scratch/agent-a09be55326c6a46a7"))
WORLD = SCRATCH / "world80"
RESULTS = SCRATCH / "results"


def spec(x, z, warm, spin):
    return f"x={x}\ny=100\nz={z}\nwarm={warm}\nspin={spin}\nfly=0\ntail=0\n"


def make_game(game, view, extreme=True):
    if game.exists():
        shutil.rmtree(game, ignore_errors=True)
    pb.write_options(game, {"viewDistance": "0"})
    ext = "# written by the launcher\n"    (game / "rust-extensions.txt").write_text(ext, encoding="utf-8")
    gfx = ["renderer=vulkan", f"render_distance={view}", "client_relight=off", "terrain_path=native"]
    (game / "rust-graphics.txt").write_text("\n".join(gfx) + "\n", encoding="utf-8")


def env_for(sp, frames, view):
    env = ci.env_for(sp, frames, view, [f"MC_INTEGRATED_VIEW={view}", "MC_GPU_TIMER=1"])
    return env


class Sampler(threading.Thread):
    """Samples the working set and the GPU memory of the client's process while it runs."""

    def __init__(self, proc):
        super().__init__(daemon=True)
        self.proc, self.ram, self.vram, self.stop = proc, [], [], False

    def run(self):
        pid = self.proc.pid
        while not self.stop and self.proc.poll() is None:
            ps = (f"$p=Get-Process -Id {pid} -ErrorAction SilentlyContinue; if($p){{[math]::Round($p.WorkingSet64/1MB)}};"
                  f"$c=(Get-Counter '\\GPU Process Memory(pid_{pid}_*)\\Dedicated Usage' -ErrorAction SilentlyContinue).CounterSamples|Measure-Object CookedValue -Sum;"
                  f"if($c){{[math]::Round($c.Sum/1MB)}}")
            out = subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True).stdout.split()
            if out:
                self.ram.append(int(out[0]))
            if len(out) > 1:
                self.vram.append(int(out[1]))
            time.sleep(5)


def run_client(cmd, env, log, cwd, timeout):
    proc = None
    sampler = None
    try:
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=cwd, env=env, stdout=lf, stderr=subprocess.STDOUT)
            sampler = Sampler(proc)
            sampler.start()
            proc.wait(timeout=timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
        if sampler:
            sampler.stop = True
    return sampler


def gen(a):
    RESULTS.mkdir(parents=True, exist_ok=True)
    game = SCRATCH / "game-gen"
    make_game(game, a.view)
    x, z = ci.spawn()
    sp = SCRATCH / "spec-gen.txt"
    sp.write_text(spec(x, z, a.warm, 0))
    save = game / "saves" / "bench"
    save.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(ci.WORLD, save)
    t0 = time.time()
    s = run_client(ci.client_cmd(a.exe, game) + ["--integrated", str(save)], env_for(sp, RESULTS / "gen.frames", a.view), RESULTS / "gen.log", game, 7200)
    print(f"generated in {time.time() - t0:.0f} s; RAM peak {max(s.ram or [0])} MB, VRAM peak {max(s.vram or [0])} MB")
    n = sum(1 for _ in (save / "region").glob("*.mca"))
    print(f"{n} region files, {sum(f.stat().st_size for f in save.rglob('*') if f.is_file()) / 1e6:.0f} MB")
    if WORLD.exists():
        shutil.rmtree(WORLD)
    shutil.copytree(save, WORLD)


def steady(path, after):
    rows = ci.read_frames(path)
    rows = rows[after:] if len(rows) > after else rows
    col = lambda k: [c.get(k, 0.0) for _, c in rows]  # noqa: E731
    walls = [w for w, _ in rows]
    gpu = [v for v in col("#gpu_us") if v > 0]
    return {
        "frames": len(rows), "wall_p50": ci.q(walls, 0.5), "wall_p99": ci.q(walls, 0.99), "fps": 1000.0 / max(ci.q(walls, 0.5), 1e-6),
        "cpu": statistics.median(col("cpu_total")) if rows else 0, "rt": statistics.median(col("#emu_worker_us")) / 1000 if rows else 0,
        "gpu": statistics.median(gpu) / 1000 if gpu else 0,
    }


def run_one(a, view):
    tag = f"rd{view}"
    game = SCRATCH / f"game-{tag}"
    make_game(game, view, extreme=view > 32 or a.extreme32)
    x, z = ci.spawn()
    sp = SCRATCH / f"spec-{tag}.txt"
    sp.write_text(spec(x, z, a.warm, a.spin))
    shutil.copytree(WORLD, game / "saves" / "bench")
    frames = RESULTS / f"{tag}.frames"
    if frames.exists():
        frames.unlink()
    log = RESULTS / f"{tag}.log"
    ci.wait_idle()
    t0 = time.time()
    s = run_client(ci.client_cmd(a.exe, game) + ["--integrated", str(game / "saves" / "bench")], env_for(sp, frames, view), log, game, a.timeout)
    if not frames.exists():
        print(f"{tag}: no frames - {log.read_text(errors='replace')[-800:]}")
        return
    fill = ci.analyse(frames)
    rows = ci.read_frames(frames)
    last_chunk = max((i for i, (_, c) in enumerate(rows) if c.get("#chunks_in", 0) > 0), default=0)
    st = steady(frames, last_chunk + 30)
    # (the time from the first frame to the last bulk chunk packet: the load time from spawn)
    load_s = sum(w for w, _ in rows[:last_chunk + 1]) / 1000.0
    print(f"{tag}: load {load_s:.0f} s ({fill['chunks'] if fill else 0:.0f} chunk packets), steady {st['frames']} frames: fps p50 {st['fps']:.0f} "
          f"wall p50 {st['wall_p50']:.2f} p99 {st['wall_p99']:.2f} ms, main cpu {st['cpu']:.2f} ms, render thread {st['rt']:.2f} ms, gpu {st['gpu']:.2f} ms, "
          f"RAM peak {max(s.ram or [0])} MB, VRAM peak {max(s.vram or [0])} MB, run {time.time() - t0:.0f} s", flush=True)
    shutil.rmtree(game, ignore_errors=True)


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--view", type=int, default=80)
    g.add_argument("--warm", type=int, default=6000)
    r = sub.add_parser("run")
    r.add_argument("--exe", required=True)
    r.add_argument("--views", default="32,48,64,80")
    r.add_argument("--warm", type=int, default=3000)
    r.add_argument("--spin", type=int, default=0)
    r.add_argument("--timeout", type=int, default=1800)
    r.add_argument("--extreme32", action="store_true", help="view 32 with the option on too (default: off, today's game)")
    a = ap.parse_args(argv)
    RESULTS.mkdir(parents=True, exist_ok=True)
    if a.cmd == "gen":
        gen(a)
    else:
        for v in map(int, a.views.split(",")):
            run_one(a, v)
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
