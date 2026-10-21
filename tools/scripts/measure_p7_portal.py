"""P7-1: how long does a creative player's walk into a lit nether portal take to show the Nether, on the ORIGINAL client and on the Rust client?

    python -I tools/scripts/measure_p7_portal.py [--clients original,rust,remote] [--runs N] [--shots MS] [--no-build] [--tag NAME]

One save (`tools/screens/build_world.py p7portal`: the lit portal at x 263..264, y 70..72, z 236, a creative level), the same options.txt, the same
window (854 x 480), the same script: `/tp` to (263.5, 70, 241.5), face north, forward for 40 ticks. One log row per drawn frame
(`tools/screens/p7/PortalWalk.java` for Mojang's client on its integrated server, `MC_PHASE_LOG` for ours): wall milliseconds, frame, screen
(game / download / screen), dimension, loaded columns, sections still to mesh, sections drawn (F3 `C:`), sections in the window, portalTime,
started flag, ticks, feet x y z.  `--clients`: `original` (Mojang's client + its integrated server), `rust` (our client + its integrated server),
`remote` (our client on `mc_serve`); `rust-vanilla` / `remote-vanilla`: the same with MC_INSTANT_TRAVEL=0 (vanilla's downloading screen).

The phases printed are relative to the first frame in which the player has moved (t = 0):
  contact   the first frame with portalTime > 0 (the client has felt the portal)
  nether    the first frame the client's world is the Nether's (dimension -1)
  screen    frames / ms with the "Downloading terrain" screen up
  first     the first Nether frame with a drawn section
  chunk50/90/100, draw50/90/100   when half / 90 % / all of the final number of loaded columns / drawn sections were there
Every client / server started is killed in a `finally`; each run has a hard timeout.
"""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import check_multiplayer as cm  # noqa: E402
import oracle as o  # noqa: E402
import screens as sc  # noqa: E402
import setup_reference as s  # noqa: E402
import testpar  # noqa: E402

ROOT = s.ROOT
OUT = Path(os.environ.get("MC_P7_OUT") or ROOT / "run" / "p7")
SRC = ROOT / "tools" / "screens" / "p7"
USER = "Oracle"
TP = (263.5, 70.0, 241.5)
HOLD = 40
RUN_TICKS = 700
OPTIONS = dict(sc.BASE_OPTIONS, particles="0")
HARD_TIMEOUT = 300


def build(args):
    if args.no_build:
        return
    env = testpar.cargo_env()
    subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server", "--features", "mc-server/perf-layer,client/perf-layer"],
                   cwd=ROOT, env=env, check=True)


def make_world():
    d = OUT / "world_src"
    shutil.rmtree(d, ignore_errors=True)
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "p7portal", str(d)], check=True)
    return d


def game_dir(tag, world=None):
    g = OUT / tag
    shutil.rmtree(g, ignore_errors=True)
    g.mkdir(parents=True)
    sc.write_options(g, OPTIONS)
    if world is not None:
        shutil.copytree(world, g / "saves" / "scene")
    return g


def kill_tree(p):
    if p.poll() is None:
        if os.name == "nt":
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        else:
            p.kill()


def compile_walk():
    classes = OUT / "walk-classes"
    shutil.rmtree(classes, ignore_errors=True)
    classes.mkdir(parents=True)
    o.nested_tiny()
    libs = [str(p) for p in s.library_jars()]
    subprocess.run([str(s.JDK8 / "bin" / "javac"), "-encoding", "UTF-8", "-nowarn", "-cp", os.pathsep.join([str(o.NAMED), *libs]), "-d", str(classes),
                    *(str(p) for p in sorted(SRC.glob("*.java")))], check=True)
    jar = OUT / "portalwalk-official.jar"
    o.remap_to_official(classes, [str(o.NAMED), *libs], jar)
    return os.pathsep.join([str(jar), str(s.GAME / "client.jar"), *libs])


def run_original(tag, world, cp, shots):
    g = game_dir(tag, world)
    scene = g / "scene.properties"
    scene.write_text("\n".join([f"save=scene", "seed=0", f"username={USER}", f"tp={TP[0]}:{TP[1]}:{TP[2]}", "yaw=180", "pitch=0", "start=60",
                                f"hold={HOLD}", f"run={RUN_TICKS}", f"shots={shots}", "width=854", "height=480"]) + "\n", encoding="utf-8")
    rows = g / "rows.txt"
    cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx1G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={o.NESTED_TINY}", "-cp", cp, "screens.PortalWalk",
           str(scene), str(g), str(s.ASSETS / "virtual" / "legacy"), str(rows)]
    log = (g / "client.log").open("w", encoding="utf-8")
    p = bgproc.popen_background(cmd, cwd=g, stdout=log, stderr=subprocess.STDOUT, text=True)
    try:
        p.wait(timeout=HARD_TIMEOUT)
    finally:
        kill_tree(p)
        log.close()
    if not rows.exists():
        raise SystemExit(f"{tag}: no rows (see {g / 'client.log'})")
    return rows


def rust_script():
    return "|".join(["wait:5", f"say:/tp {USER} {TP[0]} {TP[1]} {TP[2]}", "wait:20", "look:180,0", "wait:40", f"keys:f,{HOLD}", f"wait:{RUN_TICKS - HOLD - 60}", "quit"])


def run_rust(tag, world, remote, vanilla_screen):
    exe = ".exe" if os.name == "nt" else ""
    client = ROOT / "target" / "release" / f"mc-client{exe}"
    g = game_dir(tag)
    rows = g / "rows.txt"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    env = {**os.environ, "MC_PHASE_LOG": str(rows), "MC_NO_FOCUS": "1"}
    env.pop("MC_BG_FPS", None)
    env["MC_INSTANT_TRAVEL"] = "0" if vanilla_screen else "1"
    env.update(json.loads(os.environ.get("MC_P7_EXTRA_ENV", "{}")))  # e.g. {"MC_SHOT_AGES": "125:a.png,127:b.png"}: pictures at those game ages
    server = None
    try:
        if remote:
            work = g / "server"
            work.mkdir()
            shutil.copytree(world, work / "world")
            port = cm.free_port()
            server = cm.Proc([str(ROOT / "target" / "release" / f"mc_serve{exe}"), "--world", str(work / "world"), "--port", str(port), "--seed", "0", "--view", "10",
                              "--spawn-protection", "0"], g / "server.log", stdin=True)
            if not server.wait_for("Listening on", 120):
                raise SystemExit("mc_serve did not start")
            # (the console makes the player creative and an operator before the walk, as the level of the integrated game is)
            cmd = [str(client), "--jar", str(jar), "--gameDir", str(g), "--username", USER, "--no-tips", "--connect", f"127.0.0.1:{port}", "--do", rust_script()]
        else:
            shutil.copytree(world, g / "saves" / "scene")
            cmd = [str(client), "--jar", str(jar), "--gameDir", str(g), "--username", USER, "--no-tips", "--integrated", str(g / "saves" / "scene"), "--do",
                   rust_script()]
        cl = cm.Proc(cmd, g / "client.log", stdin=remote, env=env)
        try:
            if remote:
                if not server.wait_for(f"{USER} [", 120):
                    raise SystemExit("the client never logged in")
                time.sleep(1.0)
                server.send(f"gamemode 1 {USER}")
                server.send(f"op {USER}")
            end = time.time() + HARD_TIMEOUT
            while cl.p.poll() is None and time.time() < end:
                time.sleep(0.3)
        finally:
            cl.stop()
    finally:
        if server is not None:
            server.stop()
    if not rows.exists():
        raise SystemExit(f"{tag}: no rows (see {g / 'client.log'})")
    return rows


def parse(rows):
    out = []
    for line in Path(rows).read_text().splitlines():
        f = line.split()
        if len(f) < 14:
            continue
        out.append(dict(t=float(f[0]), frame=int(f[1]), screen=f[2], dim=int(f[3]), chunks=int(f[4]), dirty=int(f[5]), compiled=int(f[6]), total=int(f[7]),
                        portal=float(f[8]), started=int(f[9]), age=int(f[10]), x=float(f[11]), y=float(f[12]), z=float(f[13])))
    return out


def first(rs, pred, after=0.0):
    for r in rs:
        if r["t"] >= after and pred(r):
            return r
    return None


def phases(rs):
    """The named phases of one run, in ms after the first frame in which the player has moved."""
    z0 = first(rs, lambda r: r["z"] > 0)["z"] if rs else 0
    moved = first(rs, lambda r: r["z"] < TP[2] - 0.01 and r["dim"] == 0)
    if moved is None:
        return None
    t0 = moved["t"]
    rel = lambda r: None if r is None else round(r["t"] - t0)
    contact = first(rs, lambda r: r["portal"] > 0 and r["dim"] == 0)
    nether = first(rs, lambda r: r["dim"] == -1)
    res = {"frames": len(rs), "contact": rel(contact), "nether": rel(nether)}
    dl = [r for r in rs if r["screen"] == "download" and r["t"] >= t0]
    res["screen_frames"] = len(dl)
    res["screen_ms"] = round(dl[-1]["t"] - dl[0]["t"]) if dl else 0
    if nether is not None:
        ns = [r for r in rs if r["dim"] == -1]
        res["first_draw"] = rel(first(ns, lambda r: r["compiled"] > 0))
        fin = ns[-1]
        for k, name in (("chunks", "chunk"), ("compiled", "draw")):
            top = max(r[k] for r in ns)
            for pc in (50, 90, 100):
                r = first(ns, lambda r, k=k, top=top, pc=pc: r[k] * 100 >= top * pc)
                res[f"{name}{pc}"] = rel(r)
            res[f"{name}_final"] = top
        res["pre_gap_ms"] = round(nether["t"] - first(rs, lambda r: r["dim"] == 0 and r["t"] >= (contact or moved)["t"])["t"]) if contact else None
        # the longest frame (stall) between the portal contact and the last Nether frame
        stall = max((b["t"] - a["t"], a["t"] - t0) for a, b in zip(rs, rs[1:]) if a["t"] >= (contact or moved)["t"] and a["t"] <= ns[-1]["t"])
        res["longest_frame_ms"] = round(stall[0])
        res["longest_frame_at"] = round(stall[1])
    return res


def table(results):
    keys = ["contact", "nether", "screen_frames", "screen_ms", "first_draw", "chunk50", "chunk90", "chunk100", "chunk_final", "draw50", "draw90", "draw100",
            "draw_final", "longest_frame_ms", "longest_frame_at", "frames"]
    names = list(results)
    print(f"{'phase (ms after the first step)':34}" + "".join(f"{n:>16}" for n in names))
    for k in keys:
        row = []
        for n in names:
            vals = [r.get(k) for r in results[n] if r and r.get(k) is not None]
            row.append(f"{statistics.median(vals):>16.0f}" if vals else f"{'-':>16}")
        print(f"{k:34}" + "".join(row))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--clients", default="original,rust,rust-vanilla,remote,remote-vanilla")
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("--shots", type=int, default=0, help="original client only: a picture every N ms (half size) into <run>/shots")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--tag", default="")
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    build(a)
    world = make_world()
    wanted = a.clients.split(",")
    cp = compile_walk() if "original" in wanted else None
    results = {n: [] for n in wanted}
    for i in range(a.runs):
        for n in wanted:
            tag = f"{n}{a.tag}-{i}"
            if n == "original":
                rows = run_original(tag, world, cp, a.shots)
            else:
                rows = run_rust(tag, world, n.startswith("remote"), n.endswith("-vanilla"))
            ph = phases(parse(rows))
            print(f"{tag}: {json.dumps(ph)}")
            results[n].append(ph)
    table(results)


if __name__ == "__main__":
    main()
