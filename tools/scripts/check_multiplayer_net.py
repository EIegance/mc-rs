"""Multiplayer scenarios beyond login and walking (D179 part 3): container windows, the survival inventory, attacking and
riding over the network, against our `mc_serve` or Mojang's ORIGINAL 1.6.4 server (`--server original`, started on
127.0.0.1 with online-mode=false through `run_reference.py`; offline accounts only, no Mojang server is contacted).

A scenario runs the Rust client with a script (`--do STEP|STEP|...`, see `run_script` in crates/client/src/main.rs), the
items are given on the server's console (`give NAME ID COUNT`), and the checks read what the client printed (`dump`) and
what the server says when the player comes back: the second session's window 0 is the server's own idea of the
inventory the first session left.

Run: python -I tools/scripts/check_multiplayer_net.py [--server rust|original] [--only menus,tables,entities,riding] [--no-build] [--keep]
Output: run/multiplayer-net[-original]/{server.log, *.log}
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import testpar  # noqa: E402
from check_multiplayer import OriginalServer, Proc, RustServer, free_port  # noqa: E402

NAME = "McTest"

# the items given: (id, count) in hotbar order
GIVES = [(4, 64), (5, 16), (58, 1), (54, 1), (61, 1), (263, 8), (4, 32), (17, 8), (280, 4)]


class Run:
    def __init__(self, a):
        self.a = a
        exe = ".exe" if os.name == "nt" else ""
        self.client = ROOT / "target" / "release" / f"mc-client{exe}"
        self.jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
        self.work = ROOT / "run" / ("multiplayer-net" if a.server == "rust" else "multiplayer-net-original")
        shutil.rmtree(self.work, ignore_errors=True)
        self.work.mkdir(parents=True)
        for d in ("game-a", "game-b", "game-c"):
            (self.work / d).mkdir()
        self.port = free_port()
        self.server = (RustServer if a.server == "rust" else OriginalServer)(self.work, self.port, a.seed, not a.no_build)
        self.results = []
        self.n = 0

    def start(self):
        self.server.start()
        if not self.server.proc.wait_for(self.server.ready, 600):
            print("the server did not start:\n" + self.server.proc.text()[-2000:], file=sys.stderr)
            raise SystemExit(1)

    def stop(self):
        try:
            if self.server.proc.p.poll() is None:
                self.server.proc.send("stop")
                end = time.time() + 30
                while time.time() < end and self.server.proc.p.poll() is None:
                    time.sleep(0.2)
        finally:
            self.server.proc.stop()

    def spawn(self, name, script, log, game="game-a", timeout=240, shot=None):
        """Starts a Rust client with a script; returns (Proc)."""
        cmd = [str(self.client), "--jar", str(self.jar), "--gameDir", str(self.work / game), "--username", name, "--no-tips",
               "--connect", f"127.0.0.1:{self.port}", "--do", script]
        p = Proc(cmd, self.work / log)
        p.deadline = time.time() + timeout
        return p

    def finish(self, p, timeout=240):
        try:
            p.p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.check(False, f"{p.log.name}: the client did not finish in {timeout} s")
        p.stop()
        return p.text()

    def give(self, name, gives):
        for item, count in gives:
            self.server.proc.send(f"give {name} {item} {count}")
            time.sleep(0.5)

    def check(self, cond, what):
        print(("ok      " if cond else "FAILED  ") + what)
        self.results.append((cond, what))


def dumps(text):
    """{name: parsed dump} of the `[client] dump NAME: ...` lines."""
    out = {}
    for m in re.finditer(r"\[client\] dump (\S*): w0=\{([^}]*)\} cursor=(\S*) sel=(\d+)(?: open\[(\d+)\]=\{([^}]*)\} data=\(([^)]*)\))? health=(\S+) entities=\[([^\]]*)\]", text):
        name, w0, cursor, sel, open_id, open_items, data, health, ents = m.groups()
        out[name] = {
            "w0": dict(kv.split("=", 1) for kv in w0.split()),
            "cursor": cursor,
            "sel": int(sel),
            "open_id": int(open_id) if open_id else None,
            "open": dict(kv.split("=", 1) for kv in (open_items or "").split()),
            "data": data,
            "health": float(health),
            "entities": ents.split(",") if ents else [],
        }
    return out


def steady(w0):
    """Window 0 without the crafting grid and result (transient: a close hands them back)."""
    return {k: v for k, v in w0.items() if int(k) >= 5}


def wait_login(run, name, timeout=120):
    end = time.time() + timeout
    while time.time() < end:
        if run.server.logged_in(run.server.proc.text(), name):
            return True
        time.sleep(0.2)
    return False


def scenario_menus(run):
    """The survival inventory over the network: the clicks of every mode that needs only the player's own window, the
    crafting grid and its result, then the server's own idea of the result (a second session)."""
    clicks = [
        "click:36,0,0", "click:9,0,0",            # pick up the cobblestone, put it in slot 9
        "click:9,1,0", "click:10,0,0",            # right click: half in the cursor, into slot 10
        "click:10,0,1",                           # shift click: slot 10 goes to the hotbar side
        "click:37,0,0", "click:1,1,0", "click:3,1,0",   # planks: one into each of the two left grid slots (vertical)
        "click:37,0,0",                           # the rest of the planks back
        "click:0,0,0", "click:11,0,0",            # the result (sticks) into slot 11
        "click:13,0,0", "click:14,1,0", "click:13,0,0",
        "click:38,0,2",                           # hotbar swap: slot 38 with hotbar slot 0 (button 0)
        "click:44,0,3",                           # middle click (pick block: creative only)
    ]
    script = "|".join(["look:0,90", "untilitem:44", "wait:10", "dump:start", "inv", "wait:5", *clicks, "wait:10", "dump:clicked", "esc", "wait:10", "dump:closed", "quit"])
    a = run.spawn(NAME, script, "menus-a.log")
    run.check(wait_login(run, NAME), "menus: the client is in")
    run.check(a.wait_for("step: look", 120), "menus: the client stands in the world, looking down")
    time.sleep(1.0)
    run.give(NAME, GIVES)
    text = run.finish(a)
    d = dumps(text)
    run.check({"start", "clicked", "closed"} <= set(d), "menus: the client printed its three dumps")
    if not {"start", "clicked", "closed"} <= set(d):
        print(text[-3000:])
        return
    run.check(len(d["start"]["w0"]) >= 9, f"menus: the server gave the items ({len(d['start']['w0'])} stacks)")
    run.check(d["clicked"]["cursor"] == "", "menus: nothing is left on the cursor after the clicks")
    # the second session: window 0 as the server saved it
    time.sleep(1.0)
    b = run.spawn(NAME, "|".join(["wait:20", "dump:again", "quit"]), "menus-b.log", game="game-b")
    text_b = run.finish(b)
    db = dumps(text_b)
    run.check("again" in db, "menus: the second session printed its dump")
    if "again" in db:
        same = steady(d["closed"]["w0"]) == steady(db["again"]["w0"])
        run.check(same, "menus: the client's inventory after the clicks is the server's")
        if not same:
            print("client:", steady(d["closed"]["w0"]))
            print("server:", steady(db["again"]["w0"]))
    return d


SCENARIOS = {"menus": scenario_menus}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original"), default="rust")
    ap.add_argument("--only", default="menus")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        pk = ["-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else [])
        subprocess.run([testpar.cargo_exe(env), "build", "--release", *pk], cwd=ROOT, env=env, check=True)
    run = Run(a)
    for f in (run.client, run.jar, *run.server.files()):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    run.start()
    try:
        for name in a.only.split(","):
            print(f"--- {name} ({a.server} server)")
            SCENARIOS[name](run)
    finally:
        run.stop()
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print("\nserver log (tail):\n" + run.server.proc.text()[-2500:])
        return 1
    print(f"multiplayer net checks passed ({a.server} server)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
