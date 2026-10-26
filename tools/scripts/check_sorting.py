"""Inventory sorting against a REAL server (EXT-SORT-4, docs/extensions/inventory-sorting-design.md 14.4): the Rust client's sorter (Inventory Sorting on)
plays against `mc_serve` or Mojang's ORIGINAL 1.6.4 server (`--server original`, loopback, offline accounts only), so that the extension is proved to work
on a vanilla server: it sends nothing but the window clicks (packet 102) a hand could make.

Per scenario one server on a fresh copy of the world `mp_sort` (tools/screens/build_world.py: `mp_containers` plus a hopper tower), one client that gets
35 stacks of mixed items by the server's `give`, scrambles the container with plain clicks, and then runs the sorting actions one after the other. After
each action the client prints its own window (`dump:L`) and then, after a `resync` click that makes the server send the whole window and the cursor,
the SERVER's (`dump:LT`). What is checked for each action:

  * the server's window is the planned target (the client prints `[sort] target wN: slot=id*count@damage ...`, the last plan of the action), and the
    client's own window is the server's;
  * the server's cursor is empty;
  * nothing is lost or duplicated: the multiset of (item, damage) counts over the player and the container is the one before the first action;
  * no transaction is refused (but the resync clicks), the sorter never re-planned, gave up or missed its target;
  * at the end a second session of the same player opens the container again and reads it from the server: it is what the first session left.

Scenarios: chest, dchest (double chest), ender, cartchest (chest minecart), dispenser, hopper, player (the survival inventory screen, no container),
creative (the creative inventory tab: slot packets 107) and tower (a chest with a hopper that PULLS out of it and one that PUSHES into it while it is sorted:
foreign changes, the re-plan path; afterwards every item of the tower's five containers is counted).
Actions of a container: R (key), Ctrl+R (remember) then R again after a scramble (the remembered layout comes back), Shift+R (Quick Stack), the player's
part (R over it), Restock (Shift+R over it), V (deposit), Ctrl+V (deposit all), Ctrl+R (forget).

    python -I tools/scripts/check_sorting.py [--server rust|original] [--latency MS] [--speed fast|normal|slow] [--only chest,tower,...] [--no-build]
    python -I tools/scripts/check_sorting.py --compare run/sorting-rust-lat0.json run/sorting-original-lat0.json
`--latency MS`: a proxy (`latency_proxy.py`) between the clients and the server with MS milliseconds of round trip (MS / 2 each way). Output:
run/sorting-<server>-lat<MS>/<scenario>/{server.log,*.log}, run/sorting-<server>-lat<MS>.json (`--out DIR` instead of run/) (the server's window after each action).
"""
import argparse
import json
import math
import random
import re
import shutil
import sys
import time
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as M  # noqa: E402
import check_containers as CC  # noqa: E402
import latency_proxy  # noqa: E402

C = CC.C

# the tower (build_world.py world_mp_sort): the centres to look at from the standing spot (273.5, 254.5)
TOWER_STAND = (273.5, 254.5)
M.CENTRES.update({
    "tower_feed": (273.5, 7.5, 251.5),
    "tower_push": (273.5, 6.5, 251.5),
    "tower_chest": (273.5, 5.5, 251.5),
    "tower_pull": (273.5, 4.5, 251.5),
})
# what the tower holds at the start (its world file): the chest's 27 cells, the puller, the pusher's feed
TOWER_CHEST = [(4, 30, 0), (265, 12, 0), (5, 64, 0), (276, 1, 0), (35, 20, 14), (260, 5, 0), (24, 64, 0), (264, 3, 0), (4, 20, 0), (280, 16, 0), (35, 7, 0), (297, 9, 0),
               (17, 40, 0), (257, 1, 120), (12, 64, 0), (351, 12, 4), (262, 50, 0), (332, 16, 0), (1, 33, 0), (320, 3, 0), (5, 9, 2), (46, 6, 0), (256, 1, 0), (50, 64, 0),
               (45, 3, 0), (13, 22, 0), (388, 2, 0)]
TOWER_PULL = [(7, 64, 0)] * 4 + [(3, 61, 0)]
TOWER_FEED = [(3, 6, 0)]

# 27 different stacks (every give a new stack), then five of kinds the first batch has at 64 (the player's Quick Stack and deposit have something to
# match), then a compass: the last give, the one the client waits for. 33 stacks: three inventory slots stay free.
GIVES = [(1, 64), (4, 64), (5, 64), (12, 64), (3, 64), (13, 22), (5, 9, 1), (17, 40), (20, 12), (35, 20), (35, 10, 14), (263, 30), (263, 7, 1), (265, 40), (266, 3),
         (264, 2), (280, 16), (50, 48), (262, 64), (261, 1), (267, 1, 30), (257, 1, 120), (276, 1), (260, 5), (297, 12), (332, 16), (331, 50),
         (1, 17), (4, 9), (5, 13), (12, 20), (3, 8), (345, 1)]
FIRST_BATCH = 27
TWIN_FIRST = [0, 1, 2, 3, 4]  # the first-batch stacks that have a twin in the second batch (always moved into the container)

SCENARIOS = {  # name -> (block to look at, container slots (0: window 0), kind of the window, remember works (a block is known), second-session opener)
    "chest": ("chest", 27, "Chest", True),
    "dchest": ("dchest", 54, "Chest", True),
    "ender": ("ender", 27, "Chest", True),
    "cartchest": ("cartchest", 27, "Chest", False),
    "dispenser": ("dispenser", 9, "Dispenser", True),
    "hopper": ("hopper", 5, "Hopper", True),
    "player": (None, 0, None, False),
    "creative": (None, 0, None, False),
    "tower": ("tower_chest", 27, "Chest", False),
}


def key(code, mods=()):
    """A key press as the keyboard would give it: the modifier keys held (`hold`, no event), the key, a moment, then everything let go."""
    s = [f"hold:{m}" for m in mods]
    s += [f"key:{code}", "wait:3", f"unkey:{code}"]
    s += [f"release:{m}" for m in mods]
    return s


R, V, SHIFT, CTRL = 19, 47, 42, 29


def inv_slot(n, i):
    """The window slot (a container window of n slots, or window 0 for n = 0) of the player's inventory index i (0-8 the hotbar, 9-35 the main part)."""
    if n == 0:
        return 36 + i if i < 9 else i
    return n + 27 + i if i < 9 else n + i - 9


def scramble(rng, n, swaps, lo=0, hi=None):
    """`swaps` swaps of two cells of the window slots lo..hi-1 (pick, put, put back: whatever the cells hold)."""
    hi = n if hi is None else hi
    out = []
    for _ in range(swaps):
        a, b = rng.sample(range(lo, hi), 2)
        out += [C(a), C(b), C(a)]
    return out


def seg(text, after, before):
    """The part of the client's log between the `after` dump line and the `before` dump line."""
    s = text.find(f"[client] dump {after}:") if after else 0
    s = 0 if s < 0 else (text.find("\n", s) if after else 0)
    e = text.find(f"[client] dump {before}:")
    return text[s:e if e >= 0 else len(text)]


def add(c, v):
    kind, rest = v.split("*")
    count, meta = rest.split("@")
    c[f"{kind}@{meta}"] += int(count)


def tally_open(d, n):
    """The (item, damage) -> count of the container's own n slots."""
    c = Counter()
    for s, v in d["open"].items():
        if int(s) < n and v:
            add(c, v)
    return c


def tally(d, n):
    """The (item, damage) -> count of the player (window 0 from the armour slots on) and the container's own n slots."""
    c = tally_open(d, n)
    for s, v in d["w0"].items():
        if int(s) >= 5 and v:
            add(c, v)
    return c


def last_target(segment):
    t = re.findall(r"\[sort\] target w(\d+): ([^\n]*)", segment)
    if not t:
        return None
    w, body = t[-1]
    return int(w), dict(kv.split("=", 1) for kv in body.split())


class Plan:
    """The script of one scenario: the steps and, per label, what to check."""

    def __init__(self, a, n):
        self.a, self.n = a, n
        self.steps = []
        self.labels = []  # (label, kind, notes)
        self.wait = 8 + math.ceil(a.latency / 50.0) + 4  # ticks for the resync's answer

    def snap(self, label, kind, *actions):
        """Run `actions`, wait for the sorter, then the client's dump, the resync, the server's dump."""
        self.steps += [*actions, "untilsort", "wait:4", f"dump:{label}", "resync", f"wait:{self.wait}", f"dump:{label}T"]
        self.labels.append((label, kind))


def container_plan(a, name, rng):
    block, n, kind, can_remember = SCENARIOS[name]
    p = Plan(a, n)
    # the first batch's stacks go into the container (the twins always, the others by chance); the second batch stays
    inv = [i for i in range(FIRST_BATCH) if i in TWIN_FIRST or rng.random() < 0.6]
    rng.shuffle(inv)
    shift = [C(inv_slot(n, i), 0, 1) for i in inv]
    p.snap("setup", "setup", *shift, *scramble(rng, n, 30 if n >= 27 else 8))
    # R (the key), no mouse: the container
    p.snap("r", "sort", *key(R))
    if can_remember:
        p.snap("remember", "keep", *key(R, (CTRL,)))
        p.snap("mix", "keep", *scramble(rng, n, 20 if n >= 27 else 6))
        p.snap("r2", "sort", *key(R))
    else:
        p.snap("mix", "keep", *scramble(rng, n, 20 if n >= 27 else 6))
    p.snap("quick", "sort", *key(R, (SHIFT,)))
    p.snap("psort", "sort", "sort:player")
    p.snap("restock", "sort", "sort:player:shift")
    # (what the deposits move: shift-clicks take stacks out of the container first)
    takes = rng.sample(range(n), min(n, 10 if n >= 27 else 3))
    p.snap("take", "keep", *[C(s, 0, 1) for s in takes])
    p.snap("deposit", "sort", *key(V))
    takes = rng.sample(range(n), min(n, 10 if n >= 27 else 3))
    p.snap("take2", "keep", *[C(s, 0, 1) for s in takes])
    p.snap("depositall", "sort", *key(V, (CTRL,)))
    if can_remember:
        p.snap("forget", "keep", *key(R, (CTRL,)))
        p.snap("r3", "sort", *key(R))
    return p, block, n, kind


def player_plan(a, rng):
    p = Plan(a, 0)
    p.snap("setup", "setup", *scramble(rng, 0, 25, 9, 45))
    p.snap("r", "sort", *key(R))
    p.snap("mix", "keep", *scramble(rng, 0, 25, 9, 45))
    p.snap("psort", "sort", "sort:player")
    p.snap("mix2", "keep", *scramble(rng, 0, 12, 9, 36))
    p.snap("r2", "sort", *key(R))
    p.snap("restock", "sort", "sort:player:shift")
    return p


def creative_plan(a, rng):
    """The scramble is made in survival (the creative screen's slot numbers are its own); then the console puts the player in creative mode."""
    p = Plan(a, 0)
    p.snap("setup", "setup", *scramble(rng, 0, 25, 9, 45))
    p.steps += ["esc", "wait:5", "untilcreative", "wait:8", "tab:11", "inv", "wait:10"]
    p.snap("r", "sort", *key(R))
    p.snap("psort", "sort", "sort:player")
    return p


def tally_total(d):
    c = Counter()
    for s, v in d["w0"].items():
        if int(s) >= 5 and v:
            add(c, v)
    return c


def stacks_total(stacks):
    c = Counter()
    for s in stacks:
        item, count, meta = (*s, 0) if len(s) == 2 else s
        c[f"{item}@{meta}"] += count
    return c


class Sorting:
    """One scenario's run and its checks."""

    def __init__(self, run, a, name, transcript):
        self.run, self.a, self.name, self.tr = run, a, name, transcript

    def env(self):
        # (the tower's sort must last long enough for a hopper to reach it: Slow, one click every second tick)
        speed = "slow" if self.name == "tower" else self.a.speed
        return {"MC_OPT_INV_SORT": "on", "MC_OPT_INV_SORT_SPEED": speed, "MC_OPT_INV_SORT_CHEST": self.a.order, "MC_OPT_INV_SORT_INVENTORY": self.a.order,
                "MC_ENCH_DEBUG": "1"}

    def go(self):
        name, run = self.name, self.run
        rng = random.Random(f"{self.a.seed}-{name}")
        pname = "McS" + name[:10]
        block, n, kind, _ = SCENARIOS[name]
        if name == "tower":
            return self.go_tower(pname)
        if name == "player":
            p = player_plan(self.a, rng)
            opener = ["inv", "wait:5"]
        elif name == "creative":
            p = creative_plan(self.a, rng)
            opener = ["inv", "wait:5"]
        else:
            p, block, n, kind = container_plan(self.a, name, rng)
            opener = [*M.at(block), "use", "untilopen", "wait:12"]
        sentinel = len(GIVES) - 1  # (the compass lands on the last inventory index)
        gives = list(GIVES)
        steps = [f"untilitem:{inv_slot(0, sentinel)}", "wait:10", *opener, "dump:open", *p.steps, "esc", "wait:10", "dump:closed", "quit"]
        a = run.spawn(pname, "|".join([*M.arrive(), *steps]), f"{name}-a.log", env=self.env())
        run.check(M.wait_login(run, pname), f"{pname}: the client is in")
        if not a.wait_for("step: look", 90) or "[client] DEAD" in a.text():
            raise M.Abort(f"{pname} did not reach the fixed spot alive (harness failure): " + a.text()[-400:])
        time.sleep(1.0)
        for g in gives:
            run.server.proc.send(f"give {pname} " + " ".join(str(x) for x in g))
            time.sleep(0.5)
        if name == "creative":
            if not a.wait_for("dump setupT:", 300):
                raise M.Abort("the creative scenario never got to its scrambled state (harness failure)")
            run.server.proc.send(f"gamemode 1 {pname}")
        text = run.finish(a, timeout=1500)
        self.check_run(text, p, n, kind, pname, block, opener)

    # ---- the checks ----

    def check_run(self, text, p, n, kind, pname, block, opener, hopper=False):
        run, name = self.run, self.name
        d = M.dumps(text)
        want = ["open", *[x for lab, _ in p.labels for x in (lab, lab + "T")], "closed"] if (n or name == "tower") else [*[x for lab, _ in p.labels for x in (lab, lab + "T")], "closed"]
        missing = [w for w in want if w not in d]
        run.check(not missing, f"{name}: the client printed all its dumps (missing {missing})")
        if missing:
            return
        for w in ("[client] panic", "panicked", "not ported", "Not ported"):
            if w in text:
                run.check(False, f"{name}: the client printed {w!r}: " + text[text.index(w) - 200:text.index(w) + 300])
        if kind:
            run.check(d["open"]["kind"] == kind, f"{name}: the window is a {kind} window ({d['open'].get('kind')})")
        base = tally(d["setupT"], n) if "setupT" in d else None
        # the items given: the state before the scramble is not dumped, so the baseline is the state after it (`setup`), and the given items are checked
        # against the stacks the harness handed out
        given = stacks_total(GIVES) if name != "tower" else None
        if given is not None and base is not None:
            run.check(base == given, f"{name}: the player and the container hold exactly the items given" + ("" if base == given else f" - differ: {dict((k, (base[k], given[k])) for k in set(base) | set(given) if base[k] != given[k])}"))
        resyncs = len(re.findall(r"\[client\] resync: transaction", text)) + len(re.findall(r"\[sort\] resync click", text))
        refused = re.findall(r"transaction (\d+) of window (\d+) refused", text)
        run.check(len(refused) <= resyncs, f"{name}: the server refused {len(refused) - resyncs} clicks besides the {resyncs} resyncs {refused[:6]}")
        prev = None
        done = {}
        for lab, lk in p.labels:
            c, t = d[lab], d[lab + "T"]
            segment = seg(text, prev, lab)
            prev = lab + "T"
            # the client's own window against the server's
            diffs = []
            for part in ("w0", "open", "cursor"):
                x, y = (M.steady(c[part]) if part == "w0" else c[part]), (M.steady(t[part]) if part == "w0" else t[part])
                if x != y:
                    diffs.append((part, [(k, x.get(k), y.get(k)) for k in sorted(set(x) | set(y), key=int) if x.get(k) != y.get(k)] if isinstance(x, dict) else (x, y)))
            run.check(not diffs, f"{name}/{lab}: the client's window is the server's" + (f" - differs: {diffs}" if diffs else ""))
            run.check(t["cursor"] == "", f"{name}/{lab}: the server's cursor is empty ({t['cursor']!r})")
            if base is not None and not hopper:
                now = tally(t, n)
                run.check(now == base, f"{name}/{lab}: nothing lost or duplicated" + ("" if now == base else f" - differ: {dict((k, (base[k], now[k])) for k in set(base) | set(now) if base[k] != now[k])}"))
            if lk == "sort" or lk == "keep":
                bad = [l for l in segment.splitlines() if l.startswith("[sort]") and re.search(r"refused|giving up|NOT reached|foreign|draining|no plan|plan \d+:|, [1-9]\d* re-plans|rescue|closed|ends", l)]
                if not hopper:
                    run.check(not bad, f"{name}/{lab}: the sorter went straight (no re-plan, refusal, drain or give-up)" + ("" if not bad else " - " + "; ".join(bad)[:500]))
            if lk == "sort":
                tg = last_target(segment)
                if tg is None:
                    why = re.findall(r"\[sort\] (nothing to sort[^\n]*|no plan[^\n]*)", segment)
                    print(f"note    {name}/{lab}: no plan was made ({why[:1]})")
                elif not hopper:
                    w, want_slots = tg
                    window = t["w0"] if w == 0 else t["open"]
                    wrong = [(s, v, window.get(s, "-")) for s, v in want_slots.items() if window.get(s, "-") != v]
                    run.check(not wrong, f"{name}/{lab}: the server's window is the plan's target ({len(want_slots)} slots)" + ("" if not wrong else f" - differs (slot, target, server): {wrong[:8]}"))
                    nothing_to_do = bool(re.search(r"\[sort\] window \d+ \S+: 0 clicks", segment))  # (already in place: no clicks, no `done` line)
                    if name == "creative":
                        run.check("creative sort:" in segment, f"{name}/{lab}: the sorter sent its slot packets (creative: no clicks)")
                    else:
                        run.check("layout reached" in segment or nothing_to_do, f"{name}/{lab}: the sorter reports its layout reached")
                    sent = re.findall(r"done: (\d+) clicks sent", segment)
                    if sent:
                        print(f"note    {name}/{lab}: {sent[-1]} clicks")
            done[lab] = t
            self.tr.setdefault(name, {})[lab] = {"w0": M.steady(t["w0"]), "open": t["open"], "cursor": t["cursor"],
                                                 "target": (lambda g: None if g is None else [g[0], g[1]])(last_target(segment))}
        # R after Ctrl+R gives back the layout the first R made (the same items)
        if "r2" in done and "r" in done and n:
            same = {k: v for k, v in done["r2"]["open"].items() if int(k) < n} == {k: v for k, v in done["r"]["open"].items() if int(k) < n}
            run.check(same, f"{name}: R after Ctrl+R gives back the remembered layout")
        if n and block and self.a.second:
            self.second(done, n, block, p.labels[-1][0], name)
        elif not n and self.a.second:
            time.sleep(1.5)
            again = M.second_session(run, "McS" + name[:10], name)
            run.check(again is not None, f"{name}: the second session printed its dump")
            if again:
                same = M.steady(again["w0"]) == M.steady(done[p.labels[-1][0]]["w0"])
                run.check(same, f"{name}: a new session reads the player's inventory as the first one left it" + ("" if same else f" - differs: {[(k, again['w0'].get(k), done[p.labels[-1][0]]['w0'].get(k)) for k in sorted(set(again['w0']) | set(done[p.labels[-1][0]]['w0']), key=int) if again['w0'].get(k) != done[p.labels[-1][0]]['w0'].get(k)][:8]}"))

    def second(self, done, n, block, last, name):
        run = self.run
        pn = "McS" + name[:10]
        time.sleep(1.5)
        # (with latency the saved position and the chunks around it arrive later: the raycast of the `use` needs them)
        settle = 20 + 8 * math.ceil(self.a.latency / 50.0)
        b = run.spawn(pn, "|".join([f"wait:{settle}", *M.at(block), "use", "untilopen", "wait:12", "dump:again", "quit"]), name + "-b.log", game="game-b", env=self.env())
        again = M.dumps(run.finish(b)).get("again")
        run.check(again is not None, f"{name}: the second session printed its dump")
        if again:
            last_t = done[last]
            x = {k: v for k, v in again["open"].items() if int(k) < n}
            y = {k: v for k, v in last_t["open"].items() if int(k) < n}
            run.check(x == y, f"{name}: a new session reads the container as the first one left it" + ("" if x == y else f" - differs: {[(k, x.get(k), y.get(k)) for k in sorted(set(x) | set(y), key=int) if x.get(k) != y.get(k)][:8]}"))
            same = M.steady(again["w0"]) == M.steady(last_t["w0"])
            run.check(same, f"{name}: a new session reads the player's inventory as the first one left it")

    def go_tower(self, pname):
        run = self.run
        a_ = self.a
        p = Plan(a_, 27)
        rng = random.Random(f"{a_.seed}-tower")
        # the sort under the hoppers' fire, then the hoppers run dry; every container of the tower is read afterwards
        look = lambda block: [f"lookat:{M.CENTRES[block][0]},{M.CENTRES[block][1]},{M.CENTRES[block][2]}", "wait:6"]
        reads = []
        for lab, blk in (("feed", "tower_feed"), ("push", "tower_push"), ("pull", "tower_pull")):
            reads += ["esc", "wait:10", *look(blk), "use", "untilopen", "wait:15", f"dump:{lab}"]
        steps = ["wait:15", *look("tower_chest"), "use", "untilopen", "wait:12", "dump:open"]
        p.snap("pre", "keep")
        p.snap("r", "hopper", *key(R))
        steps += p.steps + ["wait:200", "dump:dry", *reads, "esc", "wait:10", *look("tower_chest"), "use", "untilopen", "wait:15", "dump:chest"]
        # a last R when the hoppers are dry: the chest is sorted to its target
        p2 = Plan(a_, 27)
        p2.snap("final", "sort", *key(R))
        steps += p2.steps + ["esc", "wait:10", "dump:closed", "quit"]
        script = ["stand:273.5,254.5", "wait:10", "look:0,90", *steps]
        a = run.spawn(pname, "|".join(script), "tower-a.log", env=self.env())
        run.check(M.wait_login(run, pname), f"{pname}: the client is in")
        if not a.wait_for("step: look", 90) or "[client] DEAD" in a.text():
            raise M.Abort(f"{pname} did not reach the tower spot alive (harness failure): " + a.text()[-400:])
        text = run.finish(a, timeout=1500)
        d = M.dumps(text)
        want = ["open", "pre", "preT", "r", "rT", "dry", "feed", "push", "pull", "chest", "final", "finalT", "closed"]
        missing = [w for w in want if w not in d]
        run.check(not missing, f"tower: the client printed all its dumps (missing {missing})")
        if missing:
            return
        notes = [l for l in text.splitlines() if l.startswith("[sort]")]
        replans = [l for l in notes if "plan " in l and "clicks" in l and not l.startswith("[sort] window")]
        foreign = [l for l in notes if "foreign" in l or "refused" in l]
        print(f"note    tower: {len(notes)} sorter lines, {len(foreign)} foreign/refusal lines, {len(replans)} re-plans")
        for l in notes[:40]:
            print("        " + l)
        run.check(d["pre"]["kind"] == "Chest" and len(d["pre"]["open"]) >= 27, "tower: the chest is full at the start")
        # the sort ended in a consistent state: the client's window is the server's, the cursor empty
        c, t = d["r"], d["rT"]
        run.check(t["cursor"] == "", f"tower/r: the server's cursor is empty ({t['cursor']!r})")
        # every item of the tower (five containers) and the player, once the hoppers have run dry
        for lab, kind in (("feed", "Chest"), ("push", "Hopper"), ("pull", "Hopper"), ("chest", "Chest")):
            run.check(d[lab]["kind"] == kind, f"tower: {lab} is a {kind} window ({d[lab]['kind']})")
        total = Counter()
        for lab, nslots in (("feed", 27), ("push", 5), ("pull", 5), ("chest", 27)):
            total += tally_open(d[lab], nslots)
        total += tally_total(d["chest"])  # the player's own slots (window 0 from the armour on), counted once
        want_total = stacks_total(TOWER_CHEST + TOWER_PULL + TOWER_FEED)
        diff = {k: (want_total[k], total[k]) for k in set(want_total) | set(total) if want_total[k] != total[k]}
        run.check(not diff, f"tower: every item of the five containers and the player is accounted for ({sum(want_total.values())} items)" + ("" if not diff else f" - differs (item: want, got): {diff}"))
        # the final R, hoppers dry: the chest is the plan's target, the client's window the server's
        f, ft = d["final"], d["finalT"]
        seg_final = seg(text, "chest", "final")
        tg = last_target(seg_final)
        run.check(tg is not None, "tower: the last R planned something")
        if tg:
            w, slots = tg
            window = ft["open"]
            wrong = [(s, v, window.get(s, "-")) for s, v in slots.items() if window.get(s, "-") != v]
            run.check(not wrong, f"tower/final: the server's chest is the plan's target" + ("" if not wrong else f" - differs: {wrong[:8]}"))
        run.check(ft["cursor"] == "", "tower/final: the server's cursor is empty")
        # (the chest was read once more in `chest`; the player's slots are the same)
        run.check(tally(ft, 27) == tally(d["chest"], 27), "tower/final: the last R lost and duplicated nothing")
        run.check(f["open"] == ft["open"], "tower/final: the client's window is the server's")
        self.tr.setdefault("tower", {})["final"] = {"w0": M.steady(ft["w0"]), "open": ft["open"], "cursor": ft["cursor"], "target": None}
        # coverage: the hoppers reached the sorter
        run.check(bool(foreign) or bool(replans), "tower: a hopper changed the chest during the sort (a foreign change or a re-plan was logged)")


def compare(pa, pb):
    a, b = json.loads(Path(pa).read_text(encoding="utf-8")), json.loads(Path(pb).read_text(encoding="utf-8"))
    bad = 0
    for name in sorted(set(a) | set(b)):
        if name == "tower":
            continue  # (the hoppers' timing differs between the servers by design)
        if name not in a or name not in b:
            print(f"{name}: only in one of the runs")
            bad += 1
            continue
        for label in a[name]:
            if label not in b[name]:
                print(f"{name}/{label}: missing in B")
                bad += 1
                continue
            for part in ("w0", "open", "cursor", "target"):
                if a[name][label][part] != b[name][label][part]:
                    bad += 1
                    x, y = a[name][label][part], b[name][label][part]
                    if isinstance(x, dict) and isinstance(y, dict):
                        print(f"{name}/{label}/{part}: " + str([(k, x.get(k), y.get(k)) for k in sorted(set(x) | set(y)) if x.get(k) != y.get(k)][:10]))
                    else:
                        print(f"{name}/{label}/{part}: A {x!r} != B {y!r}")
    print("transcripts identical (the tower apart)" if not bad else f"{bad} differences")
    return 1 if bad else 0


class QuietRustServer(M.RustServer):
    """`mc_serve` with no monsters (the original server of these checks has spawn-monsters=false): a slime killed a player that stood for a minute."""

    def start(self):
        shutil.copytree(self.world_src, self.work / "world")
        self.proc = M.Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed), "--view", "4", "--spawn-protection", "0",
                            "--no-monsters"], self.work / "server.log", stdin=True)


M.RustServer = QuietRustServer


class SRun(M.Run):
    """`check_multiplayer_net.Run` with its own output directory."""

    def __init__(self, a):
        super().__init__(a)
        self.base = Path(a.out) / f"sorting-{a.server}-lat{a.latency}"
        shutil.rmtree(self.base, ignore_errors=True)
        self.base.mkdir(parents=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original"), default="rust")
    ap.add_argument("--only", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--latency", type=int, default=0, help="round trip in ms through latency_proxy.py")
    ap.add_argument("--speed", choices=("fast", "normal", "slow"), default="normal")
    ap.add_argument("--order", choices=("rows", "columns", "groups", "group_columns"), default="groups")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--out", default=str(ROOT / "run"), help="the directory of the logs and the transcript")
    ap.add_argument("--no-second", dest="second", action="store_false", help="skip the second session that reads the container back")
    ap.add_argument("--compare", nargs=2, metavar=("A", "B"))
    a = ap.parse_args()
    if a.compare:
        return compare(*a.compare)
    run = SRun(a)
    for f in (run.client, run.jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    names = a.only.split(",") if a.only else [n for n in SCENARIOS]
    for n in names:
        M.WORLD_OF[n] = "mp_sort"
    transcript = {}
    for n in names:
        print(f"--- {n} ({a.server} server, {a.latency} ms, {a.speed})")
        before = len(run.results)
        run.begin(n)
        proxy = None
        if a.latency:
            real = run.port
            proxy = latency_proxy.LatencyProxy(M.free_port(), real, a.latency / 2.0, 5.0).start()
            run.port = proxy.listen_port
        try:
            Sorting(run, a, n, transcript).go()
        except M.Abort as e:
            run.check(False, f"{n}: HARNESS ABORT: {e}")
        finally:
            tail = run.server.proc.text()[-2500:] if run.server else ""
            if proxy:
                proxy.stop()
            run.end()
        if any(not ok for ok, _ in run.results[before:]):
            print(f"\nserver log of {n} (tail):\n" + tail)
    out = Path(a.out) / f"sorting-{a.server}-lat{a.latency}.json"
    out.write_text(json.dumps(transcript, indent=1, sort_keys=True), encoding="utf-8")
    print("transcript:", out)
    bad = [w for ok, w in run.results if not ok]
    print(f"\n{len(bad)} checks FAILED" if bad else f"sorting checks passed ({a.server} server, {a.latency} ms)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
