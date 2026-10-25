"""P8-6b: the held item's own `useOn` / `startUsing` on the client's world, the ORIGINAL client against the Rust client (a GPU job: run it on
the PC). The sibling of `check_p8_6_inside.py` (read its docstring for the mechanics: both clients on their own integrated server, the same
saved world, the same scripted angles and use button, one trace line per tick).

    python -I tools/scripts/check_p8_6b_useon.py [--cases a,b] [--recapture] [--no-build] [--runs N] [--list] [--gen] [--show NAME]

One case per held item (`tools/screens/useon_cases.py`: a spot of the `useon` world with the floor and the neighbours the item needs). Per tick
both clients log the body (position, speed, flags, angles), the client world's blocks in the player's column, the cells the case watches, the
held stack (id x size) and its damage. The port's click is between ticks, the original's at the start of the next one: the column, the watched
cells and the held stack of the port's tick k are compared with the original's tick k + 1 (as `check_p8_6_inside.py`); the body at the same tick.
`--show NAME` prints the ticks at which the logged fields change, for both.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
sys.path.insert(0, str(ROOT / "tools" / "screens"))
import screens  # noqa: E402
import useon_cases as uc  # noqa: E402

SCENES = ROOT / "tools" / "screens" / "scenes"
WORK = ROOT / "run" / "p86b"
EXE = ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
JAR = ROOT / "vendor-private" / "1.6.4" / "client.jar"
BASE = 100  # the scene's `sim=` tick: the player is pinned until then
NAME = "Pillar"
PREFIX = "p86b_"
BUILT = set()

BODY = ("x", "y", "z", "minY", "ground", "vx", "vy", "vz", "yaw", "pitch")


def world_of(name):
    return "useon_creative" if uc.CASES[name]["mode"] == "c" else "useon"


def schedule(name):
    c = uc.CASES[name]
    return [("", c["yaw"], c["pitch"], 1 if k in c["clicks"] else 0) for k in range(1, c["ticks"] + 1)]


def f(v):
    return repr(float(v))


def watch_cells(name):
    x, z = uc.spot(name)
    return [(x + dx, y, z + dz) for dx, y, dz in uc.CASES[name]["watch"]]


def scene_text(name):
    c = uc.CASES[name]
    sched = schedule(name)
    n = len(sched)
    looks, uses = [], []
    last = (None, None)
    for k, (kk, yaw, pitch, use) in enumerate(sched, 1):
        if (yaw, pitch) != last[0]:
            looks.append(f"{k}:{f(yaw)},{f(pitch)}")
        if use != last[1]:
            uses.append(f"{k}:{use}")
        last = ((yaw, pitch), use)
    x, z = uc.spot(name)
    lines = [
        f"# P8-6b (check_p8_6b_useon.py): {name}, {n} live ticks of scripted input; generated, do not edit",
        f"username={NAME}", f"world={world_of(name)}", "seed=1", f"x={x + 0.5}", f"y={uc.EYE}", f"z={z + 0.5}", f"yaw={c['yaw']}", f"pitch={c['pitch']}",
        "tpfeet=1", "time=6000", "weather=clear", f"wait={BASE + n + 30}", "partial=0.5", f"sim={BASE}", "simlive=1",
        "simkeys=", f"simlook={';'.join(looks)}", f"simuse={';'.join(uses)}", f"simfreeze={n}",
    ]
    if c["give"]:
        lines.append("cmds=" + c["give"].format(n=NAME))
    cells = watch_cells(name)
    if cells:
        lines.append("simwatch=" + ";".join(f"{a}:{b}:{d}" for a, b, d in cells))
    return "\n".join(lines) + "\n"


def port_script(name):
    c = uc.CASES[name]
    # (the server's spawn protection, 60 ticks, has run out: the original's trace starts 100 ticks into the world, a hurt then counts)
    steps = ["wait:60"]
    if c["give"]:
        steps += [f"say:{c['give'].format(n=NAME)}", "wait:5"]
    x, z = uc.spot(name)
    steps += [f"say:/tp {NAME} {x + 0.5} {round(uc.EYE - 1.62, 6)} {z + 0.5}", "untiltp:2"]
    sched = schedule(name)
    n = len(sched)
    for k, (kk, yaw, pitch, use) in enumerate(sched, 1):
        nxt = sched[k][3] if k < n else 0
        a = f"act:{kk}/{yaw}/{pitch}/{nxt}"
        if k == 1:
            a += f"/pin={x + 0.5},{uc.EYE},{z + 0.5},{c['yaw']},{c['pitch']},0"
        steps.append(a)
        if k == c["esc_after"]:
            steps.append("esc")  # (the sign editor the server opened)
    steps += ["wait:5", "quit"]
    return steps


def parse_vanilla(log):
    out = {}
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("SIM s="):
            d = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
            out[int(d["s"])] = d
    return out


def parse_port(log):
    out, k = {}, 0
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[client] step: act:"):
            k += 1
            continue
        if k and line.startswith("[p86]") and k not in out:
            out[k] = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
        elif k > 1 and line.startswith("[p86v]") and (k - 1) in out:
            # The original's `ClientWorld.tick` runs the connection's packets AFTER the entities' tick and its trace line comes after that; this
            # body applies them at the start of the next step, before its tick. The velocity packet of the own entity (a hurt: fire, a blow)
            # therefore shows in the original's line of the tick before (P8-6c: the fire's 2.5e-5 in vy was this, not the server).
            out[k - 1].update(dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv))
    return out


def num(v):
    try:
        return float(v)
    except ValueError:
        return v


STATE = ("col", "held", "heldd", "watch")
LOCAL = ("handh", "swing")


def states(d, shift):
    """The distinct states of the server-dependent fields, with the tick each starts at (the port's tick k is the original's k + 1)."""
    import re
    out, last = [], None
    for k in sorted(d):
        # (grass under a block turns to dirt by a random tick of the servers, not the client's)
        col = re.sub(r"(?<![0-9])3:[23]/0,", "", d[k].get("col", ""))
        col = re.sub(r"(?<![0-9])3:60/[0-7],", "3:60/x,", col)  # (the farmland dries by the servers' random ticks)
        cur = (col, d[k].get("held", ""), d[k].get("heldd", ""), d[k].get("watch", ""))
        if cur != last:
            out.append((k + shift, cur))
            last = cur
    return out


SETTLE = False  # (check_interact_audit.py: the two servers' timing differs run to run, see `settle`)


def settle(seq, keep):
    """The states without the ones that last up to two ticks and are only a mix of their neighbours' fields: a flicker (a block that the click
    predicted, the server's older answer, the newer one) or the held stack and the block changing in the other order. Which of them shows depends
    on the relative timing of the client's and the server's thread, in both clients (the original's own golden shows them in some runs)."""
    def merged(lst):
        out = []
        for t, st in lst:
            if not out or out[-1][1] != st:
                out.append((t, st))
        return out

    cur = merged((t, keep(st)) for t, st in seq)
    changed = True
    while changed:
        changed = False
        for i in range(1, len(cur) - 1):
            (t0, a), (t1, b), (t2, c) = cur[i - 1], cur[i], cur[i + 1]
            if t2 - t1 <= 2 and (a == c or all(x == y or x == z for x, y, z in zip(b, a, c))):
                del cur[i]
                cur = merged(cur)
                changed = True
                break
    return cur


def compare(name, v, p):
    """Body and hand fields: tick for tick. Block / stack fields: the same sequence of states; the first change of a case the client predicts
    itself (`local`) at the very tick, every later one (the server's answers) at the same tick or up to two later - the Rust integrated server answers a
    tick after the Java one, which `check_p8_6_inside.py` never sees because there the client's own prediction is all that shows."""
    c = uc.CASES[name]
    fields = c["compare"]
    n = min(max(v, default=0), max(p, default=0))
    if n == 0:
        return False, [f"{name}: NO TICKS (vanilla {len(v)}, port {len(p)})"]
    lines, bad, other = [], 0, 0
    for k in range(1, n + 1):
        for fld in BODY:
            a, b = num(v[k].get(fld, "?")), num(p[k].get(fld, "?"))
            if a != b and not (isinstance(a, float) and isinstance(b, float) and abs(a - b) < 1e-9):
                bad += 1
                if bad <= 4:
                    lines.append(f"  tick {k} {fld}: vanilla {v[k].get(fld)} port {p[k].get(fld)}")
    # (the hand and the arm are ticked after the click in the original and before it in a scripted step of the port, whose line is written
    # after the click: the same tick number holds the same state for them, one earlier than for the blocks and the stack)
    for k in range(1, n + 1):
        for fld in LOCAL:
            if fld not in fields:
                continue
            a, b = num(v[k].get(fld, "")), num(p[k].get(fld, ""))
            # (the port's line of the click's own tick is written between the click and the hand's tick: the hand is at 0 there, the original's
            # line has the hand already ticked)
            if fld == "handh" and b == 0 and k > 1 and num(p[k - 1].get(fld, "")) != 0 and a != 0:
                continue
            if a != b and not (isinstance(a, float) and isinstance(b, float) and abs(a - b) < 1e-6):
                other += 1
                if other <= 6:
                    lines.append(f"  tick {k} {fld}: vanilla {v[k].get(fld)} port {p[k].get(fld)}")
    sv, sp = states(v, 0), states(p, 1)
    keep = lambda st: tuple(x for f, x in zip(STATE, st) if f in fields)
    if SETTLE and [keep(x[1]) for x in sv] != [keep(x[1]) for x in sp]:
        # (a change in the last ticks of the window may fall outside it in the slower client: the two servers differ by up to two ticks)
        sv, sp = settle([x for x in sv if x[0] <= n - 1], keep), settle([x for x in sp if x[0] <= n - 1], keep)
        keep = lambda st: st  # (settle has applied it)
    if [keep(x[1]) for x in sv] != [keep(x[1]) for x in sp]:
        other += 1
        lines.append("  the sequence of states differs:")
        for i in range(max(len(sv), len(sp))):
            lines.append(f"    vanilla {sv[i] if i < len(sv) else None}")
            lines.append(f"    port    {sp[i] if i < len(sp) else None}")
    else:
        for i, ((tv, _), (tp, _)) in enumerate(zip(sv, sp)):
            if i == 0:
                continue  # (the start: the state before the click, whenever the first tick is logged)
            lag = tp - tv
            if (i == 1 and c["local"] and lag != 0) or lag not in ((-2, -1, 0, 1, 2) if SETTLE else (0, 1, 2)):
                other += 1
                lines.append(f"  change {i}: vanilla tick {tv}, port tick {tp} ({'the client must predict this one' if i == 1 and c['local'] else 'the server answer is more than two ticks later'})")
    ok = bad == 0 and other == 0
    return ok, [f"{name}: {n} ticks, {bad} body differences, {other} field differences" + ("" if ok else "  <- FAIL")] + lines


def show(name, v, p):
    """The ticks at which the logged fields change, for both clients (the port's tick k is the original's k + 1)."""
    for who, d, shift in (("vanilla", v, 0), ("port   ", p, 1)):
        last = None
        print(f"--- {who}")
        for k in sorted(d):
            cur = tuple(d[k].get(f, "") for f in ("held", "heldd", "watch", "col"))
            if cur != last:
                print(f"  tick {k + shift}: held={cur[0]} dmg={cur[1]} watch={cur[2]} col={cur[3]}")
                last = cur


def vanilla_log(name, recapture):
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / f"{PREFIX}{name}" / "client.log"
        if log.exists() and not recapture:
            return log
    return None


def run_port(name, tag=""):
    work = WORK / f"{name}{tag}"
    shutil.rmtree(work, ignore_errors=True)
    game = work / "game"
    screens.write_options(game, dict(screens.BASE_OPTIONS))
    world = world_of(name)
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
    watch = ";".join(f"{a}:{b}:{d}" for a, b, d in watch_cells(name))
    env = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_P86="1", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS="60", MC_TRACE_P86_WATCH=watch)
    with open(log, "w") as fh:
        p = bgproc.popen_background(cmd, stdout=fh, stderr=subprocess.STDOUT, env=env, cwd=ROOT)
        try:
            p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            print(f"[p86b] {name}: the port client timed out")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    return log


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cases", default=",".join(uc.NAMES))
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    ap.add_argument("--show", default="", help="print the changes of the logged fields of this case, both clients")
    a = ap.parse_args()
    names = [c for c in a.cases.split(",") if c]
    if a.list:
        print("\n".join(uc.NAMES))
        return 0
    for n in names:
        (SCENES / f"{PREFIX}{n}.txt").write_text(scene_text(n), encoding="utf-8")
    if a.gen:
        return 0
    todo = [n for n in names if vanilla_log(n, a.recapture) is None]
    if todo:
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", "3", *[f"{PREFIX}{n}" for n in todo]], cwd=ROOT, check=True, timeout=7200)
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    bad = []
    for n in names:
        v = parse_vanilla(vanilla_log(n, False))
        for r in range(a.runs):
            plog = run_port(n, f"-{r}" if a.runs > 1 else "")
            p = parse_port(plog)
            ok, lines = compare(n, v, p)
            print("\n".join(lines), flush=True)
            if n == a.show:
                show(n, v, p)
            if not ok and uc.CASES[n]["known"]:
                print(f"  (known difference, not counted: {uc.CASES[n]['known']})")
            elif not ok:
                bad.append(n)
    if bad:
        print(f"P8-6b FAILED: {', '.join(sorted(set(bad)))}")
        return 1
    print("P8-6b: every case identical tick for tick")
    return 0


if __name__ == "__main__":
    sys.exit(main())
