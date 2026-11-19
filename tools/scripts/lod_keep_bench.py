"""LOD-KEEP-DETAIL (S1) A/B rig: a scripted flight over seed terrain with the distant terrain on, once with the new rules (keep ready nodes, keep the mesh queue)
and once with `MC_LOD_KEEP=0` (the 0.7.16 rules), same binary. The flight is the bench path (client/src/bench.rs): stand `--warm` ticks while the cache fills
(a cold distant-terrain cache each run, so both arms start the same), then fly `--fly` ticks at `--speed` blocks a tick east, looking east. The numbers come from
the `[lod-ttd]` lines (MC_LOD_LOG, one a second): over the flight window, the ready -> unready flips, the share of seconds with a leaf of the plan in view that
draws a coarser ancestor (`fallback_view` > 0) and its mean, the mesh jobs thrown away. Pictures: `--shot` path ticks into the flight, one per arm.

    python -I tools/scripts/lod_keep_bench.py gen   --exe mc-client.exe                  (the seed world, once; no big generation: a fresh world of seed 4242)
    python -I tools/scripts/lod_keep_bench.py run   --exe mc-client.exe [--views 32,80] [--rounds 2] [--fly 600] [--speed 1.2] [--warm 1200] [--shot 200,450]
    python -I tools/scripts/lod_keep_bench.py table [--out DIR]                           (the table again from the logs)

The game runs through bgproc / pc_gate (one PC game session, no focus). Output: `MC_KEEP_OUT` (default U:/mcwt/reports/lod-s1-shots): logs, pictures
`rd<view>-<arm>-t<tick>.png` and `numbers.txt`. Work dir: `MC_KEEP_DIR` (default D:/mc-offload/scratch/agent-a58f34ddd34de3243).
"""
import argparse
import os
import re
import shutil
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
WORK = Path(os.environ.get("MC_KEEP_DIR", "D:/mc-offload/scratch/agent-a58f34ddd34de3243"))
os.environ["MC_SEAM_DIR"] = str(WORK)
os.environ["MC_CI_DIR"] = str(WORK)
import bgproc  # noqa: E402,F401
import lod_seam_shots as ss  # noqa: E402

cb, pb, s = ss.cb, ss.pb, ss.s
OUT = Path(os.environ.get("MC_KEEP_OUT", "U:/mcwt/reports/lod-s1-shots"))
SETTLE = ss.SETTLE
KEYS = ("ready_flips", "queue_cancelled", "queue_reprio", "uploads")


def gfx_text(view):
    # (real chunks to 12: the user's regular play; the distant terrain from there to `view` chunks; seed terrain on)
    return "\n".join(["renderer=vulkan", "render_distance=12", "lod=on", f"lod_distance={view}", "lod_quality=balanced", "lod_seed=on", "client_relight=off", "terrain_path=native"]) + "\n"


def gen(a):
    """A fresh world of seed 4242 saved after a short stand (the first step of chunk_insert_bench.gen, without the big pregeneration)."""
    cb.RESULTS.mkdir(parents=True, exist_ok=True)
    game = WORK / "game-gen"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    log = cb.RESULTS / "gen0.log"
    sp = WORK / "spec-gen.txt"
    sp.write_text(cb.spec(0.5, 100, 0.5, 60))
    cb.run_client(cb.client_cmd(a.exe, game) + ["--open", "new:4242"], cb.env_for(sp, cb.RESULTS / "gen0.frames", 4, ["MC_INTEGRATED_VIEW=4"]), log, game, 300)
    m = re.search(r"spawned at ([-\d.]+) ([-\d.]+) ([-\d.]+)", log.read_text(errors="replace"))
    if not m:
        raise SystemExit("no spawn in the log: " + log.read_text(errors="replace")[-1500:])
    (WORK / "spawn.txt").write_text(f"{float(m.group(1))} {float(m.group(3))}\n")
    if cb.WORLD.exists():
        shutil.rmtree(cb.WORLD)
    shutil.copytree(game / "saves" / "Preview 4242", cb.WORLD)
    print("world made at", cb.WORLD, "spawn", cb.spawn())


def run_one(a, view, arm, rnd):
    g = WORK / f"game-keep-{view}"
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    shutil.rmtree(g / "lodcache", ignore_errors=True)  # a cold cache: both arms fill the same way
    (g / "rust-graphics.txt").write_text(gfx_text(view), encoding="utf-8")
    x, z = cb.spawn()
    yaw, pitch, y = -90.0, 6.0, 100.0
    tag = f"rd{view}-{arm}-r{rnd}"
    spec = WORK / f"spec-keep-{tag}.txt"
    spec.write_text(ss.spec_text(x, y, z, a.warm, yaw, pitch, fly=a.fly, speed=a.speed, flyyaw=-90.0, extra={"daytime": 6000, "clear": 1}))
    shots = [(a.warm + t, str(OUT / f"{tag}-t{t}.png")) for t in a.shot] if rnd == 0 else []
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW="12", MC_LOD_LOG="1", MC_LOD_KEEP="1" if arm == "keep" else "0",
               MC_SHOT_AGES=",".join(f"{SETTLE + t}:{f}" for t, f in shots), **dict(kv.split("=", 1) for kv in cb.GFX))
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(a.size[0]), "--height", str(a.size[1])]
    log = OUT / f"run-{tag}.log"
    t0 = time.time()
    cb.run_client(cmd, env, log, g, a.timeout)
    print(f"  {tag}: {time.time() - t0:.0f} s, pictures {sum(Path(f).exists() for _, f in shots)}/{len(shots)}", flush=True)


def rows(log_text):
    out = []
    for line in log_text.splitlines():
        if not line.startswith("[lod-ttd] "):
            continue
        f = line.split()
        try:
            out.append({f[i]: int(f[i + 1]) for i in range(1, len(f) - 1, 2)})
        except ValueError:
            pass
    return out


def summarize(log, warm, fly):
    rs = [r for r in rows(log.read_text(errors="replace")) if "ready_flips" in r]
    fl = [r for r in rs if warm <= r["bt"] <= warm + fly]
    if len(fl) < 2:
        return None
    d = {k: fl[-1][k] - fl[0][k] for k in KEYS}
    d["secs"] = len(fl)
    d["fb_secs"] = sum(1 for r in fl if r["fallback_view"] > 0)
    d["fb_mean"] = sum(r["fallback_view"] for r in fl) / len(fl)
    d["fb_leaves_mean"] = sum(r["fallback_leaves"] for r in fl) / len(fl)
    d["fb_max"] = max(r["fallback_view"] for r in fl)
    d["waiting_mean"] = sum(r["view_waiting"] for r in fl) / len(fl)
    w = [r for r in rs if r["bt"] < warm]
    d["warm_flips"] = w[-1]["ready_flips"] if w else -1
    return d


def table(a, rounds_by=None):
    lines = []
    logs = sorted(OUT.glob("run-rd*-r*.log"))
    for lg in logs:
        m = re.match(r"run-rd(\d+)-(keep|old)-r(\d+)\.log", lg.name)
        d = summarize(lg, a.warm, a.fly)
        if not d or not m:
            lines.append(f"{lg.name}: no flight lines")
            continue
        lines.append(f"rd{m[1]} {m[2]:4} r{m[3]}: flips {d['ready_flips']:5} (warm {d['warm_flips']}) | fallback in view {d['fb_secs']}/{d['secs']} s, mean {d['fb_mean']:.1f} max {d['fb_max']} "
                     f"leaves mean {d['fb_leaves_mean']:.1f} | view_waiting mean {d['waiting_mean']:.1f} | queue cancelled {d['queue_cancelled']} reprio {d['queue_reprio']} | uploads {d['uploads']}")
    txt = "\n".join(lines)
    (OUT / "numbers.txt").write_text(txt + "\n", encoding="utf-8")
    print(txt)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["gen", "run", "table"])
    ap.add_argument("--exe", default="mc-client.exe")
    ap.add_argument("--views", default="32,80")
    ap.add_argument("--rounds", type=int, default=2)
    ap.add_argument("--fly", type=int, default=600)
    ap.add_argument("--speed", type=float, default=1.2)
    ap.add_argument("--warm", type=int, default=1200)
    ap.add_argument("--shot", default="200,450")
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("--timeout", type=int, default=900)
    a = ap.parse_args()
    a.size = tuple(int(v) for v in a.size.split("x"))
    a.shot = [int(v) for v in a.shot.split(",") if v]
    OUT.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    if a.cmd == "gen":
        gen(a)
    elif a.cmd == "run":
        for rnd in range(a.rounds):
            for view in (int(v) for v in a.views.split(",")):
                for arm in (("keep", "old") if rnd % 2 == 0 else ("old", "keep")):  # interleaved, order swapped each round
                    run_one(a, view, arm, rnd)
        table(a)
    else:
        table(a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
