"""SNDAUDIT (client sound audit, 2026-10-24): every sound the own client asks its engine for, ORIGINAL client against the Rust client, tick for tick
(GPU job: run it on the PC).

    python -I tools/scripts/check_sound_audit.py [--cases a,b | --family steps,swim,...] [--seeds N] [--first S] [--ticks N] [--recapture]
                                                 [--no-build] [-j N] [--list] [--gen] [--runs N]

It is the MVAUDIT harness (tools/scripts/check_move_audit.py: the scene `sim=` of SceneShot.java drives the original's player with keys, angles and the
two mouse buttons, the port's `act:` script steps drive the Rust client; both on their own integrated server in the same saved world) over the world
`soundcourse` of tools/screens/sound_course.py, with one more thing recorded: every call that reaches the sound engine, before any filter
(SoundLog.java prints `SND ...` lines, the port's SoundEngine prints `[snd] ...` lines under MC_TRACE_P86).

A sound line is `jt k n name x y z vol pitch`: the kind (P positional, G gui, E entity loop, R record, L later, D delayed), `n` 1 when a packet handler
asked for it (the integrated server's thread decides WHEN such a sound reaches the client, to a tick or two: those are compared in order and by name,
volume and place, with the tick distance reported), 0 for what the client's own code made (compared tick for tick, in order). Pitches draw from the
entity's own unseeded Random in the original, so a pitch is compared against the formula's bounds of the sound (see PITCH_CLASSES) unless
`--exact-pitch`.

Goldens: oracle/golden-overlay/screens/sn_<case>/client.log.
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
import check_move_audit as ma  # noqa: E402
import check_p8_6_inside as p86  # noqa: E402
import move_course  # noqa: E402
import screens  # noqa: E402
import sound_course  # noqa: E402

SCENES = ROOT / "tools" / "screens" / "scenes"
WORK = ROOT / "run" / "sn"
EXE = p86.EXE
JAR = p86.JAR
NAME = "Hearer"
EYE = p86.EYE
BASE = p86.BASE
ASSIGN = threading.Lock()
BUILT = set()


def f32(s):
    return struct.unpack("f", struct.pack("f", float(s)))[0]


# ---- cases: name -> dict(world, pin, sched, cmds, strict)
# a schedule entry is (keys, yaw, pitch, use, (hold, click), slot)  (slot: the hotbar slot selected from this tick on, or None)

CASES = {}
FAMILIES = {}


def add(family, name, world, pin, sched, cmds=(), loose=False, events=()):
    CASES[name] = dict(world=world, pin=pin, sched=sched, cmds=list(cmds), loose=loose, family=family, events=list(events))
    FAMILIES.setdefault(family, []).append(name)


def sched5(items):
    out = []
    for it in items:
        keys, yaw, pitch, use = it[:4]
        att = it[4] if len(it) > 4 else (0, 0)
        slot = it[5] if len(it) > 5 else None
        out.append((keys, yaw, pitch, use, att, slot))
    return out


def walk_cases(seeds, first, ticks):
    """Seeded random walks (check_move_audit.gen_schedule) over the mosaic and row arenas (creative: steps only; survival: steps and falls)."""
    for survival in (False, True):
        for ai, aname in enumerate(sound_course.NAMES):
            if aname in ("blocks", "use", "portal"):
                continue
            for seed in range(first, first + seeds):
                name = f"{aname}{'S' if survival else ''}{seed}"
                rng = random.Random(0x5EED + ai * 1000 + seed)
                spots = sound_course.starts(ai, 6, seed)
                x, z = spots[seed % len(spots)]
                sched = ma.gen_schedule(rng, ticks, not survival, calm=True)
                add("walk" + ("_survival" if survival else ""), name, "soundcourse_survival" if survival else "soundcourse",
                    (x, EYE, z, sched[0][1], sched[0][2], 0), sched5([(k, y, p, u) for (k, y, p, u) in sched]))


def move_cases(seeds, first, ticks):
    """The movement audit's own arenas (water, lava, ice, soul sand, webs, stairs, ladders ...) with the sounds recorded."""
    for ai in (0, 1, 2, 3, 4):
        for seed in range(first, first + seeds):
            name = f"mv_{move_course.NAMES[ai]}{seed}"
            rng = random.Random(0xC0FFEE + ai * 1000 + seed)
            spots = move_course.starts(ai, 6, seed)
            x, z = spots[seed % len(spots)]
            sched = ma.gen_schedule(rng, ticks, True, calm=True)
            add("move", name, "movecourse", (x, EYE, z, sched[0][1], sched[0][2], 0), sched5([(k, y, p, u) for (k, y, p, u) in sched]))


def aim(px, pz, bx, bz, by=4.5):
    """The yaw / pitch of the eye (px, EYE, pz) looking at the point (bx, by, bz)."""
    import math
    dx, dz = bx - px, bz - pz
    yaw = -math.degrees(math.atan2(dx, dz))
    pitch = math.degrees(math.atan2(EYE - by, math.hypot(dx, dz)))
    return round(yaw, 3), round(pitch, 3)


PICK = {1, 4, 7, 45, 49, 87, 24, 98, 121, 112, 22, 133, 152, 173, 172, 43, 56, 61, 23, 42, 41, 57, 79}
AXE = {5, 17, 47, 25, 86, 103, 125, 58, 84}
SHOVEL = {13, 82, 2, 12, 88, 80}


def tool_slot(bid):
    return 0 if bid in PICK else 1 if bid in AXE else 2 if bid in SHOVEL else 3


def mine_cases():
    """Three clusters of 16 blocks (sound_course.RING): creative, a click and a short hold each; survival, a long hold each with the right tool."""
    x0, z0 = sound_course.origin(3)
    for c, (cx, cz) in enumerate(sound_course.CLUSTERS):
        px, pz = x0 + cx + 0.5, z0 + cz + 0.5
        mats = sound_course.ring_materials(c)
        for mode in ("C", "S"):
            sched = []
            for (dx, dz), mat in zip(sound_course.RING, mats):
                yaw, pitch = aim(px, pz, px + dx, pz + dz)
                slot = tool_slot(mat[0]) if mode == "S" else None
                if mode == "C":
                    sched += [("", yaw, pitch, 0, (0, 0), None)] * 2 + [("", yaw, pitch, 0, (1, 1), None)] + [("", yaw, pitch, 0, (1, 0), None)] * 5 + [("", yaw, pitch, 0, (0, 0), None)] * 2
                else:
                    sched += [("", yaw, pitch, 0, (0, 0), slot)] * 2 + [("", yaw, pitch, 0, (1, 1), None)] + [("", yaw, pitch, 0, (1, 0), None)] * 44 + [("", yaw, pitch, 0, (0, 0), None)] * 3
            sched[0] = sched[0][:5] + (sched[0][5] if sched[0][5] is not None else 0,)
            # (the fourth slot, the "hand" of the table, holds a stick: a drop picked up while the hand is empty would change the held stack and restart the dig)
            cmds = ["/give " + NAME + " 278 1", "/give " + NAME + " 279 1", "/give " + NAME + " 277 1", "/give " + NAME + " 280 1"] if mode == "S" else []
            add("mine_creative" if mode == "C" else "mine_survival", f"mine{mode}{c}", "soundcourse" if mode == "C" else "soundcourse_survival",
                (px, EYE, pz, sched[0][1], sched[0][2], 0), sched, cmds)


def use_cases():
    """Three rings of twelve interactive blocks (sound_course.use_layout): two right clicks on each from the middle cell (survival, an empty hand; the jukebox gets a disc)."""
    x0, z0 = sound_course.origin(4)
    for c, (cx, cz) in enumerate(sound_course.CLUSTERS):
        px, pz = x0 + cx + 0.5, z0 + cz + 0.5
        sched = [("", 0.0, 0.0, 0, (0, 0), 3)]
        for name, (dx, dz), side in sound_course.use_layout(c):
            tx, tz = px + dx, pz + dz
            by = 4.09 if name == "trapdoor" else 4.5
            if name in ("door", "door_open"):  # the slab on the near side of the cell
                near = {"E": (-0.4, 0), "W": (0.4, 0), "S": (0, -0.4), "N": (0, 0.4)}[side]
                tx, tz = tx + near[0], tz + near[1]
            yaw, pitch = aim(px, pz, tx, tz, by)
            slot = 0 if name == "jukebox" else 3
            sched += [("", yaw, pitch, 0, (0, 0), slot)] * 2 + [("", yaw, pitch, 1, (0, 0), None)] + [("", yaw, pitch, 0, (0, 0), None)] * 9
            sched += [("", yaw, pitch, 1, (0, 0), None)] + [("", yaw, pitch, 0, (0, 0), None)] * 8
        add("use", f"use{c}", "soundcourse_survival", (px, EYE, pz, 0.0, 0.0, 0), sched, ["/give " + NAME + " 2256 1"])


PLACE_ITEMS = [3, 5, 20, 35, 12, 44, 13, 78, 17]  # dirt, planks, glass, wool, sand, slab, gravel, snow layer, log


def place_cases():
    """Survival: nine kinds of block, two of each placed on the floor ring of a free spot of the 'blocks' arena (the server's packet 62 comes back to the placer too)."""
    x0, z0 = sound_course.origin(3)
    px, pz = x0 + 14.5, z0 + 14.5
    sched = []
    ring = sound_course.RING
    n = 0
    for slot, item in enumerate(PLACE_ITEMS):
        for rep_ in range(2):
            dx, dz = ring[n % len(ring)]
            n += 1
            yaw, pitch = aim(px, pz, px + dx, pz + dz, 4.0)
            sched += [("", yaw, pitch, 0, (0, 0), slot if rep_ == 0 else None)] * 2 + [("", yaw, pitch, 1, (0, 0), None)] + [("", yaw, pitch, 0, (0, 0), None)] * 6
    cmds = [f"/give {NAME} {item} 4" for item in PLACE_ITEMS]
    add("place", "place0", "soundcourse_survival", (px, EYE, pz, 0.0, 0.0, 0), [("", 0.0, 0.0, 0, (0, 0), 0)] + sched, cmds)


EAT_ITEMS = [(322, 0), (373, 8193), (335, 0)]  # golden apple, regeneration potion, milk bucket
THROW_ITEMS = [332, 368, 384]  # snowball, ender pearl, bottle o' enchanting (an egg hatches a chicken by chance)


def use_item_cases():
    """Survival, in a free spot: eating and drinking (held 40 ticks), throwing (a click each), a bow drawn 25 ticks and let go."""
    x0, z0 = sound_course.origin(3)
    px, pz = x0 + 14.5, z0 + 22.5
    yaw, pitch = 0.0, -10.0
    sched = [("", yaw, pitch, 0, (0, 0), 0)]
    cmds = []
    slot = 0
    for item, meta in EAT_ITEMS:
        cmds.append(f"/give {NAME} {item} 1 {meta}")
        sched += [("", yaw, pitch, 0, (0, 0), slot)] * 2 + [("", yaw, pitch, 1, (0, 0), None)] * 40 + [("", yaw, pitch, 0, (0, 0), None)] * 8
        slot += 1
    for item in THROW_ITEMS:
        cmds.append(f"/give {NAME} {item} 3")
        sched += [("", yaw, pitch, 0, (0, 0), slot)] * 2 + [("", yaw, pitch, 1, (0, 0), None)] + [("", yaw, pitch, 0, (0, 0), None)] * 8
        sched += [("", yaw, pitch, 1, (0, 0), None)] + [("", yaw, pitch, 0, (0, 0), None)] * 8
        slot += 1
    cmds += [f"/give {NAME} 261 1", f"/give {NAME} 259 1", f"/give {NAME} 262 16"]
    sched += [("", yaw, pitch, 0, (0, 0), slot)] * 2 + [("", yaw, pitch, 1, (0, 0), None)] * 25 + [("", yaw, pitch, 0, (0, 0), None)] * 20
    # flint and steel on the floor in front (fire.ignite from the server), twice
    slot += 1
    sched += [("", yaw, 45.0, 0, (0, 0), slot)] * 2 + [("", yaw, 45.0, 1, (0, 0), None)] + [("", yaw, 45.0, 0, (0, 0), None)] * 9
    sched += [("", yaw, 50.0, 1, (0, 0), None)] + [("", yaw, 50.0, 0, (0, 0), None)] * 9
    add("useitem", "useitem0", "soundcourse_survival", (px, EYE, pz, 0.0, 0.0, 0), sched, cmds)


def portal_cases():
    """Survival: walk into a lone portal block, stand 40 ticks (`portal.trigger` on the first tick; the 80 ticks of a survival player never pass), walk out."""
    x0, z0 = sound_course.origin(5)
    px, pz = x0 + 6.5, z0 + 10.5
    yaw = -90.0  # looking along +x
    sched = [("", yaw, 0.0, 0, (0, 0), 0)] * 5 + [("f", yaw, 0.0, 0, (0, 0), None)] * 26 + [("", yaw, 0.0, 0, (0, 0), None)] * 40
    sched += [("b", yaw, 0.0, 0, (0, 0), None)] * 40 + [("", yaw, 0.0, 0, (0, 0), None)] * 10
    add("portal", "portal0", "soundcourse_survival", (px, EYE, pz, yaw, 0.0, 0), sched)


def event_cases():
    """World events (packet 61) injected into both clients at the same tick, the world's Random seeded: names, volumes, places, distances, pitch formulas."""
    x0, z0 = sound_course.origin(3)
    px, pz = x0 + 14.5, z0 + 14.5
    bx, by, bz = int(px) + 3, 4, int(pz) + 2
    evs = []
    k = 3
    seed = 100

    def ev(t, x=bx, y=by, z=bz, data=0, g=0):
        nonlocal k, seed
        evs.append((k, t, x, y, z, data, g, seed))
        k += 3
        seed += 7

    for t in (1000, 1001, 1002, 1003, 1003, 1003, 1004, 1007, 1008, 1009, 1010, 1011, 1012, 1014, 1015, 1016, 1017, 1020, 1021, 1022, 2000, 2002, 2004, 2005):
        ev(t)
    for rec in (2256, 2257, 2260, 2267, 2268, 1, 0):  # records 13 .. 11, wait (2267 + 1), stone, nothing
        ev(1005, data=rec)
    ev(1005, data=0)
    for bid in (1, 5, 35 | (14 << 12), 20, 12, 2, 79, 42, 3, 13, 80, 17, 18, 0):
        ev(2001, data=bid)
    # distances: a sound is heard within 16 x max(1, volume) blocks
    for dist in (15, 16, 17, 100, 159, 161):
        ev(1000, x=int(px) + dist)
        ev(1008, x=int(px) + dist)
    for t in (1013, 1018):
        for dist in (5, 90):
            ev(t, x=int(px) + dist, g=1)
    ev(1013, x=int(px), y=4, z=int(pz), g=1)
    sched = [("", 0.0, 0.0, 0, (0, 0), 0)] + [("", 0.0, 0.0, 0, (0, 0), None)] * (k + 3)
    add("events", "events0", "soundcourse", (px, EYE, pz, 0.0, 0.0, 0), sched, events=evs)


def build_cases(a):
    CASES.clear()
    FAMILIES.clear()
    walk_cases(a.seeds, a.first, a.ticks)
    move_cases(a.seeds, a.first, a.ticks)
    mine_cases()
    event_cases()
    use_cases()
    portal_cases()
    place_cases()
    use_item_cases()


# ---- scene / script

def scene_text(name):
    c = CASES[name]
    sched = c["sched"]
    n = len(sched)
    keys, looks, uses, atts, slots = [], [], [], [], []
    last = (None, None, None, None)
    for k, (kk, yaw, pitch, use, att, slot) in enumerate(sched, 1):
        if slot is not None:
            slots.append(f"{k}:{slot}")
        if kk != last[0]:
            keys.append(f"{k}:{kk}")
        if (yaw, pitch) != last[1]:
            looks.append(f"{k}:{p86.f(yaw)},{p86.f(pitch)}")
        if use != last[2]:
            uses.append(f"{k}:{use}")
        if att != last[3]:
            atts.append(f"{k}:{att[0]},{att[1]}")
        last = (kk, (yaw, pitch), use, att)
    x, y, z, yaw, pitch, _ = c["pin"]
    lines = [
        f"# SNDAUDIT (check_sound_audit.py): {name}, {n} live ticks of scripted input; generated, do not edit",
        f"username={NAME}", f"world={c['world']}", "seed=1", f"x={x}", f"y={y}", f"z={z}", f"yaw={yaw}", f"pitch={pitch}",
        "tpfeet=1", "time=6000", "weather=clear", f"wait={BASE + n + 30}", "partial=0.5", f"sim={BASE}", "simlive=1", "sndlog=1",
        f"simkeys={';'.join(keys)}", f"simlook={';'.join(looks)}", f"simuse={';'.join(uses)}", f"simfreeze={n}",
    ]
    if any(s[4] != (0, 0) for s in sched):
        lines.append(f"simattack={';'.join(atts)}")
    if slots:
        lines.append(f"simslot={';'.join(slots)}")
    if c["events"]:
        lines.append("sndev=" + ";".join(":".join(str(int(v)) for v in ev) for ev in c["events"]))
    if c["cmds"]:
        lines.append("cmds=" + ";".join(c["cmds"]))
    return "\n".join(lines) + "\n"


def port_script(name):
    c = CASES[name]
    sched = c["sched"]
    # (the scene's own set-up commands, SceneShot: no mob spawning, fire or daylight cycle, noon, clear weather)
    steps = []
    for cmd in ["/gamerule doDaylightCycle false", "/gamerule doMobSpawning false", "/gamerule doFireTick false", "/time set 6000", "/weather clear 1000000"]:
        steps += [f"say:{cmd}", "wait:5"]
    for cmd in c["cmds"]:
        steps += [f"say:{cmd}", "wait:5"]
    pin = c["pin"]
    steps += [f"say:/tp {NAME} {pin[0]} {round(pin[1] - 1.62, 6)} {pin[2]}", "untiltp:2"]
    n = len(sched)
    attack = any(s[4] != (0, 0) for s in sched)
    for k, (kk, yaw, pitch, use, att, slot) in enumerate(sched, 1):
        nxt = sched[k] if k < n else ("", 0, 0, 0, (0, 0), None)
        a = f"act:{kk}/{yaw}/{pitch}/{nxt[3]}"
        if k == 1:
            x, y, z, pyaw, ppitch, ground = pin
            a += f"/pin={x},{y},{z},{pyaw},{ppitch},{ground}"
        else:
            a += "/"
        # (a step of its own costs a tick: the slot and the events ride on the act step)
        if slot is not None:
            a += f"/slot={slot}"
        evs = [";"[:0] + ",".join(str(int(v)) for v in ev[1:]) for ev in c["events"] if ev[0] == k]
        if evs:
            a += "/ev=" + ";".join(evs)
        if attack:
            # (the left button: read at the start of the port's tick k, as the original reads tick k's; the right button is read at the end of the
            # port's tick k, as the original reads tick k + 1's - the sounds it makes carry b=1)
            a += f"/lmb={att[0]},{att[1]}"
        steps.append(a)
    steps += ["wait:80", "quit"]
    # (the original stood pinned for 100 ticks, so every chunk of the arena had reached it; the port waits for them too)
    first = next(i for i, st in enumerate(steps) if st.startswith("act:"))
    return steps[:first] + ["wait:80"] + steps[first:]


# ---- logs

KV = re.compile(r"(\w+)=(\S*)")


def sound_of(line):
    d = dict(KV.findall(line))
    return dict(jt=int(d["jt"]), bias=int(d.get("b", "0")), k=d["k"], n=int(d["n"]), name=d["name"], pos=(f32(d["x"]), f32(d["y"]), f32(d["z"])), vol=f32(d["vol"]), pitch=f32(d["pitch"]),
                extra=" ".join(f"{a}={b}" for a, b in KV.findall(line) if a in ("delay", "id", "prio")))


def vanilla_events(log):
    """tick (SIM s) -> [sound]; the sounds of the tick whose SIM line is s carry jt = s + BASE - 1."""
    ev = {}
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("SND "):
            s = sound_of(line)
            ev.setdefault(s["jt"] + 1 - BASE, []).append(s)
    return ev


def port_events(log):
    """tick (the k-th act step) -> [sound], through the jt of the tick's [p86] line."""
    out, k = {}, 0
    jt_of = {}
    snd = []
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[client] step: act:"):
            k += 1
            continue
        if k and line.startswith("[p86]") and k not in jt_of:
            m = re.search(r"\bjt=(-?\d+)", line)
            if m:
                jt_of[k] = int(m.group(1))
        if line.startswith("[snd]"):
            snd.append(sound_of(line))
    by_jt = {v: kk for kk, v in jt_of.items()}
    for s in snd:
        kk = by_jt.get(s["jt"])
        if kk is not None:
            out.setdefault(kk + s["bias"], []).append(s)
    return out, jt_of


def golden_log(name, recapture):
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / f"sn_{name}" / "client.log"
        if log.exists() and not recapture and f"SIM frozen after live tick {len(CASES[name]['sched'])}" + chr(10) in log.read_text(encoding="utf-8", errors="replace") + chr(10):
            return log
    return None


def run_port(name, tag=""):
    c = CASES[name]
    work = WORK / f"{name}{tag}"
    shutil.rmtree(work, ignore_errors=True)
    game = work / "game"
    screens.write_options(game, dict(screens.BASE_OPTIONS))
    built = WORK / "worlds" / c["world"]
    with ASSIGN:
        if c["world"] not in BUILT:
            BUILT.add(c["world"])
            shutil.rmtree(built, ignore_errors=True)
            subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), c["world"], str(built)], check=True)
    shutil.copytree(built, game / "saves" / c["world"])
    script = work / "script.txt"
    script.write_text("\n".join(port_script(name)))
    log = work / "port.log"
    cmd = [str(EXE), "--jar", str(JAR), "--gameDir", str(game), "--username", NAME, "--no-tips", "--do", "@" + str(script), "--open", f"play:{c['world']}"]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_P86="1", MC_SOUND_TRACE="1", MC_SOUND="null", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS="60")
    with open(log, "w") as fh:
        p = bgproc.popen_background(cmd, stdout=fh, stderr=subprocess.STDOUT, env=env, cwd=ROOT)
        try:
            p.wait(timeout=600)
        except subprocess.TimeoutExpired:
            print(f"[sn] {name}: the port client timed out")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    return log


# ---- comparison

# the pitch of a sound the entity's Random draws: (lo, hi) of the formula; anything else is a fixed pitch. Names by prefix.
# (always applied: the pitch is drawn from another Random than the port's, or after draws the port makes elsewhere - the door's coin is Math.random, a
# potion's glass comes after the 8 + 100 particle draws of the same world Random)
ALWAYS_RANGES = [("random.door", (0.9, 1.0)), ("random.glass", (0.9, 1.0))]
PITCH_RANGES = [
    ("liquid.splash", (0.6, 1.4)),
    ("liquid.swim", (0.6, 1.4)),
    ("damage.hit", (0.8, 1.2)),
    ("random.fizz", (1.8, 3.4)),
    ("random.eat", (0.8, 1.2)),
    ("random.drink", (0.8, 1.2)),
    ("random.burp", (0.8, 1.2)),
    ("portal.trigger", (0.8, 1.2)),
]


def pitch_ok(name, a, b, exact):
    if a == b:
        return True
    for pre, (lo, hi) in ALWAYS_RANGES + ([] if exact else PITCH_RANGES):
        if name.startswith(pre):
            return lo - 1e-3 <= a <= hi + 1e-3 and lo - 1e-3 <= b <= hi + 1e-3
    return False


# sounds whose existence is a roll of the world's unseeded Random in the original (the random display ticks around the player): not compared
RANDOM_DISPLAY = ("liquid.lava", "liquid.lavapop", "liquid.water", "fire.fire", "portal.portal", "ambient.weather.rain")
# item and orb pickups: when they happen depends on where the unseeded Random of the drop threw the item (the oracle_* goldens compare them)
PICKUPS = ("random.pop", "random.orb")


def drop_random(evs, fizz=False):
    """`fizz`: the arenas with lava: where it meets water is the server's random tick, packets 61 / 62 of it come when they come."""
    return {k: [s for s in v if not s["name"].startswith(RANDOM_DISPLAY + PICKUPS) and not (fizz and s["name"] == "random.fizz")] for k, v in evs.items()}


def key_of(s):
    name = "random.door" if s["name"] in ("random.door_open", "random.door_close") else s["name"]  # (the coin is Math.random)
    # (a bite's volume is 0.5 + 0.5 * nextInt(2) of the entity's Random; a pickup's place is wherever the item lay)
    vol = None if name == "random.eat" else s["vol"]
    pos = None if name in ("random.pop", "random.orb") else s["pos"]
    return (s["k"], name, pos, vol, s["extra"])


def show(s):
    return f"{s['k']}{s['n']} {s['name']} @({s['pos'][0]:.3f},{s['pos'][1]:.3f},{s['pos'][2]:.3f}) vol {s['vol']} pitch {s['pitch']:.4f}"


def compare(name, v, p, n_ticks, exact_pitch, shown=10, net_slack=3, ordered=True, loose_pos=False):
    """Local sounds (n=0): per tick, in order. Packet sounds (n=1): over the whole case, ticks within `net_slack`; in order when `ordered`, else as a set
    (the pressure plates and the like are the integrated server thread's: which tick a plate lets go in is not the harness's to say); `loose_pos`: the places
    are not compared (a thrown bottle lands where its unseeded Random sent it)."""
    bad, lines = 0, []
    nloc = nnet = 0
    pitch_free = 0
    for k in range(1, n_ticks + 1):
        a = [s for s in v.get(k, []) if s["n"] == 0]
        b = [s for s in p.get(k, []) if s["n"] == 0]
        nloc += len(a)
        ok = len(a) == len(b) and all(key_of(x) == key_of(y) for x, y in zip(a, b))
        if ok:
            for x, y in zip(a, b):
                if not pitch_ok(x["name"], x["pitch"], y["pitch"], exact_pitch):
                    ok = False
                    break
                if x["pitch"] != y["pitch"]:
                    pitch_free += 1
        if not ok:
            bad += 1
            if bad <= shown:
                lines.append(f"  tick {k}: vanilla [{'; '.join(show(x) for x in a)}]  port [{'; '.join(show(y) for y in b)}]")
    va = [(k, s) for k in sorted(v) if 1 <= k <= n_ticks for s in v[k] if s["n"] == 1]
    pa = [(k, s) for k in sorted(p) if 1 <= k <= n_ticks for s in p[k] if s["n"] == 1]
    nnet = len(va)
    late = 0
    if loose_pos:
        va = [(k, dict(s, pos=None)) for k, s in va]
        pa = [(k, dict(s, pos=None)) for k, s in pa]
    if not ordered:
        va.sort(key=lambda ks: repr(key_of(ks[1])))
        pa.sort(key=lambda ks: repr(key_of(ks[1])))
        net_slack = 40
    if len(va) != len(pa) or any(key_of(x[1]) != key_of(y[1]) for x, y in zip(va, pa)):
        bad += 1
        lines.append(f"  packet sounds differ: vanilla {len(va)} port {len(pa)}")
        for (kx, x), (ky, y) in list(zip(va, pa)):
            if key_of(x) != key_of(y):
                lines.append(f"    first: tick {kx} {show(x)}   |   tick {ky} {show(y)}")
                break
        else:
            extra = va[len(pa):] or pa[len(va):]
            lines.append(f"    extra: {[(k, show(s)) for k, s in extra[:3]]}")
    else:
        late = sum(1 for (kx, _), (ky, _) in zip(va, pa) if abs(kx - ky) > net_slack)
        if late:
            bad += 1
            lines.append(f"  {late} packet sounds more than {net_slack} ticks apart")
    ok = bad == 0
    head = f"{name}: {n_ticks} ticks, {nloc} local sounds, {nnet} packet sounds, {pitch_free} random pitches" + ("" if ok else f", {bad} differences  <- FAIL")
    return ok, [head] + lines, dict(local=nloc, net=nnet)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seeds", type=int, default=2)
    ap.add_argument("--first", type=int, default=0)
    ap.add_argument("--ticks", type=int, default=300)
    ap.add_argument("--cases", default="", help="only these (names as --list prints them)")
    ap.add_argument("--family", default="", help="only these families")
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--exact-pitch", action="store_true")
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("-j", type=int, default=3)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--gen", action="store_true", help="only write the scene files")
    a = ap.parse_args()
    build_cases(a)
    names = [c for c in a.cases.split(",") if c]
    if not names:
        fams = [f for f in a.family.split(",") if f] or list(FAMILIES)
        names = [n for f in fams for n in FAMILIES.get(f, [])]
    if a.list:
        print("\n".join(f"{n}  [{CASES[n]['family']}]" for n in names))
        return 0
    for n in names:
        (SCENES / f"sn_{n}.txt").write_text(scene_text(n), encoding="utf-8")
    if a.gen:
        return 0
    if a.recapture:
        for n in names:
            shutil.rmtree(ROOT / "oracle" / "golden-overlay" / "screens" / f"sn_{n}", ignore_errors=True)
    for attempt in range(5):  # (bgproc's CreateDesktop fails now and then while other agents hold desktops)
        todo = [n for n in names if golden_log(n, False) is None]
        if not todo:
            break
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", "-j", str(a.j), *[f"sn_{n}" for n in todo]], cwd=ROOT, timeout=7200)
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)

    def one(n):
        vlog = golden_log(n, False)
        v = vanilla_events(vlog)
        vt = p86.vanilla_ticks(vlog)
        res = []
        for r in range(a.runs):
            plog = run_port(n, f"-{r}" if a.runs > 1 else "")
            pe, jt_of = port_events(plog)
            pt = ma.port_ticks(plog)
            ticks = min(len(CASES[n]["sched"]), max(jt_of, default=0))
            # the bodies first: a sound after the first tick the two bodies differ at is a movement difference, not a sound one
            bok, blines, first = ma.compare(n, vt, pt, CASES[n]["sched"], shown=3) if CASES[n]["family"].startswith(("walk", "move")) else (True, [], None)
            note = []
            if not bok and first is not None:
                ticks = min(ticks, first[0] - 1)
                note = [f"  BODY differs at tick {first[0]} ({first[1]}): sounds compared up to tick {ticks} only"] + blines[1:4]
            fizz = CASES[n]["family"] == "move"
            fam = CASES[n]["family"]
            ok, lines, st = compare(n, drop_random(v, fizz), drop_random(pe, fizz), ticks, a.exact_pitch or fam == "events",
                                    ordered=fam in ("events", "use", "place", "useitem"), loose_pos=fam == "useitem")
            res.append((ok, lines + note, st))
        return n, res

    bad = []
    tot_local = tot_net = 0
    with ThreadPoolExecutor(max_workers=a.j) as ex:
        for n, res in ex.map(one, names):
            for ok, lines, st in res:
                print("\n".join(lines), flush=True)
                tot_local += st["local"]
                tot_net += st["net"]
                if not ok:
                    bad.append(n)
    if bad:
        print(f"SNDAUDIT FAILED: {len(set(bad))} of {len(names)}: {', '.join(sorted(set(bad)))}")
        return 1
    print(f"SNDAUDIT: {len(names)} cases identical ({tot_local} local sounds tick for tick, {tot_net} packet sounds in order)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
