"""Live re-check of the playtest-2 items (P19 - P21) on the integrated server (single-player), and, for the client-side ones, on Mojang's ORIGINAL
server as the reference (`--server original`, 127.0.0.1, offline accounts). Reuses the harness of check_multiplayer_net.py: the Rust client plays a
`--do` script in a small world (tools/screens/build_world_p2.py), and the checks read what it printed.

Run: python -I tools/scripts/check_playtest2.py [--server integrated|original] [--only lead,ender,...] [--no-build]
Scenarios: lead ender silver plate piston dig cart beacon table web noweb
Every scenario prints its raw observations (`obs`), then `ok` / `FAILED` lines.
"""
import os
import re
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as cmn  # noqa: E402
import subprocess  # noqa: E402

P2 = ROOT / "tools" / "screens" / "build_world_p2.py"


def world(self, name):
    if name not in self.worlds:
        import shutil
        d = ROOT / "run" / f"{name}_world"
        shutil.rmtree(d, ignore_errors=True)
        script = P2 if name.startswith("p2") else ROOT / "tools" / "screens" / "build_world.py"
        subprocess.run([sys.executable, "-I", str(script), name, str(d)], check=True)
        self.worlds[name] = d
    return self.worlds[name]


cmn.Run.world = world


def play(run, name, steps, log, console=(), gives=(), timeout=240):
    """One client with the script `steps`; once it is in the world (its first step done) the console lines go to the server and the items are given."""
    a = run.spawn(name, "|".join(["wait:1", *steps]), log)
    run.check(cmn.wait_login(run, name), f"{name}: the client is in")
    if not a.wait_for("step: wait:1", 120):
        raise cmn.Abort("the client did not reach its scripted steps within 120 s (harness failure)")
    time.sleep(1.0)
    for line in console:
        run.server.proc.send(line.replace("NAME", name))
        time.sleep(0.4)
    if gives:
        run.give(name, list(gives))
    text = run.finish(a, timeout=timeout)
    show = os.environ.get("P2_SHOW")
    if show:
        for line in text.splitlines():
            if re.search(show, line):
                print("log      " + line[:300])
    return text


def dump_of(text, tag):
    m = re.search(r"\[client\] dump " + re.escape(tag) + r": (.*)", text)
    return m.group(1) if m else None


def field(d, key):
    m = re.search(re.escape(key) + r"=\[?([^\] ]*)", d or "")
    return m.group(1) if m else None


def anim_field(d, kind):
    m = re.search(r"anim=\{([^}]*)\}", d or "")
    return [a for a in (m.group(1).split("|") if m else []) if f":{kind}" in a]


def ents(d, kind):
    out = []
    for e in (field(d, "entities") or "").split(";"):
        head, _, at = e.partition("@")
        if head.partition(":")[2].lower() == kind.lower():
            out.append(tuple(float(v) for v in at.partition("#")[0].split(",")))
    return out


def blocks_lines(text):
    return re.findall(r"\[client\] blocks [-\d,]+: (\S+)", text)


def state_lines(text):
    return re.findall(r"\[client\] state pos (\S+) (\S+) (\S+) yaw (\S+) pitch (\S+) .*? health (\S+) xplevel (\S+)", text)


def obs(what, value):
    print(f"obs      {what}: {value}")


# ---------------------------------------------------------------- P19

def scenario_lead(run):
    """P19 leads: a lead used on a cow ties it (the lead is used up, the cow is led by the player), not an item dropped under it."""
    name = "McLeash"
    steps = ["untilitem:36", "slotitem:420", "wait:5", "untilentity:cow", "goto:cow", "wait:20", "dump:before", "use", "wait:15", "dump:after", "quit"]
    text = play(run, name, steps, "lead.log", gives=[(420, 1)])
    b, a = dump_of(text, "before"), dump_of(text, "after")
    run.check(b is not None and a is not None, "lead: the dumps were printed")
    if b is None or a is None:
        print(text[-2500:])
        return
    slot = lambda d: (re.search(r"36=(\S+)", d) or [None, None])[1]  # noqa: E731
    obs("lead", f"hotbar slot 0 before {slot(b)}, after {slot(a)}")
    obs("lead anim", anim_field(a, "Cow"))
    items = [e for e in (field(a, "entities") or "").split(";") if "Item" in e]
    obs("lead items in the world", items)
    run.check(re.search(r"\b36=420\*1", b) is not None and re.search(r"\b36=420", a) is None, "lead: the lead was used up")
    run.check(any("leash=" in x and "leash=-1" not in x for x in anim_field(a, "Cow")) or any("leash=" in x and "leash=-1" not in x for x in (re.search(r"anim=\{([^}]*)\}", a).group(1).split("|"))),
              "lead: the cow is on the lead (held by an entity)")
    run.check(not items, "lead: no item was dropped in the world")


def scenario_ender(run):
    """P19 enderman: looking at an enderman in the eyes makes it angry (the stare, then it comes); looking away does not."""
    name = "McStarer"
    steps = ["look:0,0", "wait:40", "dump:away"] + ["lookatent:Enderman", "wait:3"] * 8 + ["dump:s1"] + ["lookatent:Enderman", "wait:3"] * 8 + ["dump:s2"] + ["lookatent:Enderman", "wait:3"] * 8 + ["dump:s3", "quit"]
    text = play(run, name, steps, "ender.log", console=["gamerule doMobSpawning false"])
    ds = {k: dump_of(text, k) for k in ("away", "s1", "s2", "s3")}
    run.check(all(ds.values()), "ender: the dumps were printed")
    if not all(ds.values()):
        print(text[-2500:])
        return
    for k, d in ds.items():
        obs(f"ender {k}", f"{[a for a in anim_field(d, 'ender')]} at {ents(d, 'Enderman')} player {field(d, 'pos')} health {field(d, 'health')}")
    run.check("angry=0" in "".join(anim_field(ds["away"], "ender")), "ender: not angry while the player looks away")
    run.check(any("angry=1" in "".join(anim_field(ds[k], "ender")) for k in ("s1", "s2", "s3")), "ender: angry after the stare")


def scenario_silver(run):
    """P19 silverfish: monster-egg stone mined in creative releases a silverfish."""
    name = "McBreaker"
    steps = ["untilcreative", "wait:10", "stand:266.5,249.0", "lookat:266.5,4.5,246.5", "wait:6", "dump:before", "attack", "wait:12", "dump:after", "quit"]
    text = play(run, name, steps, "silver.log", console=["gamemode 1 NAME", "gamerule doMobSpawning false"])
    b, a = dump_of(text, "before"), dump_of(text, "after")
    run.check(b is not None and a is not None, "silver: the dumps were printed")
    if b is None or a is None:
        print(text[-2500:])
        return
    obs("silver blocks", re.findall(r"\[client\] block \S+: \S+", text))
    obs("silver before/after silverfish", (len(ents(b, "Silverfish")), len(ents(a, "Silverfish"))))
    run.check(len(ents(b, "Silverfish")) == 0 and len(ents(a, "Silverfish")) >= 1, "silver: a silverfish came out of the broken monster-egg stone")


def scenario_plate(run):
    """P20 pressure plates: standing on a stone / wooden plate presses it (metadata 1) and the server tells the client."""
    name = "McPresser"
    steps = ["stand:262.5,249.0", "wait:5", "block:266,4,246", "block:270,4,246", "stand:266.5,246.5", "wait:3", "state:s", "block:266,4,246", "wait:5", "block:266,4,246",
             "stand:270.5,246.5", "wait:3", "state:w", "block:270,4,246", "wait:5", "block:270,4,246", "stand:272.5,249.0", "wait:40", "block:266,4,246", "block:270,4,246", "quit"]
    text = play(run, name, steps, "plate.log", console=["gamerule doMobSpawning false"])
    b = re.findall(r"\[client\] block (\d+),4,246: (\d+):(\d+)", text)
    obs("plate blocks (x, id, meta) in order", b)
    obs("plate player (x y z)", [x[:3] for x in state_lines(text)])
    run.check(len(b) == 8, "plate: the block lines were printed")
    if len(b) == 8:
        run.check(b[2][2] == "1" and b[3][2] == "1", f"plate: the stone plate is pressed under the player ({b[2]}, {b[3]})")
        run.check(b[4][2] == "1" and b[5][2] == "1", f"plate: the wooden plate is pressed under the player ({b[4]}, {b[5]})")
        run.check(b[6][2] == "0" and b[7][2] == "0", f"plate: both are released after the player left ({b[6]}, {b[7]})")


# ---------------------------------------------------------------- P20

def scenario_piston(run):
    """P20 pistons: a redstone block placed next to a piston; the client's blocks tick by tick (the piston extends after the event, the moving
    block between). Printed for both servers; the sequences are compared by eye / by the test of the two runs."""
    name = "McPusher"
    steps = ["untilcreative", "untilitem:36", "slotitem:152", "stand:272.5,250.0", "lookat:271.5,4.0,246.5", "wait:6", "blocks:270,4,246,270,6,246", "use"]
    steps += ["blocks:270,4,246,270,6,246"] * 16 + ["blocks:271,4,246,271,4,246", "quit"]
    text = play(run, name, steps, "piston.log", console=["gamemode 1 NAME"], gives=[(152, 1)])
    seq = blocks_lines(text)
    obs("piston cells (y4 y5 y6) per tick", seq)
    run.check(len(seq) >= 17, "piston: the block lines were printed")


def scenario_dig(run):
    """P20 the delay between blocks: a creative player holds the left button on a row of four stones; the tick each goes."""
    name = "McDigger"
    steps = ["untilcreative", "wait:10", "stand:264.5,244.5", "look:-90,0", "wait:8", "blocks:266,5,244,269,5,244", "leftdown"]
    steps += ["blocks:266,5,244,269,5,244"] * 30 + ["leftup", "quit"]
    text = play(run, name, steps, "dig.log", console=["gamemode 1 NAME"])
    seq = blocks_lines(text)
    obs("dig stones per tick", seq)
    gone = []
    for n, s in enumerate(seq[1:]):
        for k in range(4):
            if s[k * 4:k * 4 + 2] == "00" and k not in [g[0] for g in gone]:
                gone.append((k, n))
    obs("dig the tick each stone is gone (stone, tick)", gone)
    run.check(len(gone) == 4, "dig: all four stones were broken")
    if len(gone) == 4:
        gaps = [gone[i + 1][1] - gone[i][1] for i in range(3)]
        obs("dig gaps", gaps)
        run.check(all(5 <= g <= 7 for g in gaps), f"dig: a brief delay (about 5 ticks) between the blocks ({gaps})")


def scenario_cart(run):
    """P21 minecarts: the windows of a chest and of a hopper minecart open; the furnace minecart has no window (it takes coal)."""
    name = "McCarter"
    steps = ["untilitem:36", "stand:270.5,248.0", "slotitem:342", "lookat:268.5,4.1,246.5", "wait:4", "use", "wait:6",
             "slotitem:408", "lookat:270.5,4.1,246.5", "wait:4", "use", "wait:6", "slotitem:343", "lookat:272.5,4.1,246.5", "wait:4", "use", "wait:15", "dump:placed",
             "slot:8", "lookat:268.5,4.4,246.5", "wait:5", "use", "wait:25", "dump:chest", "esc", "wait:10", "lookat:270.5,4.4,246.5", "wait:5", "use", "wait:25", "dump:hopper", "esc", "wait:10",
             "lookat:272.5,4.4,246.5", "wait:5", "use", "wait:25", "dump:furnace", "esc", "wait:5", "slotitem:263", "lookat:272.5,4.4,246.5", "wait:5", "use", "wait:15", "dump:coal", "quit"]
    text = play(run, name, steps, "cart.log", console=["gamerule doMobSpawning false"], gives=[(342, 1), (408, 1), (343, 1), (263, 4)])
    d = cmn.dumps(text)
    need = ["placed", "chest", "hopper", "furnace", "coal"]
    run.check(all(k in d for k in need), "cart: the dumps were printed")
    if not all(k in d for k in need):
        print(text[-3000:])
        return
    obs("cart entities", d["placed"]["entities"])
    obs("cart windows", {k: (d[k]["kind"], d[k]["open_id"]) for k in ("chest", "hopper", "furnace")})
    run.check(d["chest"]["open_id"] is not None and d["chest"]["kind"] == "Chest", f"cart: the chest minecart opens a chest window ({d['chest']['kind']})")
    run.check(d["hopper"]["open_id"] is not None and d["hopper"]["kind"] == "Hopper", f"cart: the hopper minecart opens a hopper window ({d['hopper']['kind']})")
    obs("cart furnace window", d["furnace"]["open_id"])
    obs("cart coal before/after", (d["furnace"]["w0"].get("37"), d["coal"]["w0"].get("37"), d["coal"]["w0"]))


def scenario_beacon(run):
    """P20 beacons: the window, an iron ingot as the payment, Speed chosen (MC|Beacon); the effect reaches the player within 160 ticks.
    The client handles packets 41 / 42 / 44 (E1): the effect list and the speed attribute show in the dump (fx= / spd=)."""
    name = "McBeaconer"
    steps = ["untilitem:36", "stand:268.5,251.5", "lookat:268.5,4.5,248.5", "wait:5", "use", "untilopen", "wait:100", "dump:open", "click:28,0,1", "wait:10", "dump:paid",
             "screen:beacon:1,0", "wait:20", "dump:chosen", "wait:200", "dump:effect", "quit"]
    text = play(run, name, steps, "beacon.log", console=["gamerule doMobSpawning false"], gives=[(265, 1)], timeout=300)
    d = {k: dump_of(text, k) for k in ("open", "paid", "chosen", "effect")}
    run.check(all(d.values()), "beacon: the dumps were printed")
    if not all(d.values()):
        print(text[-3000:])
        return
    for k, v in d.items():
        m = re.search(r"open\[[^\]]*\]=\{[^}]*\}", v)
        obs(f"beacon {k}", f"{m.group(0) if m else 'no window'} fx={field(v, 'fx')}")
    run.check("1:0:" in (field(d["effect"], "fx") or ""), f"beacon: the player has Speed ({field(d['effect'], 'fx')})")
    spd = float(field(d["effect"], "spd") or 0)
    run.check(abs(spd - 0.1 * 1.2) < 1e-4, f"beacon: the movement speed is the walk speed +20% ({spd})")


def scenario_table(run):
    """P20 enchanting: a sword in the table's slot and the third button, with 30 levels: the levels are spent."""
    name = "McEnchanter"
    steps = ["untilitem:36", "stand:268.5,251.5", "lookat:268.5,4.4,248.5", "wait:5", "use", "untilopen", "wait:10", "dump:open", "click:28,0,1", "wait:10", "dump:placed",
             "screen:enchant:2", "wait:15", "dump:done", "quit"]
    text = play(run, name, steps, "table.log", console=["xp 30L NAME", "gamerule doMobSpawning false"], gives=[(276, 1)])
    d = {k: dump_of(text, k) for k in ("open", "placed", "done")}
    run.check(all(d.values()), "table: the dumps were printed")
    if not all(d.values()):
        print(text[-3000:])
        return
    for k, v in d.items():
        m = re.search(r"open\[[^\]]*\]=\{[^}]*\}", v)
        costs = re.search(r"ench=(\[[^\]]*\])", v)
        obs(f"table {k}", f"{m.group(0) if m else 'no window'} xp={field(v, 'xp')} costs={costs.group(1) if costs else None}")
    run.check("276" in re.search(r"open\[[^\]]*\]=\{([^}]*)\}", d["placed"]).group(1), "table: the sword is in the table's slot")
    lv = [int((field(d[k], "xp") or "0/0").split("/")[1]) for k in ("placed", "done")]
    run.check(lv[1] < lv[0], f"table: the levels were spent by the enchanting ({lv})")


# ---------------------------------------------------------------- P20 cobweb

def scenario_flight(run):
    """P20 cobwebs: a creative player flies north for 80 ticks; the web scenario has cobweb over the whole path from 6 blocks on."""
    name = "McFlyer"
    steps = ["untilcreative", "wait:10", "stand:264.5,252.5", "wait:5", "look:180,0", "state:a", "keys:j,2", "keys:,1", "keys:j,6", "keys:fj,20", "state:b", "keys:f,30", "state:c",
             "keys:f,30", "state:d", "wait:5", "state:e", "quit"]
    text = play(run, name, steps, "flight.log", console=["gamemode 1 NAME", "gamerule doMobSpawning false"])
    st = state_lines(text)
    obs("flight pos (x, y, z) after each phase", [(s[0], s[1], s[2]) for s in st])
    run.check(len(st) >= 5, "flight: the states were printed")
    return st


def scenario_web(run):
    st = scenario_flight(run)
    if st:
        run.check(float(st[-1][2]) < float(st[0][2]) - 1.0, f"web: the flyer moved north through the cobwebs (z {st[0][2]} -> {st[-1][2]})")


def scenario_noweb(run):
    scenario_flight(run)


SCEN = {"lead": scenario_lead, "ender": scenario_ender, "silver": scenario_silver, "plate": scenario_plate, "piston": scenario_piston, "dig": scenario_dig, "cart": scenario_cart,
        "beacon": scenario_beacon, "table": scenario_table, "web": scenario_web, "noweb": scenario_noweb}
for k, fn in SCEN.items():
    cmn.SCENARIOS[k] = fn
    cmn.WORLD_OF[k] = "p2" + k


if __name__ == "__main__":
    sys.exit(cmn.main())
