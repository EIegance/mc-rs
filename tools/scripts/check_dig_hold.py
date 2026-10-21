"""DIGHOLD (playtest 2026-10-21): the left button over blocks with an instant break time (tall grass, dandelions, torches), tick by tick, the
ORIGINAL client against the Rust client (GPU job: run it on the PC).

    python -I tools/scripts/check_dig_hold.py [--cases a,b] [--recapture] [--no-build] [--list]

Same method as check_p8_6_inside.py (SceneShot `sim=` scenes of the original, `--do` scripts of the port, each on its own integrated server in the
saved world `dighold` / `dighold_creative`): the player stands level with a row of the plants (a ledge of grass, top y 5) and the left button is
pressed / held per tick: SceneShot's `simattack=<tick>:<hold>,<click>` (the attack key held from the tick on, a click of it in the tick) and the
port's `act:...../lmb=<hold>,<click>`. What is compared per tick is the watched cells of the row and the arm swing (`attackAnimationProgress`);
the report also names how many blocks went in each tick. As in check_p8_6_inside.py a click is made at the START of the original's tick k+1
and in the port between the ticks k and k+1: the port's line k is compared with the original's line k+1.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
import check_p8_6_inside as h  # noqa: E402
import screens  # noqa: E402

SCENES = h.SCENES
WORK = ROOT / "run" / "dighold"
OX, OZ, EYE = h.OX, h.OZ, h.EYE
NAME = h.NAME
BASE = 100
ROWS = {"grass": (OZ + 8, 0.0), "flower": (OZ + 12, 3.0), "torch": (OZ + 16, 3.0)}
CELLS = 8  # the watched cells of a row (x 264 ..); 4 or 5 are in the 4.5 blocks of survival reach from x 263.5

BUILT = set()


def pattern(down, click_first=True):
    """The (hold, click) of every tick: 3 idle, `down` ticks with the button held (the click in the first), 8 idle."""
    out = [(0, 0)] * 3
    out += [(1, 1 if (click_first and k == 0) else 0) for k in range(down)]
    return out + [(0, 0)] * 8


def clicks(n, gap):
    """n clicks (each one tick pressed) `gap` ticks apart."""
    out = [(0, 0)] * 3
    for _ in range(n):
        out += [(1, 1)] + [(0, 0)] * gap
    return out + [(0, 0)] * 8


def make_cases():
    cases = {}
    for row in ROWS:
        for mode, world in (("", "dighold"), ("_creative", "dighold_creative")):
            cases[f"{row}{mode}_tap"] = (world, row, pattern(1))
            cases[f"{row}{mode}_tap3"] = (world, row, pattern(3))
            cases[f"{row}{mode}_hold12"] = (world, row, pattern(12))
        cases[f"{row}_clicks"] = ("dighold", row, clicks(5, 1))
        cases[f"{row}_holdnoclick"] = ("dighold", row, pattern(8, click_first=False))
    return cases


CASES = make_cases()


def pin_of(row):
    z, pitch = ROWS[row]
    return (OX + 23.5, EYE, z + 0.5, -90.0, pitch, 0)


def watch_of(row):
    z = ROWS[row][0]
    return [(OX + 24 + k, 5, z) for k in range(CELLS)]


def scene_text(name):
    world, row, sched = CASES[name]
    n = len(sched)
    attack = ";".join(f"{k}:{hd},{cl}" for k, (hd, cl) in enumerate(sched, 1))
    x, y, z, yaw, pitch, _ = pin_of(row)
    lines = [
        f"# DIGHOLD (check_dig_hold.py): {name}, {n} live ticks of scripted input; generated, do not edit",
        f"username={NAME}", f"world={world}", "seed=1", f"x={x}", f"y={y}", f"z={z}", f"yaw={yaw}", f"pitch={pitch}",
        "tpfeet=1", "time=6000", "weather=clear", f"wait={BASE + n + 30}", "partial=0.5", f"sim={BASE}", "simlive=1",
        f"simkeys=1:", f"simlook=1:{h.f(yaw)},{h.f(pitch)}", "simuse=1:0", f"simattack={attack}", f"simfreeze={n}",
        "simwatch=" + ";".join(f"{a}:{b}:{c}" for a, b, c in watch_of(row)),
    ]
    return "\n".join(lines) + "\n"


def port_script(name):
    world, row, sched = CASES[name]
    pin = pin_of(row)
    steps = [f"say:/tp {NAME} {pin[0]} {round(pin[1] - 1.62, 6)} {pin[2]}", "untiltp:2"]
    n = len(sched)
    for k, (kk, _) in enumerate(sched, 1):
        nxt = sched[k] if k < n else (0, 0)
        a = f"act:/{pin[3]}/{pin[4]}/0/lmb={nxt[0]},{nxt[1]}"
        if k == 1:
            a = f"act:/{pin[3]}/{pin[4]}/0/pin={pin[0]},{pin[1]},{pin[2]},{pin[3]},{pin[4]},0/lmb={nxt[0]},{nxt[1]}"
        steps.append(a)
    steps += ["wait:5", "quit"]
    return steps


def parse(log, port):
    out, k = {}, 0
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if port:
            if line.startswith("[client] step: act:"):
                k += 1
                continue
            if k and line.startswith("[p86]") and k not in out:
                out[k] = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
        elif line.startswith("SIM s="):
            d = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
            out[int(d["s"])] = d
    return out


def gone(watch):
    """The number of watched cells that are air."""
    return sum(1 for c in watch.split(",") if c and c.endswith("=0/0"))


def compare(name, v, p):
    n = min(max(v, default=0) - 1, max(p, default=0))
    if n <= 0:
        return False, [f"{name}: NO TICKS (original {len(v)}, port {len(p)})"]
    bad, lines, vseq, pseq = 0, [], [], []
    last_v = last_p = 0
    for k in range(1, n + 1):
        vd, pd = v[k + 1], p[k]
        gv, gp = gone(vd.get("watch", "")), gone(pd.get("watch", ""))
        vseq.append(gv - last_v)
        pseq.append(gp - last_p)
        last_v, last_p = gv, gp
        for fld in ("watch", "swing"):
            a, b = vd.get(fld), pd.get(fld)
            fa, fb = h.fl(a), h.fl(b)
            same = a == b or (isinstance(fa, float) and isinstance(fb, float) and abs(fa - fb) < 1e-6)
            if not same:
                bad += 1
                if bad <= 6:
                    lines.append(f"  tick {k + 1} {fld}: original {a} port(tick {k}) {b}")
    ok = bad == 0
    vs = "".join(str(x) for x in vseq)
    ps = "".join(str(x) for x in pseq)
    head = f"{name}: {n} ticks, {bad} differences, blocks gone per tick: original {vs} port {ps}" + ("" if ok else "  <- FAIL")
    return ok, [head] + lines


def vanilla_log(name, recapture):
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / f"digh_{name}" / "client.log"
        if log.exists() and not recapture:
            return log
    return None


def run_port(name):
    world, row, sched = CASES[name]
    work = WORK / name
    shutil.rmtree(work, ignore_errors=True)
    game = work / "game"
    screens.write_options(game, dict(screens.BASE_OPTIONS))
    built = WORK / "worlds" / world
    if world not in BUILT:
        BUILT.add(world)
        shutil.rmtree(built, ignore_errors=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), world, str(built)], check=True)
    shutil.copytree(built, game / "saves" / world)
    script = work / "script.txt"
    script.write_text("\n".join(port_script(name)))
    log = work / "port.log"
    cmd = [str(h.EXE), "--jar", str(h.JAR), "--gameDir", str(game), "--username", NAME, "--no-tips", "--do", "@" + str(script), "--open", f"play:{world}"]
    watch = ";".join(f"{a}:{b}:{c}" for a, b, c in watch_of(row))
    env = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_P86="1", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS="60", MC_TRACE_P86_WATCH=watch)
    with open(log, "w") as fh:
        p = bgproc.popen_background(cmd, stdout=fh, stderr=subprocess.STDOUT, env=env, cwd=ROOT)
        try:
            p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            print(f"[dighold] {name}: the port client timed out")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    return log


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cases", default=",".join(CASES))
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    a = ap.parse_args()
    names = [c for c in a.cases.split(",") if c]
    for n in names:
        (SCENES / f"digh_{n}.txt").write_text(scene_text(n), encoding="utf-8")
    if a.gen or a.list:
        return 0
    todo = [n for n in names if vanilla_log(n, a.recapture) is None]
    if todo:
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", "3", *[f"digh_{n}" for n in todo]], cwd=ROOT, check=True, timeout=3600)
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    bad = []
    for n in names:
        v = parse(vanilla_log(n, False), False)
        ok, lines = compare(n, v, parse(run_port(n), True))
        print("\n".join(lines), flush=True)
        if not ok:
            bad.append(n)
    if bad:
        print(f"DIGHOLD FAILED: {', '.join(bad)}")
        return 1
    print("DIGHOLD: every case identical tick for tick")
    return 0


if __name__ == "__main__":
    sys.exit(main())
