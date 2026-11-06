"""Load-in hitches while flying into new terrain (docs/decisions/pending/load-hitch.md): per-frame wall ms and the main thread's span breakdown during a
scripted flight over a pregenerated world, per render distance, for single-player (the memory pipe) and a dedicated server on 127.0.0.1.

    python -I tools/scripts/chunk_insert_bench.py gen --exe mc-client.exe                       the bench world (shared with chunk_insert_bench)
    python -I tools/scripts/load_hitch_bench.py run --exe mc-client.exe [--serve mc_serve.exe] --label before [--modes sp] [--views 12,16,24] [--rounds 1]
    python -I tools/scripts/load_hitch_bench.py table LABEL...
    python -I tools/scripts/load_hitch_bench.py spans LABEL-MODE-VIEW-ROUND   the stage table of one run (frames over 25 ms: which span carried them)
    python -I tools/scripts/load_hitch_bench.py tp --exe mc-client.exe --label L --views 12,16    teleports into new terrain: frame stats and fill times per fill
    python -I tools/scripts/load_hitch_bench.py fills L-tp-16-0                  the fill times (50 / 90 / 95 % of the sections meshed) of a tp run again

The player stands `warm` ticks at the start (the first fill), then flies `fly` ticks at `speed` blocks per tick along +x (`tools/perf` path of `bench.rs`) so
new columns arrive all the time (the world is generated: they come from disk). The FLIGHT WINDOW is the frames whose path tick (`#bt`) is inside the flight.
"""
import argparse
import gzip
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import chunk_insert_bench as cb  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

LIMITS = (16.7, 25.0, 33.4)


def fly_spec(x, z, warm, fly, speed):
    return f"x={x}\ny=100\nz={z}\nwarm={warm}\nspin=0\nfly={fly}\nspeed={speed}\nflyyaw=-90\ntail=0\n"


def window(path, warm, fly):
    rows = cb.read_frames(path)
    out = [(w, c) for w, c in rows if warm <= c.get("#bt", 0) <= warm + fly]
    return out


def analyse(path, warm, fly):
    win = window(path, warm, fly)
    if not win:
        return None
    walls = [w for w, _ in win]
    chunks = sum(c.get("#chunks_in", 0) for _, c in win)
    r = {"frames": len(win), "secs": sum(walls) / 1000.0, "chunks": chunks, "p50": cb.q(walls, 0.5), "p99": cb.q(walls, 0.99), "max": max(walls)}
    for lim in LIMITS:
        r[f"over{lim}"] = sum(1 for w in walls if w > lim)
    r["cpu_p99"] = cb.q([c.get("cpu_total", 0.0) for _, c in win], 0.99)
    gpu = [c.get("#gpu_us", 0.0) / 1000.0 for _, c in win]
    r["gpu_p50"], r["gpu_p99"], r["gpu_max"] = cb.q(gpu, 0.5), cb.q(gpu, 0.99), max(gpu)
    return r


def fmt(r):
    if r is None:
        return "no frames"
    return (f"{r['frames']} frames / {r['secs']:.1f} s, {r['chunks']:.0f} chunks; wall p50 {r['p50']:.2f} p99 {r['p99']:.2f} max {r['max']:.1f} ms; "
            f">16.7 {r['over16.7']}  >25 {r['over25.0']}  >33 {r['over33.4']}; cpu p99 {r['cpu_p99']:.2f}; gpu p50 {r['gpu_p50']:.2f} p99 {r['gpu_p99']:.2f} max {r['gpu_max']:.1f}")


def spans(a):
    f = cb.RESULTS / f"{a.tag}.frames"
    warm, fly = a.warm, a.fly
    win = window(f, warm, fly)
    names = sorted({k for _, c in win for k in c if not k.startswith("#") and not k.startswith("l_") and k != "cpu_total"})
    print(f"{a.tag}: {len(win)} flight frames")
    print(f"{'span':20} {'total ms':>9} {'mean':>7} {'p99':>7} {'max':>7}")
    rowsum = []
    for n in names:
        v = [c.get(n, 0.0) for _, c in win]
        rowsum.append((sum(v), n, v))
    for tot, n, v in sorted(rowsum, reverse=True)[:18]:
        print(f"{n:20} {tot:9.0f} {tot / len(v):7.3f} {cb.q(v, 0.99):7.2f} {max(v):7.1f}")
    long_ = [(w, c) for w, c in win if w > a.over]
    print(f"\nframes over {a.over} ms: {len(long_)}; the biggest span of each (top 25 frames):")
    for w, c in sorted(long_, key=lambda t: -t[0])[:25]:
        top = sorted(((v, k) for k, v in c.items() if not k.startswith("#") and not k.startswith("l_") and k != "cpu_total"), reverse=True)[:3]
        print(f"  bt {c.get('#bt', 0):.0f} wall {w:6.1f} cpu {c.get('cpu_total', 0):6.1f} chunks_in {c.get('#chunks_in', 0):.0f}  " + "  ".join(f"{k} {v:.1f}" for v, k in top))


def allow_commands(level_dat):
    """level.dat with allowCommands = 1 (same-length edit): the bench world was made with cheats off, and /tp, /gamemode then answer "no permission"."""
    b = bytearray(gzip.decompress(Path(level_dat).read_bytes()))
    key = b"\x01\x00\x0dallowCommands"
    i = b.find(key)
    if i >= 0 and b[i + len(key)] != 1:
        b[i + len(key)] = 1
        Path(level_dat).write_bytes(gzip.compress(bytes(b)))


def tp_script(sx, settle, jumps):
    steps = ["wait:100", "say:/gamerule doDaylightCycle false", "say:/gamerule doMobSpawning false", "say:/gamemode 1", "wait:2"]
    for i in range(jumps):
        steps += [f"say:/tp Bench {sx + 2000.5 + 1000 * i} 100 0.5", f"wait:{settle}"]
    steps += [f"say:/tp Bench {sx}.5 100 248.5", f"wait:{settle}", "quit"]
    return "|".join(steps)


def fill_windows(path, gap_ms=1000.0, skip_ms=2000.0):
    """The runs of frames in which chunks arrived (a gap of `gap_ms` without arrivals ends one), after the first `skip_ms` (the join)."""
    rows = cb.read_frames(path)
    t, wins, cur, last = 0.0, [], None, None
    for w, c in rows:
        t += w
        if t < skip_ms:
            continue
        if c.get("#chunks_in", 0) > 0:
            if cur is None or t - last > gap_ms:
                cur = []
                wins.append(cur)
            last = t
        if cur is not None and t - last <= gap_ms:
            cur.append((w, c))
    return wins


def fill_times(path, span_ms=10000.0, gap_ms=3000.0, skip_ms=2000.0):
    """PERF-STREAM: per teleport fill (chunks arriving after `gap_ms` without any), the ms until 50 / 90 / 95 % of the sections meshed in the
    `span_ms` after its first chunk were meshed (`#integrated`, or `#sections` for builds without it), and until 90 % of its chunks arrived."""
    rows = cb.read_frames(path)
    key = "#integrated" if any("#integrated" in c for _, c in rows) else "#sections"
    t, starts, last = 0.0, [], None
    stamped = []
    for w, c in rows:
        t += w
        stamped.append((t, c))
        if t < skip_ms or c.get("#chunks_in", 0) <= 0:
            continue
        if last is None or t - last > gap_ms:
            starts.append(t)
        last = t
    out = []
    for t0 in starts:
        win = [(tt - t0, c) for tt, c in stamped if t0 <= tt < t0 + span_ms]
        tot = sum(c.get(key, 0) for _, c in win)
        ch = sum(c.get("#chunks_in", 0) for _, c in win)
        if tot <= 0:
            continue
        marks, acc, chacc, ch90 = {}, 0.0, 0.0, None
        for tt, c in win:
            acc += c.get(key, 0)
            chacc += c.get("#chunks_in", 0)
            if ch90 is None and chacc >= 0.9 * ch:
                ch90 = tt
            for f in (0.5, 0.9, 0.95):
                if f not in marks and acc >= f * tot:
                    marks[f] = tt
        out.append({"sections": tot, "chunks": ch, "t50": marks[0.5], "t90": marks[0.9], "t95": marks[0.95], "chunks90": ch90 or 0.0})
    return out


def tp_report(path, over=25.0):
    for f in fill_times(path):
        print(f"  fill time: {f['sections']:.0f} sections / {f['chunks']:.0f} chunks in 10 s: 50 % {f['t50']:.0f} ms, 90 % {f['t90']:.0f} ms, "
              f"95 % {f['t95']:.0f} ms (chunks 90 % {f['chunks90']:.0f} ms)")
    for i, win in enumerate(fill_windows(path)):
        walls = [w for w, _ in win]
        chunks = sum(c.get("#chunks_in", 0) for _, c in win)
        if chunks < 50:
            continue
        print(f"  fill {i}: {len(win)} frames / {sum(walls) / 1000:.1f} s, {chunks:.0f} chunks; wall p50 {cb.q(walls, 0.5):.2f} p99 {cb.q(walls, 0.99):.2f} max {max(walls):.1f}; "
              f">16.7 {sum(w > 16.7 for w in walls)} >25 {sum(w > 25 for w in walls)}")
        for w, c in sorted(win, key=lambda t: -t[0])[:3]:
            top = sorted(((v, k) for k, v in c.items() if not k.startswith("#") and not k.startswith("l_") and k != "cpu_total"), reverse=True)[:3]
            print(f"      wall {w:6.1f} cpu {c.get('cpu_total', 0):6.1f} chunks_in {c.get('#chunks_in', 0):.0f}  " + "  ".join(f"{k} {v:.1f}" for v, k in top))


def run_tp(a):
    cb.RESULTS.mkdir(parents=True, exist_ok=True)
    for view in map(int, a.views.split(",")):
        tag = f"{a.label}-tp-{view}-0"
        game = cb.WORK / f"game-{tag}"
        if game.exists():
            shutil.rmtree(game)
        pb.write_options(game, {"viewDistance": "0"})
        x, z = cb.spawn()
        shutil.copytree(cb.WORLD, game / "saves" / "bench")
        allow_commands(game / "saves" / "bench" / "level.dat")
        sc = cb.WORK / f"script-{tag}.txt"
        sc.write_text(tp_script(int(x), a.settle, a.jumps))
        frames = cb.RESULTS / f"{tag}.frames"
        if frames.exists():
            frames.unlink()
        cmd = cb.client_cmd(a.exe, game) + ["--do", "@" + str(sc), "--integrated", str(game / "saves" / "bench")]
        env = cb.env_for(cb.WORK / "none.txt", frames, view, [f"MC_INTEGRATED_VIEW={view}", "MC_SCRIPT_DEAD_OK=1", "MC_AUTO_RESPAWN=1", *a.env])
        env.pop("MC_BENCH_SPEC", None)
        cb.wait_idle()
        cb.run_client(cmd, env, cb.RESULTS / f"{tag}.log", game, a.timeout)
        shutil.rmtree(game, ignore_errors=True)
        print(f"{tag}:")
        tp_report(frames)


def run_one(a, mode, view, rnd):
    tag = f"{a.label}-{mode}-{view}-{rnd}"
    game = cb.WORK / f"game-{tag}"
    files = cb.WORK / f"files-{tag}"
    for d in (game, files):
        if d.exists():
            shutil.rmtree(d)
    pb.write_options(game, {"viewDistance": "0"})
    x, z = cb.spawn()
    sp = cb.WORK / f"spec-{tag}.txt"
    sp.write_text(fly_spec(x + (a.off if a.off is not None else -a.fly * a.speed / 2), z, a.warm, a.fly, a.speed))
    frames = cb.RESULTS / f"{tag}.frames"
    if frames.exists():
        frames.unlink()
    server = None
    log = cb.RESULTS / f"{tag}.log"
    extra = [kv for kv in a.env]
    try:
        cb.wait_idle()
        if mode == "sp":
            shutil.copytree(cb.WORLD, game / "saves" / "bench")
            cmd = cb.client_cmd(a.exe, game) + ["--integrated", str(game / "saves" / "bench")]
            env = cb.env_for(sp, frames, view, [f"MC_INTEGRATED_VIEW={view}", *extra])
        else:
            files.mkdir(parents=True)
            shutil.copytree(cb.WORLD, files / "world")
            (files / "server.properties").write_text(cb.SERVER_PROPS.format(port=cb.PORT, view=view))
            slog = open(cb.RESULTS / f"{tag}.server.log", "w", encoding="utf-8")
            server = bgproc.popen_background([a.serve, "--host", "127.0.0.1", "--port", str(cb.PORT), "--world", str(files / "world"), "--files", str(files),
                                              "--jar", str(s.GAME / "client.jar")], cwd=files, stdout=slog, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
            time.sleep(8)
            cmd = cb.client_cmd(a.exe, game) + ["--connect", f"127.0.0.1:{cb.PORT}"]
            env = cb.env_for(sp, frames, view, extra)
        cb.run_client(cmd, env, log, game, a.timeout)
    finally:
        if server is not None and server.poll() is None:
            server.kill()
            server.wait()
    for d in (game, files):
        if d.exists():
            shutil.rmtree(d, ignore_errors=True)
    if not frames.exists():
        print(f"{tag}: no frames - {log.read_text(errors='replace')[-800:]}")
        return None
    r = analyse(frames, a.warm, a.fly)
    print(f"{tag}: {fmt(r)}", flush=True)
    return r


def table(out, label):
    print(f"{label}: medians over the rounds (flight window)")
    print(f"{'mode':4} {'rd':>3} {'frames':>6} {'fly s':>6} {'chunks':>6} {'p50':>6} {'p99':>6} {'max':>6} {'>16.7':>6} {'>25':>5} {'>33':>5}")
    for (mode, view), rs in sorted(out.items()):
        med = lambda k: statistics.median(r[k] for r in rs)  # noqa: E731
        print(f"{mode:4} {view:3d} {med('frames'):6.0f} {med('secs'):6.1f} {med('chunks'):6.0f} {med('p50'):6.2f} {med('p99'):6.2f} {med('max'):6.1f} "
              f"{med('over16.7'):6.0f} {med('over25.0'):5.0f} {med('over33.4'):5.0f}")


def run(a):
    cb.RESULTS.mkdir(parents=True, exist_ok=True)
    out = {}
    for view in map(int, a.views.split(",")):
        for rnd in range(a.rounds):
            for mode in a.modes.split(","):
                r = run_one(a, mode, view, rnd + a.round_base)
                if r:
                    out.setdefault((mode, view), []).append(r)
    print()
    table(out, a.label)


def table_cmd(a):
    for label in a.labels:
        sub = {}
        for f in sorted(cb.RESULTS.glob(f"{label}-*.frames")):
            m = re.match(r"(.+)-(sp|ded)-(\d+)-(\d+)\.frames", f.name)
            r = analyse(f, a.warm, a.fly) if m else None
            if m and r:
                sub.setdefault((m.group(2), int(m.group(3))), []).append(r)
        table(sub, label)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    ft = sub.add_parser("fills", help="the fill times of a tp run's frame log (PERF-STREAM)")
    ft.add_argument("tag")
    tp = sub.add_parser("tp")
    tp.add_argument("--exe", required=True)
    tp.add_argument("--label", required=True)
    tp.add_argument("--views", default="12,16")
    tp.add_argument("--jumps", type=int, default=3)
    tp.add_argument("--settle", type=int, default=500)
    tp.add_argument("--timeout", type=int, default=900)
    tp.add_argument("--env", action="append", default=[])
    for name in ("run", "table", "spans"):
        p = sub.add_parser(name)
        p.add_argument("--warm", type=int, default=600)
        p.add_argument("--fly", type=int, default=300)
        if name == "run":
            p.add_argument("--exe", required=True)
            p.add_argument("--serve")
            p.add_argument("--label", required=True)
            p.add_argument("--modes", default="sp")
            p.add_argument("--views", default="12,16,24")
            p.add_argument("--rounds", type=int, default=1)
            p.add_argument("--round-base", type=int, default=0)
            p.add_argument("--speed", type=float, default=1.0)
            p.add_argument("--off", type=float, default=None, help="start x offset from the spawn (default: centred on it; the bench world is generated only +-240 blocks round it)")
            p.add_argument("--timeout", type=int, default=900)
            p.add_argument("--env", action="append", default=[], help="K=V for the client")
        elif name == "table":
            p.add_argument("labels", nargs="+")
        else:
            p.add_argument("tag")
            p.add_argument("--over", type=float, default=25.0)
    a = ap.parse_args()
    {"run": run, "table": table_cmd, "spans": spans, "tp": run_tp, "fills": lambda a: tp_report(cb.RESULTS / f"{a.tag}.frames")}[a.cmd](a)


if __name__ == "__main__":
    main()
