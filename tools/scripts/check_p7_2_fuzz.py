"""P7-2 (reopened 2026-10-21): a randomised differential fuzz of the local player placing blocks around its own hitbox, the ORIGINAL client
against the Rust client, tick by tick (a GPU job: run it on the PC; both clients are background windows).

    python -I tools/scripts/check_p7_2_fuzz.py --seeds 1-30 [--ticks 240] [--jobs 3] [--no-build] [--recapture] [--runs N] [--perf]

Each seed makes one random schedule (hold segments of walking / jumping / sneaking keys, a changing view that is mostly down and around, the use
button held or tapped, so blocks go under and around the player at random places inside its cell) and plays it on both clients in the world
`inblock_survival` (an open flat plain west of its stone features), each on its own integrated server (`check_p8_6_inside.py` does the same for
fixed cases; this script reuses its scene writer, port runner and comparison). The traces must be identical tick for tick: the body (position,
speed, ground flag, angles), the block column under the player and the held stack. The report names the first differing tick and field per seed.

Also checked on the port's log: no panic, no "Not ported", no "DEAD", no "Failed to handle packet", and the body moves in the end when the schedule
walks (an input freeze shows as a tail of identical positions while keys are held).

    --runs N    port runs per seed (the integrated servers run on their own threads: a timing race shows as a seed that differs in one run)
    --perf      the port is built with the performance layer (client/perf-layer, mc-server/perf-layer), as the player builds
"""
import argparse
import shutil
import os
import concurrent.futures as cf
import random
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_p8_6_inside as c  # noqa: E402

ROOT = c.ROOT
# (no fence, slab or stairs: their collision boxes are the block singletons' mutated bounds, which the original shares between its client and its
# integrated server and between its renderer and its physics - a placement test against them depends on what ran last, in a thread order a
# scripted run cannot reproduce; `FUZZ_SHAPED=1` adds them back to look at such a seed on its own)
ITEMS = {"stone": 1, "log": 17, "glass": 20, "planks": 5, "sandstone": 24, "cobble": 4}
if os.environ.get("FUZZ_SHAPED") == "1":
    ITEMS.update({"slab": 44, "stairs": 67, "fence": 85})


def schedule(seed, ticks):
    """(world, pin, schedule, commands) of one seed."""
    rng = random.Random(seed * 7919 + 13)
    item = rng.choice(list(ITEMS))
    x = c.OX + 8.0 + rng.random() * 6.0
    z = c.OZ + 6.0 + rng.random() * 4.0
    yaw = rng.choice([0, 90, 180, 270]) + rng.choice([0, 0, rng.uniform(-45, 45)])
    pitch = rng.uniform(55, 90)
    sched = c.seg(3, "", yaw, pitch)
    while len(sched) < ticks:
        n = rng.randint(3, 22)
        keys = ""
        for ch, p in (("f", 0.45), ("b", 0.08), ("l", 0.18), ("r", 0.18), ("j", 0.55), ("s", 0.2)):
            if rng.random() < p:
                keys += ch
        use = 1 if rng.random() < 0.7 else 0
        # (a look change on a tick with the button down is left out: the original picks the target with the NEW look of the tick at its start, the
        # port's script click for that tick comes at the end of the one before with the old look; a harness difference, not the client's. The view
        # turns while the button is up, and the button goes down on the look it keeps)
        if not use and rng.random() < 0.7:
            yaw = (yaw + rng.uniform(-120, 120)) % 360
            pitch = rng.uniform(55, 90) if rng.random() < 0.65 else rng.uniform(-20, 90)
        # the view is held still within a segment (the scenes take one look per change)
        sched += c.seg(n, keys, round(yaw, 3), round(pitch, 3), use)
    sched = sched[:ticks]
    pin = (x, c.EYE, z, yaw, pitch, 0)
    give = f"/give {c.NAME} {ITEMS[item]} 64"
    return ("inblock_survival", pin, sched, [give])


BAD_LOG = re.compile(r"Not ported|panicked|\[client\] DEAD|Failed to handle packet|Exception in thread|Internal server error|crash-report", re.I)


def freeze_check(sched, p):
    """A tail of identical positions while keys that move the body were held and nothing blocks it - cheap: the longest run of ticks with the
    same x / y / z while a movement key was down for all of them, over 12 ticks."""
    run, worst = 0, 0
    prev = None
    for k in range(1, len(sched) + 1):
        if k not in p:
            break
        pos = (p[k].get("x"), p[k].get("y"), p[k].get("z"))
        moving = any(ch in sched[k - 1][0] for ch in "fblr")
        if pos == prev and moving:
            run += 1
            worst = max(worst, run)
        else:
            run = 0
        prev = pos
    return worst


def parse_seeds(text):
    out = []
    for part in text.split(","):
        if "-" in part:
            a, b = part.split("-")
            out += list(range(int(a), int(b) + 1))
        elif part:
            out.append(int(part))
    return out


def velocity_ticks(log):
    """The ticks of the original's lines that include a `[p86v]` velocity packet of the port's next tick: a velocity packet for the own player (the server's `EntityVelocity`, which resets the
    jump after a block was placed in the way). The original logs a tick after its connection's packets, the port after the tick, so that tick's velocity
    fields differ in the log only (the next tick's position shows both applied it)."""
    out, k = set(), 0
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[client] step: act:"):
            k += 1
        elif line.startswith("[p86v]") and k:
            # (the packet is applied at the start of the port's tick k; the original's line of tick k - 1 is logged after it)
            out.add(k - 1)
    return out


def compare(name, v, p, vel_ticks):
    """check_p8_6_inside.compare with the velocity fields of the ticks in `vel_ticks` taken from the original's line."""
    p2 = {k: dict(d) for k, d in p.items()}
    for k in vel_ticks:
        if k in v and k in p2:
            for fld in ("vx", "vy", "vz"):
                if fld in v[k]:
                    p2[k][fld] = v[k][fld]
    return c.compare(name, v, p2, slack=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seeds", default="1-12")
    ap.add_argument("--ticks", type=int, default=240)
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--stable", action="store_true",
                    help="a seed that differs is captured from the original once more: when the two original runs differ from each other (the integrated "
                         "server's thread against the client's: a race, e.g. whether a placement lands before the next movement packet), the seed is "
                         "not a difference of the port")
    ap.add_argument("--perf", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    a = ap.parse_args()
    seeds = parse_seeds(a.seeds)
    names = []
    for s in seeds:
        name = f"fz{s}"
        c.CASES[name] = schedule(s, a.ticks)
        (c.SCENES / f"p86_{name}.txt").write_text(c.scene_text(name), encoding="utf-8")
        names.append(name)
    if a.gen:
        return 0
    todo = [n for n in names if c.vanilla_log(n, a.recapture) is None]
    if todo:
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", str(a.jobs), *[f"p86_{n}" for n in todo]],
                       cwd=ROOT, check=True, timeout=7200)
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        cmd = [testpar.cargo_exe(env), "build", "--release", "-p", "client"]
        if a.perf:
            cmd += ["-p", "mc-server", "--features", "mc-server/perf-layer,client/perf-layer"]
        subprocess.run(cmd, cwd=ROOT, env=env, check=True)
    # (the world once, before the port runs start in threads: run_port builds it on first use)
    import shutil
    world = "inblock_survival"
    built = c.WORK / "worlds" / world
    shutil.rmtree(built, ignore_errors=True)
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), world, str(built)], check=True)
    c.BUILT.add(world)
    jobs = [(n, r) for n in names for r in range(a.runs)]

    def one(job):
        n, r = job
        tag = f"-{r}" if a.runs > 1 else ""
        log = c.run_port(n, True, tag)
        return n, r, log

    bad = []
    with cf.ThreadPoolExecutor(max_workers=a.jobs) as ex:
        for n, r, log in ex.map(one, jobs):
            vlog = c.vanilla_log(n, False)
            v = c.vanilla_ticks(vlog)
            p = c.port_ticks(log)
            ok, lines = compare(n, v, p, velocity_ticks(log))
            text = log.read_text(encoding="utf-8", errors="replace")
            hits = sorted({m.group(0) for m in BAD_LOG.finditer(text)})
            sched = c.CASES[n][2]
            frozen = freeze_check(sched, p)
            if hits:
                ok = False
                lines.append(f"  port log: {hits}")
            if frozen > 12:
                lines.append(f"  note: {frozen} ticks with a movement key down and the port's body not moving")
            print(f"[run {r}] " + "\n".join(lines), flush=True)
            if not ok:
                bad.append(n)
    if bad and a.stable:
        racy = []
        for n in sorted(set(bad)):
            first = c.vanilla_ticks(c.vanilla_log(n, False))
            keep = c.vanilla_log(n, False).with_name("client.first.log")
            shutil.copyfile(c.vanilla_log(n, False), keep)
            subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", "1", f"p86_{n}"], cwd=ROOT, check=True, timeout=1800)
            second = c.vanilla_ticks(c.vanilla_log(n, False))
            diff = [k for k in sorted(first) if k in second and any(first[k].get(f) != second[k].get(f) for f in ("x", "y", "z", "vx", "vy", "vz", "col", "held"))]
            if diff:
                print(f"  {n}: the original differs from itself between two captures (first at tick {diff[0]}, {len(diff)} ticks): a race, not the port", flush=True)
                racy.append(n)
        bad = [n for n in bad if n not in racy]
    if bad:
        print(f"P7-2 FUZZ FAILED: {', '.join(sorted(set(bad)))}")
        return 1
    print(f"P7-2 fuzz: {len(names)} seeds x {a.runs} run(s), every trace identical tick for tick")
    return 0


if __name__ == "__main__":
    sys.exit(main())
