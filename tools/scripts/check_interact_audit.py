"""INTERACT-AUDIT: left and right clicks with items on blocks, entities and air, the ORIGINAL client against the Rust client (a GPU job: run it on the PC).

    python -I tools/scripts/check_interact_audit.py [--cases a,b | --match hand_,place_] [--recapture] [--no-build] [--runs N] [--list] [--gen] [--show NAME] [-j N]

The method of `check_p8_6b_useon.py` (read its docstring): both clients on their own integrated server, the same saved world
(`tools/screens/build_world.py interact` / `interact_creative`: one spot per case, `tools/screens/interact_cases.py`), the same scripted
angles, keys and buttons, one trace line per tick. Added here:

  * the PACKETS the client sends (Packet15 place with face and cursor, Packet14 dig states, Packet7 use entity, Packet18 swing, 16, 101, 102 ...):
    the original's connection is wrapped by SceneShot (`simpkt=1`: `PKT id= len= hex=` plus the exact cursor bits of a use packet), the port
    prints `[pkt]` for the same packets (`MC_TRACE_PKT=1`). Compared per tick group (the packets between the end of tick k and the end of tick k+1
    of the original = those after step k of the port); the movement packets 10-13 are left out (the movement audit's); entity ids are masked.
  * the integrated SERVER's view (`simsrv=1` `SRVST` / `MC_TRACE_SRV=1` `[psrv]`): the watched cells, the player's inventory, the food level and the
    number of non-player entities. Compared as the sequence of distinct values per field (the two servers' ticks are not in step).
  * sneaking (`simkeys=1:s`), several clicks, a held use button, the left button as `simattack`, the escape key that closes a container window
    (`simesc` / the port's `esc`).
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
import check_p8_6b_useon as base  # noqa: E402
sys.path.insert(0, str(ROOT / "tools" / "screens"))
import screens  # noqa: E402
import interact_cases as ic  # noqa: E402

SCENES = base.SCENES
WORK = Path(os.environ.get("IAUD_RUN", ROOT / "run" / "iaud"))
EXE, JAR, BASE, NAME = base.EXE, base.JAR, base.BASE, base.NAME
PREFIX = "iaud_"
BUILT = set()
# the packets left out of the comparison: keep-alive, the movement (10-13 and the sneak / sprint actions 19 and the steering of a vehicle 27: the movement audit), client settings
SKIP_IDS = {0, 10, 11, 12, 13, 19, 27, 204, 255}  # (255: the port's kick packet when the script quits; the original is killed without one)

# route the shared P8-6b helpers (compare, watch cells) to this module's cases
base.uc = ic
base.PREFIX = PREFIX
base.SETTLE = True


def world_of(name):
    return "interact_creative" if ic.CASES[name]["mode"] == "c" else "interact"


def schedule(name):
    """Per live tick 1..n: (keys, yaw, pitch, use, lmb_hold, lmb_click)."""
    c = ic.CASES[name]
    n = c["ticks"]
    held = set()
    if c["use_hold"]:
        s, ln = c["use_hold"]
        held = set(range(s, s + ln))
    held |= set(c["clicks"])
    lmb_hold, lmb_click = set(), set()
    for t, ln in c["lmb"]:
        lmb_click.add(t)
        lmb_hold |= set(range(t, t + ln))
    keys = "s" if c["sneak"] else ""
    out, yaw, pitch = [], c["yaw"], c["pitch"]
    for k in range(1, n + 1):
        for t, y, p in c["looks"]:
            if t == k:
                yaw, pitch = y, p
        out.append((keys, yaw, pitch, 1 if k in held else 0, 1 if k in lmb_hold else 0, 1 if k in lmb_click else 0))
    return out


def gives(name):
    return [g for g in ic.CASES[name]["give"].split(";") if g]


def scene_text(name):
    c = ic.CASES[name]
    sched = schedule(name)
    n = len(sched)
    looks, uses = [], []
    last = (None, None)
    for k, (kk, yaw, pitch, use, _, _) in enumerate(sched, 1):
        if (yaw, pitch) != last[0]:
            looks.append(f"{k}:{base.f(yaw)},{base.f(pitch)}")
        if use != last[1]:
            uses.append(f"{k}:{use}")
        last = ((yaw, pitch), use)
    x, z = ic.spot(name)
    lines = [
        f"# INTERACT-AUDIT (check_interact_audit.py): {name}, {n} live ticks of scripted input; generated, do not edit",
        f"username={NAME}", f"world={world_of(name)}", "seed=1", f"x={x + 0.5}", f"y={ic.EYE}", f"z={z + 0.5}", f"yaw={c['yaw']}", f"pitch={c['pitch']}",
        f"spawn={x},4,{z}", "tpfeet=1", f"time={c['time']}", "weather=clear", f"wait={BASE + n + 30}", "partial=0.5", f"sim={BASE}", "simlive=1",
        f"simkeys=1:{'s' if c['sneak'] else ''}", f"simlook={';'.join(looks)}", f"simuse={';'.join(uses)}", f"simfreeze={n}", "simpkt=1", f"simsrv={x + 2.5}:{z + 0.5}", f"simscreens={1 if c['screens'] else 0}", "simbounds=1",
    ]
    if c["lmb"]:
        lines.append("simattack=" + ";".join(f"{k}:{hd},{cl}" for k, (_, _, _, _, hd, cl) in enumerate(sched, 1)))
    if c["esc"]:
        lines.append(f"simesc={c['esc']}")
    gv = [g.format(n=NAME) for g in gives(name)]
    if gv:
        lines.append("cmds=" + ";".join(gv))
    cells = base.watch_cells(name)
    if cells:
        lines.append("simwatch=" + ";".join(f"{a}:{b}:{d}" for a, b, d in cells))
    return "\n".join(lines) + "\n"


def port_script(name):
    c = ic.CASES[name]
    # (the server's spawn protection, 60 ticks, has run out: the original's trace starts 100 ticks into the world, a hurt then counts)
    steps = ["wait:60"]
    for cmd in ("/gamerule doDaylightCycle false", "/gamerule doMobSpawning false", "/gamerule doFireTick false", f"/time set {c['time']}", "/weather clear 1000000"):
        steps += [f"say:{cmd}", "wait:3"]
    x, z = ic.spot(name)
    for gv in gives(name):
        steps += [f"say:{gv.format(n=NAME)}", "wait:5"]
    steps += [f"say:/tp {NAME} {x + 0.5} {round(ic.EYE - 1.62, 6)} {z + 0.5}", "untiltp:2", "wait:40"]
    sched = schedule(name)
    n = len(sched)
    for k, (kk, yaw, pitch, use, hold, click) in enumerate(sched, 1):
        # (the click of schedule entry k is made between the ticks k - 1 and k: the next entry's buttons go with this tick's step)
        nxt = sched[k] if k < n else (kk, yaw, pitch, 0, 0, 0)
        a = f"act:{kk}/{yaw}/{pitch}/{nxt[3]}"
        a += f"/pin={x + 0.5},{ic.EYE},{z + 0.5},{c['yaw']},{c['pitch']},0" if k == 1 else "/"
        if c["lmb"]:
            a += f"/lmb={nxt[4]},{nxt[5]}"
        steps.append(a)
        if k == c["esc"] - 1:
            steps.append("esc")
    steps += ["wait:5", "quit"]
    return steps


def norm_packet(pid, hexs, cur):
    """A packet as compared: the entity ids of the player and the target are masked."""
    if pid == 7 and len(hexs) >= 18:
        return f"7:type={hexs[16:18]}"
    if pid in (18, 19) and len(hexs) >= 8:
        return f"{pid}:{hexs[8:]}"
    return f"{pid}:{hexs}" + (f" cur={cur}" if cur else "")


def parse_vanilla(log):
    sim, pkts, srv = {}, {}, []
    cur = -1
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("SIM s="):
            d = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
            cur = int(d["s"])
            sim[cur] = d
        elif line.startswith("PKT ") and cur >= 0:
            d = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
            if "id" in d and int(d["id"]) not in SKIP_IDS:
                pkts.setdefault(cur, []).append(norm_packet(int(d["id"]), d.get("hex", ""), d.get("cur", "")))
        elif line.startswith("SRVST "):
            srv.append(line.split(" ", 2)[2] if line.count(" ") >= 2 else "")
    return sim, pkts, srv


def parse_port(log):
    sim, pkts, srv = {}, {}, []
    k = 0
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[client] step: act:"):
            k += 1
            continue
        if line.startswith("[psrv]"):
            if k <= 1 or True:
                srv.append((k, line[len("[psrv]"):].strip()))
        elif k and line.startswith("[p86]") and k not in sim:
            sim[k] = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
        elif k > 1 and line.startswith("[p86v]") and (k - 1) in sim:
            sim[k - 1].update(dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv))
        elif line.startswith("[pkt]") and k:
            d = dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
            if int(d["id"]) not in SKIP_IDS:
                pkts.setdefault(k, []).append(norm_packet(int(d["id"]), d.get("hex", ""), d.get("cur", "")))
    # the server states: the one in force when step 1 began, then the changes after it
    first = [s for kk, s in srv if kk < 1]
    rest = [s for kk, s in srv if kk >= 1]
    return sim, pkts, ([first[-1]] if first else []) + rest


def field_seq(states, field):
    """The distinct consecutive values of one field (`cells=` ... up to the next ` key=`) of the server's states."""
    out = []
    for st in states:
        m = re.search(rf"{field}=(.*?)(?= (?:cells|inv|food|ents)=|$)", " " + st)
        v = m.group(1).strip() if m else ""
        if not out or out[-1] != v:
            out.append(v)
    return out


def compare_packets(name, v_pkts, p_pkts, n):
    lines, bad = [], 0
    for k in range(1, n + 1):
        a, b = v_pkts.get(k, []), p_pkts.get(k, [])
        if a != b:
            bad += 1
            if bad <= 6:
                lines.append(f"  packets of tick {k}: vanilla {a} port {b}")
    return bad, lines


def compare_srv(name, v_srv, p_srv):
    lines, bad = [], 0
    drops = ic.CASES[name].get("drops")
    for fld in ("cells", "inv", "food", "ents"):
        a, b = field_seq(v_srv, fld), field_seq(p_srv, fld)
        if drops and fld in ("inv", "ents") and a != b:
            # (the drop's pickup, or the drop still on the ground, at the end of the run in one client only)
            n = min(len(a), len(b))
            if a[:n] == b[:n] and abs(len(a) - len(b)) <= 1:
                continue
        if a != b:
            bad += 1
            lines.append(f"  server {fld}: vanilla {a} port {b}")
    return bad, lines


def compare_all(name, v, p):
    """The P8-6b comparison of the client side, then the packets and the server."""
    vsim, vpk, vsrv = v
    psim, ppk, psrv = p
    c = ic.CASES[name]
    if c["lmb"]:
        # (a left click is an input of the port's NEXT tick, the right button a flag of this tick's step: the arm and the hand of the port's tick k
        # are the original's of tick k + 1, like the states)
        vsim = {k: {**d, **{f: vsim[k + 1].get(f, "") for f in ("swing", "handh") if k + 1 in vsim}} for k, d in vsim.items()}
    ok, lines = base.compare(name, vsim, psim)
    n = min(max(vsim, default=0), max(psim, default=0))
    nbad = 0 if ok else 1
    if "pkt" in c["compare"]:
        bad, pl = compare_packets(name, vpk, ppk, n - 1)
        nbad += bad
        lines += pl
    if "srv" in c["compare"]:
        bad, sl = compare_srv(name, vsrv, psrv)
        nbad += bad
        lines += sl
    summary = f"{name}: {n} ticks, packets vanilla {sum(len(x) for x in vpk.values())} port {sum(len(x) for x in ppk.values())}" + ("" if nbad == 0 else "  <- FAIL")
    return nbad == 0, [summary] + [l for l in lines if not l.startswith(f"{name}: ")]


def vanilla_log(name, recapture):
    for base_dir in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base_dir / "screens" / f"{PREFIX}{name}" / "client.log"
        # (a capture made before the harness logged the client's entities is stale)
        if log.exists() and not recapture and "CLIENTENTS" in log.read_text(encoding="utf-8", errors="replace"):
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
    sx, sz = ic.spot(name)
    screens.patch_level_spawn(game / "saves" / world / "level.dat", sx, 4, sz)
    script = work / "script.txt"
    script.write_text("\n".join(port_script(name)))
    log = work / "port.log"
    cmd = [str(EXE), "--jar", str(JAR), "--gameDir", str(game), "--username", NAME, "--no-tips", "--do", "@" + str(script), "--open", f"play:{world}"]
    watch = ";".join(f"{a}:{b}:{d}" for a, b, d in base.watch_cells(name))
    x, z = ic.spot(name)
    env = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_P86="1", MC_TRACE_PKT="1", MC_TRACE_SRV="1", MC_TRACE_SRV_AT=f"{x + 2.5},{z + 0.5}", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS="60", MC_TRACE_P86_WATCH=watch)
    with open(log, "w") as fh:
        p = bgproc.popen_background(cmd, stdout=fh, stderr=subprocess.STDOUT, env=env, cwd=ROOT)
        try:
            p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            print(f"[iaud] {name}: the port client timed out")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    return log


def want_hits(name):
    """How many entity packets (7) a case should send: one per click on a mob. The mobs wander (Random is not seeded in the original): a run in
    which a mob was not under the crosshair is not comparable and is repeated."""
    c = ic.CASES[name]
    return (len(c["clicks"]) + len(c["lmb"]) + (1 if c["use_hold"] else 0)) if c["ents"] else None


def hits(pkts):
    return sum(1 for lst in pkts.values() for p in lst if p.startswith("7:"))


def pick_names(a):
    if a.cases:
        return [c for c in a.cases.split(",") if c]
    if a.match:
        pre = [m for m in a.match.split(",") if m]
        return [n for n in ic.NAMES if any(n.startswith(p) for p in pre)]
    return list(ic.NAMES)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cases", default="")
    ap.add_argument("--match", default="", help="case-name prefixes, comma separated")
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    ap.add_argument("--show", default="", help="print the changes of the logged fields of this case, both clients")
    ap.add_argument("-j", type=int, default=3, help="parallel captures of the original")
    ap.add_argument("--retries", type=int, default=3, help="port runs of a case that differs before it counts as different")
    ap.add_argument("--pj", type=int, default=2, help="parallel runs of the port")
    a = ap.parse_args()
    names = pick_names(a)
    if a.list:
        print("\n".join(ic.NAMES))
        return 0
    for n in names:
        (SCENES / f"{PREFIX}{n}.txt").write_text(scene_text(n), encoding="utf-8")
    if a.gen:
        return 0
    todo = [n for n in names if vanilla_log(n, a.recapture) is None]
    if todo:
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", str(a.j), *[f"{PREFIX}{n}" for n in todo]], cwd=ROOT, check=True, timeout=36000)
    # (a mob that was not under the crosshair: capture again, up to 5 times)
    for n in names:
        w = want_hits(n)
        for _ in range(5):
            if w is None or vanilla_log(n, False) is None or hits(parse_vanilla(vanilla_log(n, False))[1]) >= w:
                break
            subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", "1", f"{PREFIX}{n}"], cwd=ROOT, check=True, timeout=3600)
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    bad = []
    for wd in {world_of(n) for n in names}:  # (the worlds are built once per run: the builder may have changed)
        built = WORK / "worlds" / wd
        shutil.rmtree(built, ignore_errors=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), wd, str(built)], check=True)
        BUILT.add(wd)

    def one(job):
        n, r = job
        v = parse_vanilla(vanilla_log(n, False))
        w = want_hits(n)
        # (the two integrated servers' latency, the wandering mobs and random drops are noise: a case counts as different only when
        # every one of up to --retries port runs differs; a real difference shows in every run)
        for attempt in range(max(1, a.retries)):
            for _ in range(5):
                plog = run_port(n, f"-{r}" if a.runs > 1 else "")
                pp = parse_port(plog)
                if w is None or hits(pp[1]) >= w or hits(v[1]) < w:
                    break
            res = compare_all(n, v, pp)
            if res[0]:
                break
            if attempt + 1 < a.retries:
                print(f"[iaud] {n}: differs, run {attempt + 1} of {a.retries}", flush=True)
        return n, v, pp, res

    from concurrent.futures import ThreadPoolExecutor
    with ThreadPoolExecutor(max_workers=max(1, a.pj)) as ex:
        for n, v, p, res in ex.map(one, [(n, r) for n in names for r in range(a.runs)]):
            ok, lines = res
            print(chr(10).join(lines), flush=True)
            if n == a.show:
                base.show(n, v[0], p[0])
                print("  packets vanilla:", dict(sorted(v[1].items())))
                print("  packets port   :", dict(sorted(p[1].items())))
                print("  server vanilla :", v[2])
                print("  server port    :", p[2])
            if not ok and ic.CASES[n]["known"]:
                print(f"  (known difference, not counted: {ic.CASES[n]['known']})")
            elif not ok:
                bad.append(n)
    if bad:
        print(f"INTERACT-AUDIT FAILED: {', '.join(sorted(set(bad)))}")
        return 1
    print("INTERACT-AUDIT: every case identical")
    return 0


if __name__ == "__main__":
    sys.exit(main())
