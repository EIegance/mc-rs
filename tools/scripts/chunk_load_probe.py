"""Chunk load speed probe (chunk-load-speed): how long from a chunk's arrival until its sections are meshed, and until the view is full.

    python -I tools/scripts/chunk_load_probe.py run TAG [--view 12] [--exe PATH] [--env K=V ...] [--opt K=V ...]
    python -I tools/scripts/chunk_load_probe.py report TAG [TAG ...]

One integrated world (a fresh copy of `build_world.py mp_net` per run), a window of 854 x 480 in the background (bgproc), the client's
`MC_MESH_ORDER_LOG`. The scenario (ticks of 50 ms after the join): fly far east (the terrain is generated), wait, `/tp` back (the chunks of the
spawn come again), `/tp` far east again (the chunks are generated now: "a server that has already generated them"), then turn 180 degrees.
`report` prints, per phase, the seconds from the jump until 50 / 90 / 99 % of the columns of the view window have arrived, have been compiled once,
and the same for a turn.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402

WORK = Path(os.environ.get("MC_CLP_DIR", "U:/mcwt/chunkload-a74bebaa4573660ce"))
GAME = ROOT / "vendor-private" / "1.6.4"
BASE_WORLD = WORK / "world0"
FAR = 4000.5


def script(a):
    if a.warm:  # generate the far chunks once and save the player back at the spawn: every measured run then loads from disk
        return "|".join(["wait:100", "say:/gamerule doDaylightCycle false", "say:/gamerule doMobSpawning false", "say:/gamemode 1", "wait:2",
                         f"say:/tp Bench {FAR} 100 0.5", f"wait:{a.settle}", "say:/tp Bench 265.5 100 252.5", f"wait:{a.settle}", "quit"])
    steps = ["wait:100",
             "say:/gamerule doDaylightCycle false", "say:/gamerule doMobSpawning false", "say:/gamemode 1", "wait:2",
             f"say:/tp Bench {FAR} 100 0.5", f"wait:{a.settle}",
             "say:/tp Bench 265.5 100 252.5", f"wait:{a.settle}",
             f"say:/tp Bench {FAR} 100 0.5", f"wait:{a.settle}",
             "say:/tp Bench 265.5 100 252.5", f"wait:{a.turn_early}", "look:180,0", f"wait:{a.settle // 2}",
             "look:0,0", f"wait:{a.settle // 2}",
             "quit"]
    return "|".join(steps)


def run(a):
    WORK.mkdir(parents=True, exist_ok=True)
    game = WORK / f"game-{a.tag}"
    if game.exists():
        shutil.rmtree(game)
    game.mkdir(parents=True)
    opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "difficulty": "1", "viewDistance": str(a.render), "fpsLimit": str(a.fps_limit)}
    opts.update(dict(kv.split("=", 1) for kv in a.opt))
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
    base = Path(a.world) if a.world else BASE_WORLD
    ded = None  # --server EXE: a dedicated server on 127.0.0.1 (mc_serve) instead of the integrated one
    files = None
    if a.server:
        files = WORK / f"files-{a.tag}"
        if files.exists():
            shutil.rmtree(files)
        files.mkdir(parents=True)
        shutil.copytree(base, files / "world")
        (files / "server.properties").write_text(
            f"online-mode=false\nserver-ip=127.0.0.1\nserver-port={a.port}\nlevel-name=world\nview-distance={a.view}\n" + (f"chunk-send-rate={a.rate}\n" if a.rate else ""))
        (files / "ops.txt").write_text("Bench\n")
    else:
        shutil.copytree(base, game / "saves" / "bench")
    out = WORK / f"{a.tag}.log"
    sc = WORK / f"script-{a.tag}.txt"
    sc.write_text(script(a))
    exe = a.exe or str(ROOT / "target" / "release" / "mc-client.exe")
    cmd = [exe, "--jar", str(GAME / "client.jar"), "--gameDir", str(game), "--username", "Bench", "--no-tips", "--width", a.size.split("x")[0], "--height", a.size.split("x")[1], "--do", "@" + str(sc)]
    cmd += ["--connect", f"127.0.0.1:{a.port}"] if a.server else ["--integrated", str(game / "saves" / "bench")]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_MESH_ORDER_LOG=str(out), MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1")
    if a.rate and not a.server:
        env["MC_CHUNK_SEND_RATE"] = str(a.rate)
    if a.renderer:
        env["MC_GFX_RENDERER"] = a.renderer
    env.update(dict(kv.split("=", 1) for kv in a.env))
    t = time.time()
    proc = None
    with open(WORK / f"{a.tag}.out", "w", encoding="utf-8") as lf, open(WORK / f"{a.tag}.server.out", "w", encoding="utf-8") as sf:
        try:
            if a.server:
                ded = bgproc.popen_game([a.server, "--world", str(files / "world"), "--files", str(files), "--host", "127.0.0.1", "--port", str(a.port), "--view", str(a.view),
                                        "--op", "Bench", "--jar", str(GAME / "client.jar")], cwd=files, stdout=sf, stderr=subprocess.STDOUT, stdin=subprocess.PIPE)
                time.sleep(a.server_wait)
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
        finally:
            if proc is not None and proc.poll() is None:
                proc.kill()
                proc.wait()
            if ded is not None:
                ded.kill()
                ded.wait()
    if a.keep_world:  # the saved world of this run becomes a base world (--warm)
        src = (files / "world") if a.server else (game / "saves" / "bench")
        dst = WORK / a.keep_world
        if dst.exists():
            shutil.rmtree(dst)
        shutil.copytree(src, dst)
    print(f"{a.tag}: run in {time.time() - t:.0f} s -> {out}")


def parse(path):
    ev = []
    for line in Path(path).read_text().splitlines():
        p = line.split()
        if len(p) < 2:
            continue
        try:
            if p[1] == "D":
                ev.append((float(p[0]), "D", [int(x) for x in p[2:6]] + p[6:]))
            elif p[1] == "f":
                ev.append((float(p[0]), "f", [float(p[2])]))
            else:
                ev.append((float(p[0]), p[1], [int(x) for x in p[2:]]))
        except ValueError:
            pass
    return ev


def quant(ts, n, q):
    if not ts:
        return None
    ts = sorted(ts)
    i = min(len(ts) - 1, int(q * n) - 1)
    return ts[i] if i >= 0 and i < len(ts) else None


def report(a):
    for tag in a.tags:
        ev = parse(WORK / f"{tag}.log")
        # camera jumps: 'c' events whose chunk moved by more than 20 columns
        jumps, last = [], None
        for t, k, v in ev:
            if k == "c":
                if last is not None and max(abs(v[0] - last[0]), abs(v[1] - last[1])) > 20:
                    jumps.append((t, v[0], v[1]))
                last = v
        frames = [(t, v[0]) for t, k, v in ev if k == "f"]
        print(f"== {tag}: {len(ev)} events, {len(frames)} frames, median frame {sorted(x for _, x in frames)[len(frames) // 2]:.1f} ms" if frames else f"== {tag}")
        for ji, (t0, cx, cz) in enumerate(jumps):
            t1 = jumps[ji + 1][0] if ji + 1 < len(jumps) else 1e18
            arr, comp = {}, {}
            for t, k, v in ev:
                if t < t0 or t >= t1:
                    continue
                if k == "a":
                    arr.setdefault((v[0], v[1]), t)
                elif k == "h":
                    arr.setdefault((v[0], v[2]), t)
                elif k == "m":
                    comp.setdefault((v[0], v[2]), t)
            if not arr:
                continue
            n = len(arr)
            row = []
            for q in (0.5, 0.9, 0.99):
                ta = quant([x - t0 for x in arr.values()], n, q)
                tc = quant([comp[c] - t0 for c in arr if c in comp], n, q)
                row.append(f"{q:.0%}: arrive {ta / 1000:.2f}s / meshed {tc / 1000:.2f}s" if ta is not None and tc is not None else f"{q:.0%}: -")
            # the D map (R = 12 columns round the camera's chunk; hex bitmaps): per frame the loaded columns, the ones the frustum flags and the ones with a mesh
            tl = []
            for t, k, v in ev:
                if k != "D" or t < t0 or t >= t1:
                    continue
                r, meshed, loaded, drawn = v[3], v[4], v[5], v[6]
                nb = (2 * r + 1) ** 2
                bits = lambda h: int(bin(int(h, 16))[2:].zfill(len(h) * 4)[:nb], 2)
                m, l, d = bits(meshed), bits(loaded), bits(drawn)
                tl.append((t - t0, bin(l).count("1"), bin(l & d).count("1"), bin(l & d & m).count("1")))
            if tl:
                full = max(x[2] for x in tl)
                done = next((x[0] for x in tl if x[2] >= 0.97 * full and x[3] >= 0.97 * x[2]), None)
                print(f"     in view: up to {full} loaded columns flagged visible; 97% of them have a mesh from {done / 1000:.2f}s" if done is not None else f"     in view: up to {full}")
                if a.timeline:
                    nxt = 0
                    for x in tl:
                        if x[0] >= nxt:
                            print(f"       +{x[0] / 1000:5.2f}s loaded {x[1]:4d}  visible {x[2]:4d}  visible+meshed {x[3]:4d}")
                            nxt = x[0] + a.timeline
            lag = [comp[c] - arr[c] for c in arr if c in comp]
            lag.sort()
            med = lag[len(lag) // 2] if lag else float("nan")
            print(f"  jump {ji + 1} to ({cx},{cz}) at {t0 / 1000:.1f}s: {n} columns; " + "; ".join(row) + f"; arrival->first pick median {med:.0f} ms, max {max(lag) if lag else 0:.0f} ms")


def popcount_bits(h, nb):
    return int(bin(int(h, 16))[2:].zfill(len(h) * 4)[:nb], 2)


def phases(ev):
    """[(name, t0, t1)]: the join (first arrival), then every camera jump over 20 columns."""
    t_join = next(t for t, k, v in ev if k == "a")
    marks, last = [("join", t_join)], None
    for t, k, v in ev:
        if k == "c":
            if last is not None and max(abs(v[0] - last[0]), abs(v[1] - last[1])) > 20:
                marks.append((f"jump{len(marks)}", t))
            last = v
    return [(n, t, marks[i + 1][1] if i + 1 < len(marks) else 1e18) for i, (n, t) in enumerate(marks)]


def measure(tag):
    """Per phase: seconds from the phase start to the last arrival, to the view being complete (99% of the loaded columns have a mesh), the arrival rate, the compiles per
    section, the frame spikes and the hold times of the fill gate; and the turn."""
    ev = parse(WORK / f"{tag}.log")
    res = {}
    ph_list = phases(ev)
    for name, t0, t1 in ph_list:
        arr = {}
        for t, k, v in ev:
            if t0 <= t < t1 and k == "a":
                arr.setdefault((v[0], v[1]), t)
        if len(arr) < 50:
            continue
        ts = sorted(x - t0 for x in arr.values())
        last_arr = ts[-1]
        rate = None
        lo, hi = ts[int(0.1 * len(ts))], ts[int(0.9 * len(ts)) - 1]
        if hi > lo:
            rate = 0.8 * len(ts) / ((hi - lo) / 1000)
        tl = []
        for t, k, v in ev:
            if k != "D" or t < t0 or t >= t1:
                continue
            nb = (2 * v[3] + 1) ** 2
            m, l, d = (popcount_bits(x, nb) for x in (v[4], v[5], v[6]))
            tl.append((t - t0, bin(l).count("1"), bin(l & m).count("1"), bin(l & d).count("1"), bin(l & d & m).count("1"), d, v[0]))
        if name == ph_list[-1][0] and name != "join":
            # the turn phase (the last jump): the script turns `--turn-early` ticks after the jump, and `settle // 2` ticks later again
            tick0 = tl[0][6]
            for ti, (key, dt) in enumerate((("turn_early", 60), ("turn_late", 60 + 200))):
                tt = next((x[0] for x in tl if x[6] >= tick0 + dt), None)
                if tt is None:
                    continue
                after = [x for x in tl if x[0] >= tt + 100]
                done = next((x[0] - tt for x in after if x[4] >= 0.99 * x[3]), None)
                at100 = after[0]
                tr_picks = sum(1 for t, k, v in ev if k == "m" and t0 + tt <= t < t0 + tt + 5000)
                tr_fr = sorted(v[0] for t, k, v in ev if k == "f" and t0 + tt <= t < t0 + tt + 5000)
                res[key] = {"at_s": tt / 1000, "loaded_at_turn": [x for x in tl if x[0] >= tt][0][1], "visible_cols": at100[3], "meshed_frac_100ms": at100[4] / max(1, at100[3]),
                            "t_vis_s": (done if done is not None else 99) / 1000, "compiles_5s": tr_picks, "frame_max": tr_fr[-1] if tr_fr else None}
            continue
        full = max(x[1] for x in tl)
        t_all = next((x[0] for x in tl if x[1] >= 0.99 * full and x[2] >= 0.99 * x[1]), None)  # every loaded column has a mesh
        vmax = max(y[3] for y in tl)
        # every visible loaded column has a mesh, once everything has arrived (the first frames flag all 625 columns visible)
        t_vis = next((x[0] for x in tl if x[1] >= 0.99 * full and x[3] <= 450 and x[4] >= 0.99 * x[3]), None)
        end = (t_all or last_arr) + 500
        picks = [(t - t0, (v[0], v[1], v[2])) for t, k, v in ev if k == "m" and t0 <= t < t1 and t - t0 <= end]
        secs = {}
        for _, key in picks:
            secs[key] = secs.get(key, 0) + 1
        per_s = {}
        for tt, _ in picks:
            per_s[int(tt // 1000)] = per_s.get(int(tt // 1000), 0) + 1
        fr = sorted(v[0] for t, k, v in ev if k == "f" and t0 <= t < t0 + end)
        held, first_m = {}, {}
        for t, k, v in ev:
            if not (t0 <= t < t1):
                continue
            if k == "h":
                held.setdefault((v[0], v[1], v[2]), t)
            elif k == "m":
                first_m.setdefault((v[0], v[1], v[2]), t)
        holds = sorted(first_m[c] - t for c, t in held.items() if c in first_m)
        qmax = max(((v[0], v[1]) for t, k, v in ev if k == "q" and t0 <= t < t1 and t - t0 <= end), default=(0, 0), key=lambda x: x[0] + x[1])
        res[name] = {"cols": len(arr), "last_arr_s": last_arr / 1000, "t_all_s": t_all / 1000 if t_all is not None else None, "t_vis_s": t_vis / 1000 if t_vis is not None else None,
                     "arr_per_s": rate, "compiles": len(picks), "sections": len(secs), "per_section": len(picks) / max(1, len(secs)), "peak_picks_s": max(per_s.values(), default=0),
                     "frame_max": fr[-1] if fr else None, "frame_p99": fr[int(0.99 * len(fr)) - 1] if len(fr) > 10 else None, "frames_gt33": sum(1 for x in fr if x > 33.4), "frames": len(fr),
                     "hold_p50": holds[len(holds) // 2] / 1000 if holds else None, "hold_p90": holds[int(0.9 * len(holds))] / 1000 if holds else None,
                     "hold_max": holds[-1] / 1000 if holds else None, "holds_ge_2.9s": sum(1 for x in holds if x >= 2900), "held": len(holds), "q_dirty_max": qmax[0], "q_held_max": qmax[1],
                     "redirty": sum(1 for t, k, v in ev if k == "a" and t0 <= t < t0 + end) - len({(v[0], v[1]) for t, k, v in ev if k == "a" and t0 <= t < t0 + end})}
    return res


def median(xs):
    xs = sorted(x for x in xs if x is not None)
    return xs[len(xs) // 2] if xs else None


def summary(a):
    f = lambda x: "-" if x is None else (f"{x:.2f}" if isinstance(x, float) else str(x))
    for g in a.groups:
        name, tags = g.split("=", 1)
        runs = [measure(t) for t in tags.split(",")]
        print(f"=== {name}: {len(runs)} runs (median per key)")
        for ph in ("join", "jump1", "jump2", "jump3", "turn_early", "turn_late"):
            rs = [r[ph] for r in runs if ph in r]
            if not rs:
                continue
            print(f"  {ph:6s} (n={len(rs)}): " + "  ".join(f"{k}={f(median([r.get(k) for r in rs]))}" for k in rs[0]) + "   | runs t_all/t_vis: " +
                  ",".join(f(r.get("t_all_s", r.get("t_vis_s"))) for r in rs))


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("tag")
    r.add_argument("--view", type=int, default=12)
    r.add_argument("--render", type=int, default=0, help="options.txt viewDistance: 0 far, 1 normal, 2 short, 3 tiny")
    r.add_argument("--fps-limit", type=int, default=1)
    r.add_argument("--settle", type=int, default=400)
    r.add_argument("--turn-early", type=int, default=60, help="ticks after the last jump until the first 180-degree turn")
    r.add_argument("--exe", default=None)
    r.add_argument("--env", action="append", default=[])
    r.add_argument("--opt", action="append", default=[])
    r.add_argument("--timeout", type=int, default=600)
    r.add_argument("--size", default="854x480", help="window WxH")
    r.add_argument("--renderer", default=None, help="MC_GFX_RENDERER: gl | vulkan")
    r.add_argument("--rate", type=int, default=0, help="chunk_send_rate (MC_CHUNK_SEND_RATE, or chunk-send-rate in server.properties with --server)")
    r.add_argument("--world", default=None, help="the base world to copy (default world0)")
    r.add_argument("--server", default=None, help="path of mc_serve.exe: a dedicated server on 127.0.0.1 and the client --connect")
    r.add_argument("--port", type=int, default=25581)
    r.add_argument("--server-wait", type=float, default=15.0)
    r.add_argument("--warm", action="store_true", help="generate the far chunks and save the player at the spawn")
    r.add_argument("--keep-world", default=None, help="copy the world this run saved to WORK/NAME")
    sm = sub.add_parser("summary")
    sm.add_argument("groups", nargs="+", help="NAME=tag1,tag2,tag3")
    p = sub.add_parser("report")
    p.add_argument("tags", nargs="+")
    p.add_argument("--timeline", type=float, default=0, help="ms step of a timeline per jump")
    a = ap.parse_args()
    {"run": run, "report": report, "summary": summary}[a.cmd](a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
