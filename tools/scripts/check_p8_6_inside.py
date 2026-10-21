"""P8-6 (playtest 2026-10-20): the local player inside blocks and placing blocks with its own hitbox, tick by tick, the ORIGINAL client against
the Rust client (GPU job: run it on the PC).

    python -I tools/scripts/check_p8_6_inside.py [--cases a,b] [--recapture] [--no-build] [--runs N] [--list]

Both clients run the same scripted inputs in the same saved world (`tools/screens/build_world.py` `inblock` / `inblock_survival`, a flat
world with stone, glass, slab, a 1x1 hole and a platform at z 8), each on its own integrated server:

* the original: the scene `tools/screens/scenes/p86_<case>.txt` (SceneShot.java: the player is pinned at the scene's x y z until live tick
  `sim`, then it is a real `InputClientPlayerEntity` driven by `simkeys` / `simlook` / `simuse`, i.e. the keys, the angles and the use button;
  every tick prints a `SIM s=<tick> ...` line: position, speed, ground flag, the client world's blocks in the player's column, the held stack);
* the port: `mc-client --open play:<world> --do @script` with `MC_TRACE_P86=1`; the script's `act:KEYS/YAW/PITCH/R` steps (and `pin:` on the
  first) give the same inputs, one `[p86]` line per tick.

The scenes and the port's scripts are written from one schedule per case (CASES below). Ordering: the original handles a click at the START of
a tick (before the player's tick, with the crosshair `pick(1.0F)` of the tick before), the port at the END of the tick before (`run_script`
runs between ticks): the port's `act` for tick k carries the use flag of tick k+1, and the block column / held stack of the port's tick k are
compared with the original's tick k+1. The body (position, speed, flags, angles) is compared at the same tick.

The traces must be identical tick for tick (the movement packets of a tick are the body's position / angles / ground flag, so equal bodies send
equal packets); the report names the first differing tick and field per case.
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
import screens  # noqa: E402

SCENES = ROOT / "tools" / "screens" / "scenes"
WORK = ROOT / "run" / "p86"
EXE = ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
JAR = ROOT / "vendor-private" / "1.6.4" / "client.jar"
BASE = 100  # the scene's `sim=` tick: the player is pinned until then
NAME = "Pillar"
OX, OZ = 240, 240  # the layout of build_world.py `inblock` is shifted by this (no negative chunks in its region file)
EYE = 5.620001  # the eye of a player standing on y 4 (the scenes' own number)

BUILT = set()
STONE_GIVE = f"/give {NAME} 1 64"


def seg(n, keys="", yaw=0.0, pitch=0.0, use=0):
    return [(keys, yaw, pitch, use)] * n


def around():
    out = seg(3, "", 0, 55)
    for yaw in (0, 90, 180, 270):
        out += seg(3, "", yaw, 55) + seg(10, "", yaw, 55, 1) + seg(2, "", yaw, 55)
    out += seg(3, "", 0, 30) + seg(10, "", 0, 30, 1) + seg(3, "", 0, 30)
    out += seg(10, "j", 0, 30)
    return out


def selfplace():
    out = seg(3, "", 0, -90)
    out += seg(12, "", 0, -90, 1)  # the stone above the head: its bottom face -> the head cell
    out += seg(3, "", 0, 90) + seg(12, "", 0, 90, 1)  # the floor: the feet cell
    out += seg(3, "", 0, 90)
    out += seg(40, "j", 0, 90, 1)  # a jump with the button held: the cell under the feet once it is free
    return out


# name: (world, game mode, pin (x, eye y, z, yaw, pitch, on ground), schedule, commands)
CASES = {
    "pillar10": ("inblock_survival", (OX + 16.5, EYE, OZ + 8.5, 0, 90, 0), seg(3, "", 0, 90) + seg(170, "j", 0, 90, 1) + seg(10, "", 0, 90), [STONE_GIVE]),
    "pillar_creative": ("inblock", (OX + 16.5, EYE, OZ + 8.5, 0, 90, 0), seg(3, "", 0, 90) + seg(60, "j", 0, 90, 1) + seg(10, "", 0, 90), [STONE_GIVE]),
    "pillar_stairs": ("inblock_survival", (OX + 16.5, EYE, OZ + 8.5, 135, 90, 0), seg(3, "", 135, 90) + seg(60, "j", 135, 90, 1) + seg(10, "", 135, 90), [f"/give {NAME} 67 8"]),
    "pillar_slab": ("inblock_survival", (OX + 16.5, EYE, OZ + 8.5, 0, 90, 0), seg(3, "", 0, 90) + seg(60, "j", 0, 90, 1) + seg(10, "", 0, 90), [f"/give {NAME} 44 8"]),
    "pillar_log": ("inblock_survival", (OX + 16.5, EYE, OZ + 8.5, 0, 90, 0), seg(3, "", 0, 90) + seg(60, "j", 0, 90, 1) + seg(10, "", 0, 90), [f"/give {NAME} 17 8"]),
    "around": ("inblock_survival", (OX + 20.5, EYE, OZ + 8.5, 0, 55, 0), around(), [STONE_GIVE]),
    "selfplace": ("inblock_survival", (OX + 52.5, EYE, OZ + 8.5, 0, -90, 0), selfplace(), [STONE_GIVE]),
    "stone_edge": ("inblock", (OX + 24.3, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "stone_center": ("inblock", (OX + 24.5, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "stone_zedge": ("inblock", (OX + 24.5, EYE, OZ + 8.9, 0, 0, 0), seg(40), []),
    "stone_corner": ("inblock", (OX + 24.1, EYE, OZ + 8.1, 0, 0, 0), seg(40), []),
    # (a corner of the box 0.21 from the middle just inside the next cell; two corners in the stone that push different ways)
    "stone_width": ("inblock", (OX + 24.795, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "stone_order": ("inblock", (OX + 24.9, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "head_only": ("inblock", (OX + 28.3, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "glass": ("inblock", (OX + 32.3, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "slab": ("inblock", (OX + 36.3, EYE, OZ + 8.5, 0, 0, 0), seg(40), []),
    "hole": ("inblock", (OX + 42.5, EYE, OZ + 8.5, -90, 0, 0), seg(20, "f", -90) + seg(15, "fj", -90) + seg(25, "", -90), []),
    "sneak_edge": ("inblock", (OX + 49.5, EYE + 1, OZ + 9.5, -90, 0, 0), seg(40, "fs", -90) + seg(10, "s", -90) + seg(10, "fj", -90) + seg(30, "", -90), []),
}


def edge_cases():
    """P7-2 (playtest 7: a block placed on the edge of the own hitbox): the stone goes into the cell next to the one the player stands in, at
    feet height (the crosshair is on the floor block beyond it, pitch 60), with the box's edge 0.29 / 0.30 / 0.31 (and a hair either side of 0.30)
    from the cell's face; east (yaw -90, the face at x + 17) and west (yaw 90, the face at x + 16); standing, jumping, sneaking, walking at it."""
    out = {}
    spots = {"29": 0.29, "30": 0.30, "31": 0.31, "30s": 0.3000001, "30l": 0.2999999}
    for side, yaw, face in (("e", -90, 17.0), ("w", 90, 16.0)):
        for tag, d in spots.items():
            x = OX + (face - d if side == "e" else face + d)
            for mode, keys in (("", ""), ("j", "j"), ("s", "s"), ("f", "f")):
                if mode and tag not in ("29", "31", "30"):
                    continue
                sched = seg(3, "", yaw, 60) + seg(14, keys, yaw, 60, 1) + seg(6, "", yaw, 60) + seg(10, keys, yaw, 60)
                out[f"edge_{side}{tag}{mode}"] = ("inblock_survival", (x, EYE, OZ + 8.5, yaw, 60, 0), sched, [STONE_GIVE])
    return out


CASES.update(edge_cases())


def f(v):
    return repr(float(v))


def scene_text(name):
    world, pin, sched, cmds = CASES[name]
    n = len(sched)
    keys, looks, uses = [], [], []
    last = (None, None, None)
    for k, (kk, yaw, pitch, use) in enumerate(sched, 1):
        if kk != last[0]:
            keys.append(f"{k}:{kk}")
        if (yaw, pitch) != last[1]:
            looks.append(f"{k}:{f(yaw)},{f(pitch)}")
        if use != last[2]:
            uses.append(f"{k}:{use}")
        last = (kk, (yaw, pitch), use)
    x, y, z, yaw, pitch, _ = pin
    lines = [
        f"# P8-6 (check_p8_6_inside.py): {name}, {n} live ticks of scripted input; generated, do not edit",
        f"username={NAME}", f"world={world}", "seed=1", f"x={x}", f"y={y}", f"z={z}", f"yaw={yaw}", f"pitch={pitch}",
        "tpfeet=1", "time=6000", "weather=clear", f"wait={BASE + n + 30}", "partial=0.5", f"sim={BASE}", "simlive=1",
        f"simkeys={';'.join(keys)}", f"simlook={';'.join(looks)}", f"simuse={';'.join(uses)}", f"simfreeze={n}",
    ]
    if cmds:
        lines.append("cmds=" + ";".join(cmds))
    if os.environ.get("P86_WATCH"):
        lines.append("simwatch=" + os.environ["P86_WATCH"])
    if os.environ.get("P86_BOUNDS"):
        lines.append("simbounds=1")
    return "\n".join(lines) + "\n"


def port_script(name):
    world, pin, sched, cmds = CASES[name]
    steps = []
    for c in cmds:
        steps += [f"say:{c}", "wait:5"]
    # the server's player is put on the pin by a command (the server's y is the feet: a client move into a block from outside is refused; the original's scene also
    # sets its player with `/tp`); `untiltp:2` ends in the call before the tick after the one that applied the teleport
    steps += [f"say:/tp {NAME} {pin[0]} {round(pin[1] - 1.62, 6)} {pin[2]}", "untiltp:2"]
    n = len(sched)
    for k, (kk, yaw, pitch, use) in enumerate(sched, 1):
        nxt = sched[k][3] if k < n else 0
        a = f"act:{kk}/{yaw}/{pitch}/{nxt}"
        if k == 1:
            x, y, z, pyaw, ppitch, ground = pin
            a += f"/pin={x},{y},{z},{pyaw},{ppitch},{ground}"
        steps.append(a)
    steps += ["wait:5", "quit"]
    return steps


def vanilla_ticks(log):
    out = {}
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if not line.startswith("SIM s="):
            continue
        d = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
        out[int(d["s"])] = d
    return out


def port_ticks(log):
    out, k = {}, 0
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[client] step: act:"):
            k += 1
            continue
        if k and line.startswith("[p86]") and k not in out:
            out[k] = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
    return out


def fl(v):
    try:
        return float(v)
    except ValueError:
        return v


BODY = (("x", "x"), ("y", "y"), ("z", "z"), ("minY", "minY"), ("ground", "ground"), ("vx", "vx"), ("vy", "vy"), ("vz", "vz"), ("yaw", "yaw"), ("pitch", "pitch"))


def compare(name, v, p, slack=False):
    """The first differing tick of the body, and the block column / held stack (one tick shifted). Returns (ok, lines).

    slack=True (the integrated-server fuzz): a column / stack value that the port shows one or two ticks later than the original is excused when it is the
    server's doing (a placement the client could not predict, e.g. against a fence, whose `use` the client takes): the server thread's tick falls
    in the client's ticks at a phase the harness does not control, so the update reaches the client one tick sooner or later. Counted, not failed."""
    lines, ok = [], True
    n = min(max(v, default=0), max(p, default=0))
    if n == 0:
        return False, [f"{name}: NO TICKS (vanilla {len(v)}, port {len(p)})"]
    bad = 0
    for k in range(1, n + 1):
        for vk, pk in BODY:
            a, b = fl(v[k].get(vk, "?")), fl(p[k].get(pk, "?"))
            if a != b and not (isinstance(a, float) and isinstance(b, float) and abs(a - b) < 1e-9):
                bad += 1
                if bad <= 6:
                    lines.append(f"  tick {k} {vk}: vanilla {v[k].get(vk)} port {p[k].get(pk)}")
    colbad = 0
    shifted = 0
    import math
    for k in range(1, n):
        # (the column is the one under the player: compared while the player stays in the same one)
        cell = lambda d: (math.floor(float(d["x"])), math.floor(float(d["z"])))
        if cell(v[k + 1]) != cell(p[k]) or cell(v[k + 1]) != cell(v[k]):
            continue
        for fld in ("col", "held"):
            a, b = v[k + 1].get(fld), p[k].get(fld)
            if fld == "col":  # (grass under a block dies to dirt by a random tick, when the servers like: not the client's)
                a, b = (re.sub(r"(?<![0-9])3:[23]/0,", "", c) for c in (a, b))
            if a != b and slack:
                late = []
                for j in (k + 1, k + 2):
                    if j in p:
                        c2 = p[j].get(fld)
                        if fld == "col":
                            c2 = re.sub(r"(?<![0-9])3:[23]/0,", "", c2)
                        late.append(c2)
                if a in late:
                    shifted += 1
                    continue
            if a != b:
                colbad += 1
                if colbad <= 6:
                    lines.append(f"  tick {k + 1} {fld}: vanilla {a} port(tick {k}) {b}")
    ok = bad == 0 and colbad == 0
    head = (f"{name}: {n} ticks, {bad} body differences, {colbad} column/stack differences"
            + (f" ({shifted} a tick late: the server thread's phase)" if shifted else "") + ("" if ok else "  <- FAIL"))
    return ok, [head] + lines


def vanilla_log(name, recapture):
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / f"p86_{name}" / "client.log"
        if log.exists() and not recapture:
            return log
    return None


def run_port(name, build, tag=""):
    world, pin, sched, cmds = CASES[name]
    work = WORK / f"{name}{tag}"
    shutil.rmtree(work, ignore_errors=True)
    game = work / "game"
    screens.write_options(game, dict(screens.BASE_OPTIONS))
    built = WORK / "worlds" / world
    if world not in BUILT:  # (once per run: the builder may have changed)
        BUILT.add(world)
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
            print(f"[p86] {name}: the port client timed out")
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
    ap.add_argument("--runs", type=int, default=1, help="port runs per case (the integrated servers run on their own threads)")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    a = ap.parse_args()
    names = [c for c in a.cases.split(",") if c]
    for n in names:
        (SCENES / f"p86_{n}.txt").write_text(scene_text(n), encoding="utf-8")
    if a.gen or a.list:
        return 0
    todo = [n for n in names if vanilla_log(n, a.recapture) is None]
    if todo:
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", "3", *[f"p86_{n}" for n in todo]], cwd=ROOT, check=True, timeout=3600)
    if not a.no_build:
        sys.path.insert(0, str(ROOT / "tools" / "scripts"))
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    bad = []
    for n in names:
        vlog = vanilla_log(n, False)
        v = vanilla_ticks(vlog)
        for r in range(a.runs):
            plog = run_port(n, True, f"-{r}" if a.runs > 1 else "")
            ok, lines = compare(n, v, port_ticks(plog))
            print("\n".join(lines), flush=True)
            if not ok:
                bad.append(n)
    if bad:
        print(f"P8-6 FAILED: {', '.join(sorted(set(bad)))}")
        return 1
    print("P8-6: every case identical tick for tick")
    return 0


if __name__ == "__main__":
    sys.exit(main())
