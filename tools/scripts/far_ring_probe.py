"""Far ring probe (SRV-RD): a dedicated server on 127.0.0.1 with view-distance 10 and an explored world, one Vulkan client at render distance N,
with the far ring on (`max-lod-render-distance`) and off.

    python -I tools/scripts/far_ring_probe.py prep [--root CHECKOUT]
    python -I tools/scripts/far_ring_probe.py run TAG --rd 24 --far on|off [--root CHECKOUT]
    python -I tools/scripts/far_ring_probe.py report TAG [TAG ...]

`prep` explores an 81 x 81 chunk square round the origin (the server generates it, view 10, a scripted client teleports over a grid) and
keeps the saved world as WORK/world0 (a 4 x 4 grid of teleports 20 chunks apart: no holes inside 40 chunks). `run` copies it, starts `mc_serve` (MC_TICKSTAT) and the client in the background (bgproc, no focus), waits
for the far ring to arrive, turns the camera for a few seconds and stops. `report` prints, per run: server tick mean / worst p99 / max over the
windows with a player, the seconds from the join until 50 / 90 / 99 % of the columns arrived, and the client frame times after the fill.
Needs `target/release/mc-client.exe` and `mc_serve.exe` of CHECKOUT (a package_personal.py --no-bump build).
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402

WORK = Path(os.environ.get("MC_FARRING_DIR", "U:/mcwt/far-ring-probe"))
PORT = 25777


def exes(a):
    root = Path(a.root) if a.root else HERE.parents[1]
    return root / "target" / "release" / "mc-client.exe", root / "target" / "release" / "mc_serve.exe", root / "vendor-private" / "1.6.4" / "client.jar"


def start_server(a, files, far_max, view):
    client, server, jar = exes(a)
    props = f"online-mode=false\nserver-ip=127.0.0.1\nserver-port={PORT}\nlevel-name=world\nview-distance={view}\nmax-lod-render-distance={far_max}\n"
    (files / "server.properties").write_text(props)
    (files / "ops.txt").write_text("Bench\n")
    out = open(files / "server.out", "w", encoding="utf-8")
    env = dict(os.environ, MC_TICKSTAT="2")
    p = bgproc.popen_game([str(server), "--world", str(files / "world"), "--files", str(files), "--host", "127.0.0.1", "--port", str(PORT), "--view", str(view),
                          "--op", "Bench", "--jar", str(jar)], cwd=files, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.PIPE, env=env)
    return p, out


def stop_server(p, out):
    try:
        p.stdin.write(b"stop\n")
        p.stdin.flush()
        p.wait(timeout=60)
    except Exception:
        p.kill()
        p.wait()
    out.close()


def start_client(a, game, script, log, rd, tag):
    client, server, jar = exes(a)
    game.mkdir(parents=True, exist_ok=True)
    opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "difficulty": "1", "fpsLimit": "0"}
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
    sc = game.parent / f"script-{tag}.txt"
    sc.write_text(script)
    cmd = [str(client), "--jar", str(jar), "--gameDir", str(game), "--username", "Bench", "--no-tips", "--width", "854", "--height", "480", "--do", "@" + str(sc),
           "--connect", f"127.0.0.1:{PORT}"]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_MESH_ORDER_LOG=str(log), MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1", MC_GFX_RENDERER="vulkan", MC_GFX_RENDER_DISTANCE=str(rd))
    lf = open(game.parent / f"{tag}.client.out", "w", encoding="utf-8")
    return bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT), lf


def prep(a):
    WORK.mkdir(parents=True, exist_ok=True)
    files = WORK / "files-prep"
    if files.exists():
        shutil.rmtree(files)
    files.mkdir(parents=True)
    (files / "world").mkdir()
    steps = ["wait:100", "say:/gamerule doDaylightCycle false", "say:/gamerule doMobSpawning false", "say:/gamemode 1", "wait:2"]
    for gx in (-30, -10, 10, 30):
        for gz in (-30, -10, 10, 30):
            steps += [f"say:/tp Bench {gx * 16 + 8.5} 120 {gz * 16 + 8.5}", f"wait:{a.settle}"]
    steps += ["say:/tp Bench 8.5 120 8.5", f"wait:{a.settle}", "quit"]
    p, out = start_server(a, files, 0, 10)
    time.sleep(a.server_wait)
    cp, lf = start_client(a, WORK / "game-prep", "|".join(steps), WORK / "prep.log", 8, "prep")
    try:
        cp.wait(timeout=a.timeout)
    finally:
        if cp.poll() is None:
            cp.kill()
            cp.wait()
        lf.close()
        stop_server(p, out)
    dst = WORK / "world0"
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(files / "world", dst)
    print(f"prep: world0 saved ({sum(f.stat().st_size for f in dst.rglob('*') if f.is_file()) / 1e6:.0f} MB)")


def run(a):
    WORK.mkdir(parents=True, exist_ok=True)
    files = WORK / f"files-{a.tag}"
    if files.exists():
        shutil.rmtree(files)
    files.mkdir(parents=True)
    shutil.copytree(WORK / "world0", files / "world")
    game = WORK / f"game-{a.tag}"
    if game.exists():
        shutil.rmtree(game)
    far_max = a.max_lod if a.far == "on" else 0
    spin = []
    for yaw in (90, 180, 270, 0):
        spin += [f"look:{yaw},0", "wait:30"]
    shot = ["say:/tp Bench 8.5 125.5 8.5", "look:90,22", "wait:4", f"shot:{a.shot}", "wait:20"] if a.shot else []
    script = "|".join(["wait:100", "say:/gamemode 1", "say:/tp Bench 8.5 200.5 8.5"] + [f"wait:{a.fill}"] + shot + spin + spin + ["quit"])
    log = WORK / f"{a.tag}.log"
    p, out = start_server(a, files, far_max, a.view)
    time.sleep(a.server_wait)
    cp, lf = start_client(a, game, script, log, a.rd, a.tag)
    t0 = time.time()
    try:
        cp.wait(timeout=a.timeout)
    finally:
        if cp.poll() is None:
            cp.kill()
            cp.wait()
        lf.close()
        stop_server(p, out)
    shutil.copyfile(files / "server.out", WORK / f"{a.tag}.server.out")
    print(f"{a.tag}: run in {time.time() - t0:.0f} s")


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, int(len(v) * q))] if v else float("nan")


def report(a):
    rows = []
    for tag in a.tags:
        arr, frames = {}, []
        m = re.search(r"rd(\d+)", tag)
        rd = int(m.group(1)) if m else 99
        for line in (WORK / f"{tag}.log").read_text().splitlines():
            p = line.split()
            # (only columns inside the window of the render distance round the start chunk (0, 0): a dirty mark on a column beyond it is not an arrival)
            if len(p) >= 4 and p[1] == "a" and max(abs(int(p[2])), abs(int(p[3]))) <= rd:
                arr.setdefault((int(p[2]), int(p[3])), float(p[0]))
            elif len(p) >= 3 and p[1] == "f":
                frames.append((float(p[0]), float(p[2])))
        ts = sorted(arr.values())
        t_join = ts[0] if ts else 0.0
        n = len(ts)
        at = lambda q: (ts[min(n - 1, int(n * q))] - t_join) / 1000 if ts else float("nan")
        t_done = ts[-1] if ts else 0.0
        steady = [ms for t, ms in frames if t > t_done + 2000]
        fill = [ms for t, ms in frames if t_join <= t <= t_done]
        ticks, worst99, mx, n_ticks = 0.0, 0.0, 0.0, 0
        early, early_n, early_p99 = 0.0, 0, 0.0  # the first 10 windows (20 s) with a player: the ring is filling
        windows = 0
        for line in (WORK / f"{tag}.server.out").read_text(errors="replace").splitlines():
            m = re.search(r"\[tickstat\] (\d+) ticks, mean ([\d.]+) ms, p95 ([\d.]+) ms, p99 ([\d.]+) ms, max ([\d.]+) ms; (\d+) players", line)
            if m and int(m.group(6)) >= 1:
                k = int(m.group(1))
                ticks += float(m.group(2)) * k
                n_ticks += k
                windows += 1
                if windows <= 10:
                    early += float(m.group(2)) * k
                    early_n += k
                    early_p99 = max(early_p99, float(m.group(4)))
                worst99 = max(worst99, float(m.group(4)))
                mx = max(mx, float(m.group(5)))
        mean = ticks / n_ticks if n_ticks else float("nan")
        mean_early = early / early_n if early_n else float("nan")
        fps = 1000.0 * len(steady) / sum(steady) if steady else float("nan")
        print(f"{tag}: columns {n}; arrived 50/90/99 %: {at(0.5):.1f} / {at(0.9):.1f} / {at(0.99):.1f} s, last {(t_done - t_join) / 1000:.1f} s; "
              f"server tick mean {mean:.2f} ms (first 20 s {mean_early:.2f}, p99 {early_p99:.1f}), worst-window p99 {worst99:.2f} ms, max {mx:.1f} ms ({n_ticks} ticks); "
              f"client after fill: {fps:.0f} fps, p99 {pct(steady, 0.99):.1f} ms ({len(steady)} frames); during fill p99 {pct(fill, 0.99):.1f} ms")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("prep", "run"):
        s = sub.add_parser(name)
        s.add_argument("--root")
        s.add_argument("--server-wait", type=float, default=25)
        s.add_argument("--timeout", type=int, default=900)
        if name == "prep":
            s.add_argument("--settle", type=int, default=400)
        else:
            s.add_argument("tag")
            s.add_argument("--rd", type=int, default=24)
            s.add_argument("--far", choices=("on", "off"), default="on")
            s.add_argument("--view", type=int, default=10)
            s.add_argument("--max-lod", type=int, default=40)
            s.add_argument("--shot", help="a screenshot of the filled ring (looking east) goes here")
            s.add_argument("--fill", type=int, default=800, help="ticks to wait for the ring after the join")
    r = sub.add_parser("report")
    r.add_argument("tags", nargs="+")
    a = ap.parse_args()
    {"prep": prep, "run": run, "report": report}[a.cmd](a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
