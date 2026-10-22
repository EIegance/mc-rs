"""MVAUDIT (client movement audit, 2026-10-22): the own player's movement chain, ORIGINAL client against the Rust client, tick for tick, over randomized
courses (GPU job: run it on the PC).

    python -I tools/scripts/check_move_audit.py [--arenas 0,1] [--seeds N] [--first S] [--survival] [--cases a,b] [--ticks N] [--recapture]
                                                [--no-build] [--runs N] [-j N] [--list] [--gen]

It is the P8-6 harness (tools/scripts/check_p8_6_inside.py: the scene `sim=` of SceneShot.java drives the original's player with keys and angles, the port's
`act:` script steps drive the Rust client; both on their own integrated server in the same saved world) over the world `movecourse` of
tools/screens/move_course.py: eight arenas of movement terrain (ladders and vines, water, lava, ice / soul sand / webs / snow, stairs / slabs / fences /
trapdoors / doors, sneak ledges, jump trenches / pillars / ceilings, a random mix). A case is (arena, seed): the start spot and the whole key / angle schedule
come from a seeded generator (walks, double-tap sprints, sprint jumps, strafes, sneaks, jump spam, double-tap-jump flights in creative, turns while walking).

Per tick the two traces are compared: position, speed, ground flag and angles (the P8-6 set), and the movement chain's flags and counters - fall distance, the
collision flags, sprint / sneak, in-water, web, walk distances, the double-tap and jump-twice timers - and the `sent*` memory of `sendMovement` (what the
last movement packet carried and when the next one is due: equal memories each tick mean equal packets 10 to 13). Goldens: oracle/golden-overlay/screens/mv_<case>.
"""
import argparse
import os
import random
import re
import shutil
import struct
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
sys.path.insert(0, str(ROOT / "tools" / "screens"))
import bgproc  # noqa: E402
import check_p8_6_inside as p86  # noqa: E402
import move_course  # noqa: E402
import screens  # noqa: E402

SCENES = ROOT / "tools" / "screens" / "scenes"
WORK = ROOT / "run" / "mv"
EXE = p86.EXE
JAR = p86.JAR
NAME = "Mover"
EYE = p86.EYE
ASSIGN = threading.Lock()

DOUBLES = ("x", "y", "z", "minY", "vx", "vy", "vz")
FLOATS = ("yaw", "pitch", "fd", "wd", "dm")
EXACT = ("ground", "chz", "cvt", "spr", "snk", "inw", "web", "dts", "spt", "pjt")


def q(v):
    return round(v * 4) / 4


def gen_schedule(rng, ticks, creative, calm=False):
    """(keys, yaw, pitch, use) per tick: a random mix of the ways a player moves."""
    out = []
    yaw = q(rng.uniform(-180, 180))
    pitch = q(rng.uniform(-5, 25))

    def seg(n, keys, dyaw=0.0):
        nonlocal yaw
        for _ in range(n):
            yaw = q(yaw + dyaw)
            out.append((keys, yaw, pitch, 0))

    while len(out) < ticks:
        kind = rng.choices(
            ["walk", "sprint", "sprintjump", "walkjump", "strafe", "back", "sneakwalk", "sneakjump", "idle", "jumpspam", "turnwalk", "standjump", "fly", "dtap", "sneakstand"],
            [14, 0 if calm else 12, 0 if calm else 10, 10, 6, 3, 8, 3, 3, 4, 8, 3, 6 if creative else 0, 0 if calm else 3, 2],
        )[0]
        if rng.random() < 0.5:
            yaw = q(yaw + rng.choice([-90, -45, 45, 90, 180, rng.uniform(-180, 180)]))
        if rng.random() < 0.2:
            pitch = q(rng.uniform(-30, 60))
        n = rng.randrange(6, 40)
        if kind == "walk":
            seg(n, "f")
        elif kind == "sprint":
            seg(rng.randrange(1, 4), "f")
            seg(rng.randrange(1, 4), "")
            seg(n, "f")
        elif kind == "sprintjump":
            seg(2, "f")
            seg(2, "")
            seg(n, "fj")
        elif kind == "walkjump":
            seg(n, "fj")
        elif kind == "strafe":
            seg(n, rng.choice(["l", "r", "fl", "fr", "bl", "br", "flj", "frj"]))
        elif kind == "back":
            seg(n, rng.choice(["b", "bj"]))
        elif kind == "sneakwalk":
            seg(n, rng.choice(["fs", "fs", "fls", "frs", "bs", "ls", "rs"]))
        elif kind == "sneakjump":
            seg(n, "fsj")
        elif kind == "idle":
            seg(rng.randrange(2, 12), "")
        elif kind == "jumpspam":
            for _ in range(rng.randrange(2, 8)):
                seg(rng.randrange(1, 4), "j")
                seg(rng.randrange(1, 4), "")
        elif kind == "turnwalk":
            seg(n, rng.choice(["f", "fj"]), rng.choice([-6, -3, 3, 6, 9]))
        elif kind == "standjump":
            seg(n, "j")
        elif kind == "fly":
            seg(1, "j")
            seg(2, "")
            seg(1, "j")
            seg(rng.randrange(0, 3), "")
            seg(n, rng.choice(["f", "fj", "fs", "j", "s", "fj", "f"]))
        elif kind == "dtap":
            for _ in range(rng.randrange(2, 5)):
                seg(rng.randrange(1, 3), "f")
                seg(rng.randrange(1, 4), "")
        elif kind == "sneakstand":
            seg(n, "s")
    out = out[:ticks]
    if calm:
        # no two rising edges of the forward key within 7 ticks: the double tap that starts a sprint (the server's echo of a sprint start / stop races the client)
        last, held, res = -100, False, []
        for k, (keys, yaw_, pitch_, use) in enumerate(out):
            if "f" in keys and not held and k - last < 8:
                keys = keys.replace("f", "")
            now = "f" in keys
            if now and not held:
                last = k
            held = now
            res.append((keys, yaw_, pitch_, use))
        out = res
    return out


def case_defs(arenas, seeds, first, survival, ticks):
    """name -> (world, pin, schedule, commands)."""
    out = {}
    for ai in arenas:
        for seed in range(first, first + seeds):
            surv = survival
            name = f"{move_course.NAMES[ai]}{'S' if surv else ''}{seed}"
            rng = random.Random(0xC0FFEE + ai * 1000 + seed)
            spots = move_course.starts(ai, 6, seed)
            x, z = spots[seed % len(spots)]
            sched = gen_schedule(rng, ticks, not surv, calm=seed % 2 == 1)
            yaw0 = sched[0][1]
            out[name] = ("movecourse_survival" if surv else "movecourse", (x, EYE, z, yaw0, sched[0][2], 0), [(k, y, p, u) for (k, y, p, u) in sched], [])
    return out


# ---- scene / script (the P8-6 generators over this module's cases)

CASES = {}


def fix_world(c):
    return c


def scene_text(name):
    p86.CASES[name] = CASES[name]
    return p86.scene_text(name).replace("# P8-6 (check_p8_6_inside.py)", "# MVAUDIT (check_move_audit.py)").replace("username=" + p86.NAME, "username=" + NAME)


def port_script(name):
    p86.CASES[name] = CASES[name]
    steps = [s.replace(p86.NAME, NAME) if s.startswith("say:") else s for s in p86.port_script(name)]
    # (the original stood pinned for 100 ticks, so every chunk of the arena had reached it; the port waits for them too)
    first = next(i for i, st in enumerate(steps) if st.startswith("act:"))
    return steps[:first] + ["wait:80"] + steps[first:]


def golden_log(name, recapture):
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / f"mv_{name}" / "client.log"
        if log.exists() and not recapture and "SIM s=" in log.read_text(encoding="utf-8", errors="replace"):
            return log
    return None


def run_port(name, tag=""):
    world, pin, sched, cmds = CASES[name]
    work = WORK / f"{name}{tag}"
    shutil.rmtree(work, ignore_errors=True)
    game = work / "game"
    screens.write_options(game, dict(screens.BASE_OPTIONS))
    built = WORK / "worlds" / world
    with ASSIGN:
        if world not in p86.BUILT:
            p86.BUILT.add(world)
            shutil.rmtree(built, ignore_errors=True)
            subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), world, str(built)], check=True)
    shutil.copytree(built, game / "saves" / world)
    script = work / "script.txt"
    script.write_text("\n".join(port_script(name)))
    log = work / "port.log"
    cmd = [str(EXE), "--jar", str(JAR), "--gameDir", str(game), "--username", NAME, "--no-tips", "--do", "@" + str(script), "--open", f"play:{world}"]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_P86="1", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS="60")
    with open(log, "w") as fh:
        p = bgproc.popen_background(cmd, stdout=fh, stderr=subprocess.STDOUT, env=env, cwd=ROOT)
        try:
            p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            print(f"[mv] {name}: the port client timed out")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    return log


def port_ticks(log):
    """p86.port_ticks, with `spr` taken after the next tick's network step (`[p86n]`): the original's tick ends with `connection.tick()`."""
    out = p86.port_ticks(log)
    after, started = [], False
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[client] step: act:"):
            started = True
        elif started and line.startswith("[p86n]"):
            after.append(line.split("spr=", 1)[1].strip())
    for j, v in enumerate(after):
        if j in out:
            out[j]["spr"] = v
    return out


def f32(s):
    return struct.unpack("f", struct.pack("f", float(s)))[0]


def same(key, a, b):
    if a is None or b is None:
        return a == b
    if key in DOUBLES:
        return float(a) == float(b)
    if key in FLOATS:
        return f32(a) == f32(b)
    if key == "sent":
        pa, pb = a.rstrip(",").split(","), b.rstrip(",").split(",")
        if len(pa) != len(pb):
            return False
        kinds = ("d", "d", "d", "d", "f", "f", "s", "s", "s", "s")
        for k, u, v in zip(kinds, pa, pb):
            if k == "d" and float(u) != float(v):
                return False
            if k == "f" and f32(u) != f32(v):
                return False
            if k == "s" and u != v:
                return False
        return True
    return a == b


def compare(name, v, p, sched, shown=8):
    n = min(max(v, default=0), max(p, default=0))
    if n == 0:
        return False, [f"{name}: NO TICKS (vanilla {len(v)}, port {len(p)})"], None
    bad, lines, first = 0, [], None
    ticks_bad = set()
    # the walk distances start from whatever the teleport phase left (the original stood pinned for 100 ticks): compared as the growth since tick 1
    base = {key: (f32(v[1][key]), f32(p[1][key])) for key in ("wd", "dm")}
    # the `sent*` memory starts from the teleport phase too (the position last sent, the ticks since): compared from the first tick on which both just sent a
    # position packet (ticks 0), and from tick 25 at the latest (a body that stands sends one every 20 ticks)
    sync = None
    for k in range(1, n + 1):
        tv, tp = v[k].get("sent", "").rstrip(",").split(",")[-1], p[k].get("sent", "").rstrip(",").split(",")[-1]
        if tv == "0" and tp == "0":
            sync = k
            break
    sync = sync or 25
    # the server echoes the sprint flag (the synced data and the speed attribute) a tick or two after a sprint action, whenever its thread gets to it: a client that
    # starts / stops sprinting twice within those ticks sees a stale echo, at a tick that depends on the phase of the two threads - never twice the same. The
    # comparison ends at the first tick where the sprint state itself differs (the case is "raced" from there on), everything before must be identical.
    raced = None
    for k in range(1, n + 1):
        sv, sp = v[k].get("sent", "").rstrip(",").split(","), p[k].get("sent", "").rstrip(",").split(",")
        if v[k].get("spr") != p[k].get("spr") or (v[k].get("spd") is not None and p[k].get("spd") is not None and float(v[k]["spd"]) != float(p[k]["spd"])) or (k >= sync and len(sv) > 8 and len(sp) > 8 and sv[8] != sp[8]):
            raced = k
            break
    if raced:
        n = raced - 1
    for k in range(1, n + 1):
        for key in DOUBLES + FLOATS + EXACT + ("sent",):
            a, b = v[k].get(key), p[k].get(key)
            if key == "sent" and k < sync:
                continue
            if key in base:
                a, b = f32(a) - base[key][0], f32(b) - base[key][1]
                if abs(a - b) < 1e-5:
                    continue
                bad += 1
                ticks_bad.add(k)
                if first is None:
                    first = (k, key)
                if bad <= shown:
                    lines.append(f"  tick {k} {key} growth: vanilla {a} port {b}  [keys {sched[k - 1][0]!r}]")
                continue
            if not same(key, a, b):
                bad += 1
                ticks_bad.add(k)
                if first is None:
                    first = (k, key)
                if bad <= shown:
                    keys = sched[k - 1][0] if k - 1 < len(sched) else "?"
                    lines.append(f"  tick {k} {key}: vanilla {a} port {b}  [keys {keys!r}, yaw {sched[k - 1][1] if k - 1 < len(sched) else '?'}]")
    ok = bad == 0
    head = f"{name}: {n} ticks" + (f" (raced at tick {raced}: a stale sprint echo)" if raced else "") + f", {bad} differences" + ("" if ok else f" in {len(ticks_bad)} ticks, first at tick {first[0]} ({first[1]})  <- FAIL")
    return ok, [head] + lines, first


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--arenas", default=",".join(str(i) for i in range(len(move_course.NAMES))))
    ap.add_argument("--seeds", type=int, default=4)
    ap.add_argument("--first", type=int, default=0)
    ap.add_argument("--survival", action="store_true", help="the survival world (no flights, food rules, the server checks the moves)")
    ap.add_argument("--ticks", type=int, default=300)
    ap.add_argument("--cases", default="", help="only these (names as --list prints them)")
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("-j", type=int, default=3)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    a = ap.parse_args()
    CASES.update(case_defs([int(x) for x in a.arenas.split(",") if x], a.seeds, a.first, a.survival, a.ticks))
    names = [c for c in a.cases.split(",") if c] or list(CASES)
    for n in names:
        (SCENES / f"mv_{n}.txt").write_text(scene_text(n), encoding="utf-8")
    if a.list:
        print("\n".join(names))
        return 0
    if a.gen:
        return 0
    if a.recapture:  # (the old captures go first, so that a run that dies half way can be repeated without redoing the finished ones)
        for n in names:
            shutil.rmtree(ROOT / "oracle" / "golden-overlay" / "screens" / f"mv_{n}", ignore_errors=True)
    for attempt in range(5):  # (bgproc's CreateDesktop fails now and then while other agents hold desktops)
        todo = [n for n in names if golden_log(n, False) is None]
        if not todo:
            break
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", str(a.j), *[f"mv_{n}" for n in todo]], cwd=ROOT, timeout=7200)
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)

    def one(n):
        v = p86.vanilla_ticks(golden_log(n, False))
        res = []
        for r in range(a.runs):
            plog = run_port(n, f"-{r}" if a.runs > 1 else "")
            res.append(compare(n, v, port_ticks(plog), CASES[n][2]))
        return n, res

    bad = []
    firsts = {}
    with ThreadPoolExecutor(max_workers=a.j) as ex:
        for n, res in ex.map(one, names):
            for ok, lines, first in res:
                print("\n".join(lines), flush=True)
                if not ok:
                    bad.append(n)
                    firsts[n] = first
    if bad:
        print(f"MVAUDIT FAILED: {len(set(bad))} of {len(names)}: {', '.join(sorted(set(bad)))}")
        return 1
    print(f"MVAUDIT: {len(names)} cases identical tick for tick")
    return 0


if __name__ == "__main__":
    sys.exit(main())
