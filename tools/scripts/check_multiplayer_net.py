"""Multiplayer scenarios beyond login and walking (D179 part 3): container windows, the survival inventory, attacking and
riding over the network, against our `mc_serve` or Mojang's ORIGINAL 1.6.4 server (`--server original`, started on
127.0.0.1 with online-mode=false through `run_reference.py`; offline accounts only, no Mojang server is contacted).

Every scenario starts its own server on a fresh copy of one deterministic world (`tools/screens/build_world.py mp_net`: a stone
floor, the world spawn at (264, 4, 250), and the blocks that open windows in a ring around the standing spot (272.5, 262.5)).
The Rust client walks to the standing spot by fixed waypoints, looks at a block's centre and uses it; the items are given on the
server's console (`give NAME ID COUNT`); the checks read what the client printed (`dump`) and what the server says when the player
comes back: the second session's window 0 is the server's own idea of the inventory the first session left.

A failure that comes from the set-up (a block out of reach, the wrong standing spot) is a bug of this harness, never a divergence.

D195 added: download (the body ticks and falls in empty chunks; the original server's own correction names a position the client sent),
sounds (packets 61 / 62), playerlist (201, Tab), creative / creativeinv (107), trade (100 type 6, MC|TrList, MC|TrSel), horse and horseride
(100 type 11, the inventory key on a horse), ridequit (a saved `Riding`), and riding now ends with the dismount on both servers.

``--server integrated`` (single-player, Slice 1.3): the client IS the server (`mc-client --integrated <copied world>`: the integrated server
thread and the memory connection); the "console" is the client's stdin (`MC_STDIN_CHAT=1`: `give X 4 64` is the player's chat line
`/give X 4 64`, the world is a cheats world, so the owner is an operator), and the "server log" is the client's own output. One player
at a time: the scenarios that need a second player at once (playerlist, sounds, download, pvp, remote_cart, remote_high, remote_boat) wait for LAN.

``--server lan`` (Open to LAN, Slice 1.5): the first client is the HOST (the integrated server of ``--server integrated``, the world of the
scenario, ``MC_LAN_HOST=127.0.0.1`` so that the listener, the pinger and the detector stay on the loopback); the harness publishes the game with
the console line ``publish`` (the chat command ``/publish``; the owner of the cheats world is an operator) and reads the port from the chat reply
"Local game hosted on port N"; every later client joins that port with ``--connect 127.0.0.1:N`` as a second player of the same world. The
"console" is the host's stdin (``give X 4 64`` is the host's chat line ``/give X 4 64``: lines sent before the host is up wait for it). Runs the
scenarios of two players at once (playerlist, sounds, download, pvp, pvpcrit, remote_cart, remote_high, remote_boat) and ``lanscreen``: the screens
(game menu -> Open to LAN with creative and cheats -> Start LAN World; the multiplayer screen's LAN list: the joiner is started on it, a detector
hears the host's pinger and the harness's ``MC_MENU_DO=screen:lan`` clicks the entry).

Run: python -I tools/scripts/check_multiplayer_net.py [--server rust|original|integrated|lan] [--only menus,tables,more,entities,riding,...] [--no-build]
Output: run/multiplayer-net[-original|-integrated|-lan]/<scenario>/{server.log, *.log}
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


class IntegratedProc:
    """The server's console of a single-player run: the clients it started, one at a time (the client is the server)."""

    def __init__(self):
        self.clients = []

    @property
    def p(self):
        return self

    def poll(self):
        return None if any(c.p.poll() is None for c in self.clients) else 0

    def live(self):
        return [c for c in self.clients if c.p.poll() is None]

    def text(self):
        return "".join(c.text() for c in self.clients)

    def wait_for(self, marker, timeout):
        end = time.time() + timeout
        while time.time() < end:
            if marker in self.text():
                return True
            time.sleep(0.1)
        return False

    def send(self, line):
        """A console line is a chat line of the player (the client adds the slash)."""
        live = self.live()
        if not live:
            raise Abort(f"console line {line!r}: no client is running (harness failure)")
        live[-1].send(line)

    def stop(self):
        for c in self.clients:
            c.stop()


class LanProc(IntegratedProc):
    """The console of a LAN run: the host's chat (the first client). Lines sent before the host is in the game wait for it."""

    def __init__(self):
        super().__init__()
        self.pending = []

    def send(self, line):
        if not self.clients:
            self.pending.append(line)
            return
        host = self.clients[0]
        if host.p.poll() is not None:
            raise Abort(f"console line {line!r}: the host client has ended (harness failure)")
        host.send(line)


class IntegratedServer:
    """What `RustServer` is to `mc_serve`, for the integrated server: the world copy, the client as the server."""

    kind = "integrated"
    ready = None
    stop_reason = "lost:"

    def __init__(self, work, port, seed, build, world_src=None):
        exe = ".exe" if os.name == "nt" else ""
        self.exe = ROOT / "target" / "release" / f"mc-client{exe}"
        self.work, self.world_src = work, world_src
        self.proc = IntegratedProc()

    def files(self):
        return [self.exe]

    def start(self):
        shutil.copytree(self.world_src, self.work / "world")

    def logged_in(self, text, name):
        return "[net] logged in:" in text

class LanServer(IntegratedServer):
    """The integrated server of the host client, published to the LAN: the login of the host is its own, the others' is the host's log."""

    kind = "lan"

    def __init__(self, work, port, seed, build, world_src=None):
        super().__init__(work, port, seed, build, world_src)
        self.proc = LanProc()
        self.host_name = None
        self.port = None  # the port of the published game

    def logged_in(self, text, name):
        if name == self.host_name:
            return bool(self.proc.clients) and "[net] logged in:" in self.proc.clients[0].text()
        return f"{name} [" in text and " logged in" in text


# the items given: (id, count) in hotbar order
GIVES = [(4, 64), (5, 16), (58, 1), (54, 1), (61, 1), (263, 8), (4, 32), (17, 8), (280, 4)]

# the world (tools/screens/build_world.py, world_mp): the standing spot and the blocks around it
STAND = (272.5, 262.5)
WAYPOINTS = [(273.5, 254.5), (273.5, 262.5), STAND]  # from the spawn area (z <= 254) through the gap between two blocks
CENTRES = {  # the centre of each block to look at (the eye is at 5.62)
    "table": (272.5, 4.5, 265.5),
    "chest": (269.5, 4.5, 262.5),
    "furnace": (275.5, 4.5, 262.5),
    "dispenser": (272.5, 4.5, 259.5),
    "enchant": (274.5, 4.4, 264.5),
    "brewing": (270.5, 4.4, 264.5),
    "anvil": (270.5, 4.5, 260.5),
    "hopper": (274.5, 4.4, 260.5),
}


def linger(run, ticks):
    """A LAN run: the first client is the host, and the game ends with it. A scenario whose first client is done before the other one
    keeps it in the world for `ticks` more ticks."""
    return [f"wait:{ticks}"] if run.a.server == "lan" else []


def arrive():
    """The script steps from the spawn area to the standing spot, ending looking at the floor (the marker the harness waits for)."""
    return [f"stand:{x},{z}" for x, z in WAYPOINTS] + ["wait:10", "look:0,90"]


def at(name):
    x, y, z = CENTRES[name]
    return [f"lookat:{x},{y},{z}", "wait:6"]


class Abort(Exception):
    """The check cannot go on (a timeout, the player died, the client did not come up): a harness failure, never a result."""


class Run:
    def __init__(self, a):
        self.a = a
        exe = ".exe" if os.name == "nt" else ""
        self.client = ROOT / "target" / "release" / f"mc-client{exe}"
        self.jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
        self.base = ROOT / "run" / {"rust": "multiplayer-net", "original": "multiplayer-net-original", "integrated": "multiplayer-net-integrated", "lan": "multiplayer-net-lan"}[a.server]
        shutil.rmtree(self.base, ignore_errors=True)
        self.base.mkdir(parents=True)
        self.worlds = {}  # the deterministic worlds built so far: {build_world name: directory}
        self.world_src = self.world("mp_net")
        self.results = []
        self.server = None
        self.work = None
        self.procs = []  # every process this run started: killed in `end`

    def world(self, name):
        """The directory of the world `tools/screens/build_world.py NAME` makes (built once per run)."""
        if name not in self.worlds:
            d = ROOT / "run" / f"{name}_world"
            shutil.rmtree(d, ignore_errors=True)
            subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), name, str(d)], check=True)
            self.worlds[name] = d
        return self.worlds[name]

    def begin(self, scenario):
        """A fresh server on a fresh copy of the world."""
        self.work = self.base / scenario
        self.work.mkdir()
        for d in ("game-a", "game-b"):
            (self.work / d).mkdir()
            # (a window that is not focused would open the game menu: `pauseOnLostFocus`)
            # (the integrated server's difficulty is the options': easy, as `mc_serve`'s default)
            (self.work / d / "options.txt").write_text("pauseOnLostFocus:false\n" + ("difficulty:1\n" if self.a.server in ("integrated", "lan") else ""))
        self.port = free_port()
        cls = {"rust": RustServer, "original": OriginalServer, "integrated": IntegratedServer, "lan": LanServer}[self.a.server]
        self.server = cls(self.work, self.port, self.a.seed, not self.a.no_build, world_src=self.world(WORLD_OF.get(scenario, "mp_net")))
        self.server.start()
        if self.server.ready is not None and not self.server.proc.wait_for(self.server.ready, 600):
            print("the server did not start:\n" + self.server.proc.text()[-2000:], file=sys.stderr)
            raise SystemExit(1)

    def end(self):
        for p in self.procs:
            try:
                p.stop()
            except Exception:
                pass
        self.procs = []
        if self.server is None:
            return
        if self.a.server in ("integrated", "lan"):
            self.server = None
            return
        try:
            if self.server.proc.p.poll() is None:
                self.server.proc.send("stop")
                end = time.time() + 30
                while time.time() < end and self.server.proc.p.poll() is None:
                    time.sleep(0.2)
        finally:
            self.server.proc.stop()
            self.server = None

    def publish_lan(self, host, name, screen):
        """The host client is in the game: the console's `publish` (or the script's own clicks on the screens, `screen`), then the port of the
        reply; what was sent to the console before the host existed follows."""
        if not host.wait_for("[net] logged in:", 240):
            raise Abort(f"{name}: the host client did not log in to its own server (harness failure): " + host.text()[-600:])
        if not screen:
            host.send("publish")
        if not host.wait_for("Local game hosted on port", 240):
            raise Abort(f"{name}: no 'Local game hosted on port' chat line (harness failure): " + host.text()[-600:])
        self.server.port = int(re.search(r"Local game hosted on port (\d+)", host.text()).group(1))
        for line in self.server.proc.pending:
            host.send(line)
            time.sleep(0.4)
        self.server.proc.pending = []

    def spawn(self, name, script, log, game="game-a", env=None, screen=False, lan_list=False):
        """`screen`: the first (host) client's script publishes by itself; `lan_list`: a joiner that starts on the multiplayer screen and clicks
        the LAN entry (`MC_MENU_DO`) instead of connecting to the port."""
        if self.a.server == "lan":
            host = not self.server.proc.clients
            env = {"MC_LAN_HOST": "127.0.0.1", **(env or {})}
            if host:
                self.server.host_name = name
                cmd = [str(self.client), "--jar", str(self.jar), "--gameDir", str(self.work / game), "--username", name, "--no-tips",
                       "--integrated", str(self.work / "world"), "--do", script]
                env = {"MC_STDIN_CHAT": "1", "MC_INTEGRATED_VIEW": "4", **env}
            elif lan_list:
                cmd = [str(self.client), "--jar", str(self.jar), "--gameDir", str(self.work / game), "--username", name, "--no-tips",
                       "--open", "multiplayer", "--do", script]
                env = {"MC_MENU_DO": "screen:lan", **env}
            else:
                if self.server.port is None:
                    raise Abort(f"{name}: the host's game was never published (harness failure)")
                cmd = [str(self.client), "--jar", str(self.jar), "--gameDir", str(self.work / game), "--username", name, "--no-tips",
                       "--connect", f"127.0.0.1:{self.server.port}", "--do", script]
            p = Proc(cmd, self.work / log, stdin=host, env={**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1", **env})
            self.procs.append(p)
            self.server.proc.clients.append(p)
            if host:
                self.publish_lan(p, name, screen)
            return p
        if self.a.server == "integrated":
            if self.server.proc.live():
                raise Abort(f"{name}: a second player at once needs LAN (slice 5): the single-player checks run one client at a time")
            cmd = [str(self.client), "--jar", str(self.jar), "--gameDir", str(self.work / game), "--username", name, "--no-tips",
                   "--integrated", str(self.work / "world"), "--do", script]
            env = {"MC_STDIN_CHAT": "1", "MC_INTEGRATED_VIEW": "4", **(env or {})}
        else:
            cmd = [str(self.client), "--jar", str(self.jar), "--gameDir", str(self.work / game), "--username", name, "--no-tips",
                   "--connect", f"127.0.0.1:{self.port}", "--do", script]
        # agents' test clients: at most 30 frames a second while unfocused (MC_BG_FPS, not vanilla; D205)
        p = Proc(cmd, self.work / log, stdin=self.a.server == "integrated", env={**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1", **(env or {})})
        self.procs.append(p)
        if self.a.server == "integrated":
            self.server.proc.clients.append(p)
        return p

    def finish(self, p, timeout=100):
        """Waits for the client to end; a timeout or a death aborts the check (everything started is killed by `end`)."""
        end = time.time() + timeout
        while p.p.poll() is None:
            if "[client] DEAD" in p.text():
                raise Abort(f"{p.log.name}: the player died (harness/setup failure, not a result)")
            if time.time() > end:
                raise Abort(f"{p.log.name}: the client did not finish in {timeout} s (harness failure)")
            time.sleep(0.3)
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
    pattern = (r"\[client\] dump (\S*): w0=\{([^}]*)\} cursor=(\S*) sel=(\d+)(?: open\[(\d+)/(\w+)[^\]]*\]=\{([^}]*)\} data=\(([^)]*)\))?"
               r" health=(\S+) pos=(-?[\d.]+),(-?[\d.]+),(-?[\d.]+) ride=(-?\d+) entities=\[([^\]]*)\](?:.*? xp=(\d+)/(\d+))?")
    for m in re.finditer(pattern, text):
        name, w0, cursor, sel, open_id, open_kind, open_items, data, health, px, py, pz, ride, ents, xp_total, xp_level = m.groups()
        out[name] = {
            "w0": dict(kv.split("=", 1) for kv in w0.split()),
            "cursor": cursor,
            "sel": int(sel),
            "open_id": int(open_id) if open_id else None,
            "kind": open_kind,
            "open": dict(kv.split("=", 1) for kv in (open_items or "").split()),
            "data": data,
            "health": float(health),
            "pos": (float(px), float(py), float(pz)),
            "ride": int(ride),
            "entities": ents.split(";") if ents else [],
            "xp": (int(xp_total), int(xp_level)) if xp_total is not None else None,
        }
        # the entity table: {name or kind: [(id, x, y, z)]}
        table = {}
        for ent in out[name]["entities"]:
            head, _, at_ = ent.partition("@")
            eid, _, ename = head.partition(":")
            at_, _, hp = at_.partition("#")
            x, y, z = (float(v) for v in at_.split(","))
            table.setdefault(ename, []).append((int(eid), x, y, z, float(hp) if hp else None))
        out[name]["table"] = table
    return out


def steady(w0):
    """Window 0 without the crafting grid and result (transient: a close hands them back)."""
    return {k: v for k, v in w0.items() if int(k) >= 5}


def wait_login(run, name, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        if run.server.logged_in(run.server.proc.text(), name):
            return True
        time.sleep(0.2)
    raise Abort(f"{name} did not log in within {timeout} s (harness failure)")


def start_player(run, name, steps, log, gives=GIVES, game="game-a"):
    """Starts a client that arrives at the standing spot, then runs `steps`; the items are given once it stands there looking down
    (the items thrown by the original server's `give` land at its feet and are picked up at once)."""
    a = run.spawn(name, "|".join([*arrive(), *steps]), log, game=game)
    run.check(wait_login(run, name), f"{name}: the client is in")
    if not a.wait_for("step: look", 90) or "[client] DEAD" in a.text():
        raise Abort(f"{name} did not reach the fixed spot alive within 90 s (harness failure): " + a.text()[-400:])
    run.check(True, f"{name}: the client stands at the fixed spot")
    time.sleep(1.0)
    if gives:
        run.give(name, gives)
    return a


def second_session(run, name, tag):
    """A new session of the same player: the server's own window 0 (what it saved when the first one left)."""
    time.sleep(1.0)
    b = run.spawn(name, "|".join(["wait:20", "dump:again", "quit"]), tag + "-b.log", game="game-b")
    return dumps(run.finish(b)).get("again")


def trace_of(text):
    """The `[trace]` lines (`MC_TRACE_BODY=1`) in order: ("tp", x, feet_y, z) for a position packet and
    ("tick", started, chunk_loaded, x, feet_y, z, on_ground, vy) for a tick of the body."""
    out = []
    for m in re.finditer(r"\[trace\] (?:teleport pos=(-?[\d.]+),(-?[\d.]+),(-?[\d.]+)|body started=(\w+) chunk=(\w+) pos=(-?[\d.]+),(-?[\d.]+),(-?[\d.]+) ground=(\w+) vy=(-?[\d.]+))", text):
        g = m.groups()
        if g[0] is not None:
            out.append(("tp", float(g[0]), float(g[1]), float(g[2])))
        else:
            out.append(("tick", g[3] == "true", g[4] == "true", float(g[5]), float(g[6]), float(g[7]), g[8] == "true", float(g[9])))
    return out


def free_fall(y0, n):
    """`n` ticks of `LivingEntity.travel` in the air from rest: the move with the old motion, then gravity and drag."""
    ys, vy = [], 0.0
    y = y0
    for _ in range(n):
        y += vy
        ys.append(y)
        vy = (vy - 0.08) * 0.9800000190734863
    return ys


def fall_runs(tr):
    """The runs of consecutive ticks of the body whose chunk is missing, each started by the first tick or a position packet:
    [(after_teleport, [ticks])]."""
    runs, cur, after = [], [], False
    for e in tr:
        if e[0] == "tp":
            if cur:
                runs.append((after, cur))
            cur, after = [], True
        elif e[2]:
            if cur:
                runs.append((after, cur))
            cur = []
        else:
            cur.append(e)
    if cur:
        runs.append((after, cur))
    return runs


def scenario_download(run):
    """D195 part 1: the body ticks while its chunk is missing (`ClientChunkCache.hasChunk` is always true), so it falls during the
    terrain download, and after a teleport to a place whose chunks are not there yet (the console's `tp`). Every run of ticks without the
    chunk must be the free fall of `LivingEntity.travel` from rest (the spawn point's (8.5, 65, 8.5) before the first position packet,
    the server's position after one); the real server must accept all of it, and the other player must see where it ends up."""
    name, peer = "McFall", "McSeer"
    a = run.spawn(name, "|".join(["wait:30", "dump:ready", "wait:300", "dump:end", "quit"]), "download-a.log", env={"MC_TRACE_BODY": "1"})
    run.check(wait_login(run, name), f"{name}: the client is in")
    if not a.wait_for("step: dump:ready", 90):
        raise Abort("the client did not get ready within 90 s (harness failure)")
    # a second player watches from the standing spot, then the first is sent 170 blocks away (twice: back again as well)
    b = run.spawn(peer, "|".join(["wait:100", "dump:seen", "quit"]), "download-b.log", game="game-b")
    run.check(wait_login(run, peer), f"{peer}: the client is in")
    time.sleep(2.0)
    run.server.proc.send(f"tp {name} 100.5 4 262.5")
    text = run.finish(a)
    tb = run.finish(b)
    tr = trace_of(text)
    ticks = [e for e in tr if e[0] == "tick"]
    run.check(len(ticks) >= 100, f"download: the body ticked {len(ticks)} times")
    run.check(any(e[0] == "tp" for e in tr[1:]), "download: the console's tp reached the client")
    runs = fall_runs(tr)
    print("download: %d ticks, runs without the chunk (after a teleport, ticks): %s" % (len(ticks), [(r[0], len(r[1])) for r in runs]))
    pre = [e for e in ticks if not e[1]]
    if pre:
        run.check(abs(pre[0][3] - 8.5) < 1e-9 and abs(pre[0][4] - 65.0) < 1e-9 and abs(pre[0][5] - 8.5) < 1e-9,
                  f"download: before the first position packet the body stands at the spawn point (8.5, 65, 8.5): {pre[0][3:6]}")
    run.check(any(after for after, _ in runs), "download: the body fell for some ticks in the missing chunk after the teleport")
    for after, r in runs:
        want = free_fall(r[0][4], len(r))
        got = [t[4] for t in r]
        run.check(all(abs(g - w) < 3e-6 for g, w in zip(got, want)) and not any(t[6] for t in r),
                  f"download: {len(r)} ticks {'after' if after else 'before'} the first position packet without the chunk are the free fall ({got[:3]}...)")
    # the server corrects a client that is in a block (`teleport(lastgood)`): the position it names is one the client really sent
    for i, e in enumerate(tr):
        if e[0] == "tp" and i > 0 and tr[i - 1][0] == "tick" and not tr[i - 1][2]:
            sent = [t[4] for t in tr[:i] if t[0] == "tick"]
            run.check(any(abs(e[2] - y) < 2e-6 for y in sent), f"download: the server's correction to y {e[2]:.6f} is a position the client sent")
    last = ticks[-1]
    d, db = dumps(text), dumps(tb)
    run.check("end" in d and "seen" in db, "download: both clients printed their dumps")
    if "end" in d and "seen" in db:
        mine = d["end"]["pos"]
        seen = db["seen"]["table"].get("player", db["seen"]["table"].get(name, []))
        print("download: final feet y %.4f ground %s; the other player sees %s" % (last[4], last[6], seen))
        run.check(bool(seen) and abs(seen[0][1] - mine[0]) < 1.0 and abs(seen[0][3] - mine[2]) < 1.0 and abs(seen[0][2] - (mine[1] - 1.62)) < 1.0,
                  f"download: the server's idea of the player is the client's ({mine} vs {seen})")
    slog = run.server.proc.text()
    bad = [l for l in slog.splitlines() if "moved wrongly" in l or "moved too quickly" in l or "Illegal" in l]
    run.check(not bad, f"download: the server accepted every position ({bad[:2]})")


def sounds_of(text):
    """The `[sound]` lines of a client run with `MC_SOUND=null MC_SOUND_LOG=1`: [(name, volume, pitch, (x, y, z))] (a GUI sound has no place)."""
    out = []
    for m in re.finditer(r"\[sound\] (\S+) -> \S+ volume=(\S+) pitch=(\S+)(?: at \((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\))?", text):
        n, v, p, x, y, z = m.groups()
        out.append((n, float(v), float(p), (float(x), float(y), float(z)) if x else None))
    return out


def scenario_sounds(run):
    """D195 part 5: the sounds of packets 61 (world events) and 62 (named sounds). One player walks to the standing spot, places a door
    and opens and closes it; another one, at the spawn, hears it: the footsteps (62, `step.stone`: the floor of the world is stone), the door's placing (62) and the
    door (61, event 1003, which the server does not send to the player who made it). The listener's sound log is read."""
    listener, actor = "McListen", "McNoisy"
    env = {"MC_SOUND": "null", "MC_SOUND_LOG": "1"}
    b = run.spawn(listener, "|".join(["stand:270.5,254.5", "wait:500", "dump:end", "quit"]), "sounds-b.log", game="game-b", env=env)
    run.check(wait_login(run, listener), f"{listener}: the client is in")
    steps = ["untilitem:36", "wait:10", "slot:0", "lookat:273.5,4.0,262.5", "wait:8", "use", "wait:15",
             "lookat:273.5,4.5,262.5", "wait:8", "use", "wait:15", "use", "wait:15", "dump:end", "quit"]
    a = start_player(run, actor, steps, "sounds-a.log", gives=[(324, 1)])
    ta = run.finish(a)
    tb = run.finish(b, timeout=120)
    sb = sounds_of(tb)
    names = sorted({s[0] for s in sb})
    print("sounds: the listener heard", names)
    if not sb:
        print(tb[-1500:])
    run.check(bool(sb), "sounds: the listener's sound log is not empty (the client found the assets)")
    steps_ = [s for s in sb if s[0].startswith("step.stone")]
    run.check(len(steps_) >= 4, f"sounds: footsteps of the walking player reached the listener ({len(steps_)} step.stone)")
    if steps_:
        run.check(all(abs(s[3][1] - 4.0) < 0.5 for s in steps_) and all(s[2] > 0 for s in steps_), "sounds: the footsteps are at the floor, with a pitch")
    # (the original's console `give` throws the item, which the player picks up with a pop; mc_serve's puts it in the inventory)
    cow = [s for s in sb if s[0].startswith("mob.cow.")]
    run.check(bool(cow), f"sounds: the world's cow is heard (62, {len(cow)} sounds)")
    door = [s for s in sb if s[0] in ("random.door_open", "random.door_close")]
    run.check(len(door) >= 2, f"sounds: the door's world event (1003) was played twice ({[(s[0], s[3]) for s in door]})")
    if door:
        run.check(all(s[3] == (273.5, 5.5, 262.5) and s[1] == 1.0 for s in door),
                  "sounds: the door's sound is at the door, full volume")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", ta))
    run.check(refused == 0, f"sounds: the server refused {refused} clicks")


def player_lists(text):
    """{dump name: [(player, ping)]} of the `list=[...]` part of the dumps (the client's player list, packet 201)."""
    out = {}
    for m in re.finditer(r"\[client\] dump (\S*): .* list=\[([^\]]*)\]", text):
        out[m.group(1)] = [(e.rpartition(":")[0], int(e.rpartition(":")[2])) for e in m.group(2).split(";") if e]
    return out


def scenario_playerlist(run):
    """D195 part 2: the player list (packet 201). Two players join and the first one's list holds both, in the order they joined, with
    pings the server measured; when the second leaves, the list drops it. The first holds Tab for a screenshot of the list."""
    first, second = "McListA", "McListB"
    shot = run.work / "playerlist.png"
    a = run.spawn(first, "|".join(["wait:20", "dump:alone", "untilentity:" + second, "wait:60", "dump:both", "hold:15", "wait:5", "shot:" + str(shot).replace("\\", "/"),
                                   "wait:5", "release:15", "untilnoentity:" + second, "wait:40", "dump:after", "quit"]), "playerlist-a.log")
    run.check(wait_login(run, first), f"{first}: the client is in")
    if not a.wait_for("step: dump:alone", 90):
        raise Abort("the first client did not get ready within 90 s (harness failure)")
    time.sleep(0.5)
    b = run.spawn(second, "|".join(["wait:100", "dump:peer", "quit"]), "playerlist-b.log", game="game-b")
    run.check(wait_login(run, second), f"{second}: the client is in")
    ta = run.finish(a)
    tb = run.finish(b)
    la, lb = player_lists(ta), player_lists(tb)
    print("playerlist:", la, lb)
    run.check({"alone", "both", "after"} <= set(la) and "peer" in lb, "playerlist: the clients printed their dumps")
    if not ({"alone", "both", "after"} <= set(la) and "peer" in lb):
        print(ta[-1500:])
        return
    run.check([n for n, _ in la["alone"]] == [first], f"playerlist: alone, the list is the player itself ({la['alone']})")
    run.check([n for n, _ in la["both"]] == [first, second], f"playerlist: both players are listed in the order they joined ({la['both']})")
    run.check([n for n, _ in lb["peer"]] == [first, second], f"playerlist: the second player's list has both ({lb['peer']})")
    run.check(all(p >= 0 for _, p in la["both"]), "playerlist: the pings are the server's (not negative)")
    run.check([n for n, _ in la["after"]] == [first], f"playerlist: the list drops the player who left ({la['after']})")
    run.check(shot.exists() and shot.stat().st_size > 20000, "playerlist: the screenshot with Tab held was saved")


def scenario_creative(run):
    """D195 part 4: the creative inventory over the network (packet 107, `CreativeMenuSlotPacket`). In creative mode the item list's
    clicks put stacks into the hotbar and throw one, the survival-inventory tab moves, throws and clears; the server's own window 0 (a
    second session) must be what the client had, and the thrown stacks are items in the world."""
    name = "McCreator"
    # (the stacks are thrown forward: looking down they would land at the player's feet and be picked up again by the second session)
    clicks_a = [
        "click:0,0,1", "click:45,0,0",            # the whole stack of list slot 0 into hotbar slot 0 (the packet names slot 36)
        "click:1,0,0", "click:46,0,0",            # one of the list's second item into hotbar slot 1
        "click:2,0,1", "click:47,1,0",            # a stack, one of it into hotbar slot 2 (right click)
        "click:-999,0,0",                         # the rest is thrown (packet 107, slot -1)
    ]
    steps = ["untilcreative", "wait:20", "look:0,0", "inv", "wait:10", "dump:open", *clicks_a, "wait:10", "dump:clicked", "esc", "wait:10", "dump:closed", "quit"]
    a = start_player(run, name, steps, "creative-a.log", gives=None)
    run.server.proc.send(f"gamemode 1 {name}")
    text = run.finish(a)
    d = dumps(text)
    ok = {"open", "clicked", "closed"} <= set(d)
    run.check(ok, "creative: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    w = d["closed"]["w0"]
    got = [w.get(str(k)) for k in (36, 37, 38)]
    run.check(got[0] is not None and got[0].split("*")[1].split("@")[0] == "64" and got[1] is not None and got[1].split("*")[1].split("@")[0] == "1" and got[2] is not None,
              f"creative: the hotbar slots hold what the clicks put there ({got})")
    items = [k for k in d["clicked"]["table"] if "item" in k.lower()]
    count = sum(len(d["clicked"]["table"][k]) for k in items)
    run.check(count >= 1, f"creative: the thrown stack is an item in the world ({count}: {items})")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"creative: the server refused {refused} clicks")
    again = second_session(run, name, "creative")
    run.check(again is not None, "creative: the second session printed its dump")
    if again:
        same = steady(d["closed"]["w0"]) == steady(again["w0"])
        run.check(same, "creative: the client's inventory after the clicks is the server's")
        if not same:
            print("client:", steady(d["closed"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_creativeinv(run):
    """The survival-inventory tab of the creative screen over the network: clicks on the player's own menu go out as the slots that
    changed (packet 107), a throw as slot -1, and the bin with shift clears all 45 slots (as `null` stacks)."""
    name = "McCreatorB"
    clicks = [
        "click:36,0,0", "click:9,0,0",            # slot 36's stack into slot 9
        "click:38,0,1",                           # shift click
        "click:37,0,4",                           # one thrown from slot 37 (packet 107, slot -1)
        "wait:8", "dump:moved",
        "click:44,0,0", "click:10,1,0",           # (right click: half into slot 10)
        "wait:8", "dump:before_clear",
        "click:45,0,1",                           # the bin with shift: every slot is cleared
    ]
    steps = ["untilitem:44", "untilcreative", "wait:10", "look:0,0", "tab:11", "inv", "wait:10", *clicks, "wait:10", "dump:cleared", "esc", "wait:10", "dump:closed", "quit"]
    a = start_player(run, name, steps, "creativeinv-a.log")
    run.server.proc.send(f"gamemode 1 {name}")
    text = run.finish(a)
    d = dumps(text)
    ok = {"moved", "before_clear", "cleared", "closed"} <= set(d)
    run.check(ok, "creativeinv: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    run.check(len(steady(d["before_clear"]["w0"])) >= 6, f"creativeinv: the player still has items before the bin ({len(steady(d['before_clear']['w0']))})")
    run.check(not steady(d["cleared"]["w0"]) or not any(v for v in steady(d["cleared"]["w0"]).values() if v), f"creativeinv: the bin cleared the inventory ({steady(d['cleared']['w0'])})")
    items = [k for k in d["moved"]["table"] if "item" in k.lower()]
    run.check(sum(len(d["moved"]["table"][k]) for k in items) >= 1, f"creativeinv: the thrown stack is an item in the world ({items})")
    again = second_session(run, name, "creativeinv")
    run.check(again is not None, "creativeinv: the second session printed its dump")
    if again:
        same = steady(d["closed"]["w0"]) == steady(again["w0"])
        run.check(same, "creativeinv: the client's inventory after the clicks is the server's")
        if not same:
            print("client:", steady(d["closed"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_trade(run):
    """D195 part 3: the trade window over the network (packet 100 type 6 and the `MC|TrList` plugin message, then `MC|TrSel`). The
    villager of the world has two known offers: 8 cobblestone for an emerald, and 2 sticks with a coal for a diamond. The window
    shows both (as the server listed them); an emerald is bought with the first selected, a diamond with the second (`page`)."""
    name = "McTrader"
    steps = [
        "wait:1", "look:0,90", "untilitem:44", "wait:10", "dump:pre", "goto:villager", "wait:10", "use", "untilopen", "wait:15", "dump:open",
        "click:30,0,0", "click:0,0,0", "wait:8", "dump:cobble", "click:2,0,1", "wait:8", "dump:emerald",        # offer 0: eight cobblestone
        "page:1", "wait:6", "click:0,0,1", "click:38,0,0", "click:0,0,0", "click:35,0,0", "click:1,0,0", "wait:8", "dump:sticks",
        "click:2,0,1", "wait:8", "dump:diamond",
        "click:0,0,1", "click:1,0,1", "wait:6",       # what is left of the payments goes back (a closed window throws it: the second session would pick it up)
        "esc", "wait:10", "dump:closed", "quit",
    ]
    a = run.spawn(name, "|".join(steps), "trade-a.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    # (the items are given once the player stands in the world: the gives of start_player, without its waypoints)
    if not a.wait_for("step: wait:1", 120):
        raise Abort("the client did not reach its scripted steps within 120 s (harness failure)")
    time.sleep(1.0)
    run.give(name, GIVES)
    text = run.finish(a, timeout=240)
    d = dumps(text)
    offers = re.search(r"dump open: .* offers=\[([^\]]*)\]", text)
    run.check(offers is not None and offers.group(1).count(";") == 1, f"trade: the window lists the two offers of the villager ({offers and offers.group(1)})")
    if offers:
        run.check(offers.group(1).startswith("4*8@0+->388*1@0:0/7;280*2@0+263*1@0->264*1@0:0/7"), f"trade: the offers are the villager's ({offers.group(1)})")
    need = ["open", "cobble", "emerald", "sticks", "diamond", "closed"]
    ok = all(k in d for k in need)
    run.check(ok, "trade: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    run.check(d["open"]["kind"] == "Trade", f"trade: the window opened as a trade window ({d['open']['kind']})")
    run.check(d["cobble"]["open"].get("2") == "388*1@0", f"trade: eight cobblestone show an emerald as the result ({d['cobble']['open'].get('2')})")
    # (a shift click on the result trades until the offer is used up or the payment runs out: 7 emeralds for 56 of the 64 cobblestone)
    run.check(any(v == "388*7@0" for v in d["emerald"]["w0"].values()) and d["emerald"]["w0"].get("36") == "388*7@0",
              f"trade: the shift click traded seven times ({d['emerald']['w0'].get('36')}, offer {d['emerald']['open'].get('2')})")
    run.check(d["sticks"]["open"].get("2") == "264*1@0", f"trade: with the second offer selected, sticks and a coal show a diamond ({d['sticks']['open'].get('2')})")
    run.check(any(v == "264*2@0" for v in d["diamond"]["w0"].values()), "trade: two diamonds are in the inventory (the second offer traded twice)")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"trade: the server refused {refused} clicks")
    again = second_session(run, name, "trade")
    run.check(again is not None, "trade: the second session printed its dump")
    if again:
        same = steady(d["closed"]["w0"]) == steady(again["w0"])
        run.check(same, "trade: the client's inventory after the trades is the server's")
        if not same:
            print("client:", steady(d["closed"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_horse(run):
    """D195 part 3: the horse window over the network (packet 100 type 11 with the horse's entity id). The player sneaks to the tame
    horse of the world and uses it: its window opens over the server's inventory (the saddle in slot 0); a horse armour goes
    into the armour slot, and when the window is opened again the server has it."""
    name = "McHorser"
    steps = [
        "wait:1", "look:0,90", "untilitem:36", "wait:10", "goto:horse", "wait:10", "sneak:on", "wait:4", "use", "untilopen", "wait:15", "dump:open",
        "click:29,0,0", "click:1,0,0", "wait:8", "dump:armour", "esc", "wait:10", "sneak:off", "wait:10", "dump:closed",
        "goto:horse", "wait:10", "sneak:on", "wait:4", "use", "untilopen", "wait:15", "dump:again", "esc", "wait:10", "dump:end", "quit",
    ]
    a = run.spawn(name, "|".join(steps), "horse-a.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    if not a.wait_for("step: wait:1", 120):
        raise Abort("the client did not reach its scripted steps within 120 s (harness failure)")
    time.sleep(1.0)
    run.give(name, [(417, 1)])
    text = run.finish(a, timeout=240)
    d = dumps(text)
    need = ["open", "armour", "closed", "again", "end"]
    ok = all(k in d for k in need)
    run.check(ok, "horse: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    run.check(d["open"]["kind"] == "Horse", f"horse: the window opened as a horse window ({d['open']['kind']})")
    run.check(d["open"]["open"].get("0") == "329*1@0", f"horse: the saddle is in slot 0, as the server has it ({d['open']['open'].get('0')})")
    run.check(d["armour"]["open"].get("1") == "417*1@0", f"horse: the armour is in slot 1 after the click ({d['armour']['open'].get('1')})")
    run.check(d["again"]["open"].get("1") == "417*1@0" and d["again"]["open"].get("0") == "329*1@0",
              f"horse: opened again, the window has the saddle and the armour the server kept ({d['again']['open']})")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"horse: the server refused {refused} clicks")


def scenario_horseride(run):
    """The inventory key on a horse (`hasRidingInventory`): the player mounts the tame, saddled horse of the world with a use, and the
    inventory key asks the server for the horse's window (`PlayerMovementActionPacket(7)`), which opens with the saddle."""
    name = "McRiderH"
    steps = [
        "wait:1", "wait:10", "goto:horse", "wait:10", "use", "untilride", "wait:10", "dump:riding",
        "inv", "untilopen", "wait:15", "dump:window", "esc", "wait:10", "dump:end", "quit",
    ]
    a = run.spawn(name, "|".join(steps), "horseride-a.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    text = run.finish(a, timeout=240)
    d = dumps(text)
    ok = {"riding", "window", "end"} <= set(d)
    run.check(ok, "horseride: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    horse = d["riding"]["table"].get("horse", [None])[0]
    run.check(horse is not None and horse[0] == d["riding"]["ride"], f"horseride: the player rides the horse ({d['riding']['ride']}, {horse})")
    run.check(d["window"]["kind"] == "Horse" and d["window"]["open"].get("0") == "329*1@0", f"horseride: the inventory key opened the horse's window ({d['window']['kind']}, saddle {d['window']['open'].get('0')})")
    run.check(d["end"]["open_id"] is None and d["end"]["ride"] == d["riding"]["ride"], "horseride: the window closed and the player still rides")


def scenario_menus(run):
    """The survival inventory over the network: the clicks of every mode that needs only the player's own window, the crafting grid
    and its result, then the server's own idea of the result (a second session)."""
    name = "McInv"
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
    script = ["untilitem:44", "wait:10", "dump:start", "inv", "wait:5", *clicks, "wait:10", "dump:clicked", "esc", "wait:10", "dump:closed", "quit"]
    a = start_player(run, name, script, "menus-a.log")
    text = run.finish(a)
    d = dumps(text)
    ok = {"start", "clicked", "closed"} <= set(d)
    run.check(ok, "menus: the client printed its three dumps")
    if not ok:
        print(text[-3000:])
        return
    run.check(len(d["start"]["w0"]) >= 9, f"menus: the server gave the items ({len(d['start']['w0'])} stacks)")
    run.check(d["start"]["w0"] != d["clicked"]["w0"], "menus: the clicks changed the inventory")
    run.check(d["clicked"]["cursor"] == "", "menus: nothing is left on the cursor after the clicks")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"menus: the server refused {refused} clicks")
    again = second_session(run, name, "menus")
    run.check(again is not None, "menus: the second session printed its dump")
    if again:
        same = steady(d["closed"]["w0"]) == steady(again["w0"])
        run.check(same, "menus: the client's inventory after the clicks is the server's")
        if not same:
            print("client:", steady(d["closed"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_modes(run):
    """The click modes the other scenarios leave out, over the player's own window: left and right drag (mode 5) and the double
    click that gathers a kind (mode 6). The transactions must all be accepted, and the server's inventory (a second session) must
    be the client's."""
    name = "McModes"
    clicks = [
        "click:36,0,0", "click:-999,0,5", "click:9,1,5", "click:10,1,5", "click:11,1,5", "click:-999,2,5", "click:12,0,0",   # left drag of 64
        "click:43,0,0", "click:-999,4,5", "click:14,5,5", "click:15,5,5", "click:-999,6,5", "click:16,0,0",                  # right drag of 8
        "click:42,0,0", "click:42,0,6", "click:13,0,0",                                                                      # gather the cobblestone
    ]
    script = ["untilitem:44", "wait:10", "dump:start", "inv", "wait:5", *clicks, "wait:5", "dump:clicked", "esc", "wait:3", "dump:closed", "quit"]
    a = start_player(run, name, script, "modes-a.log")
    text = run.finish(a)
    d = dumps(text)
    ok = {"start", "clicked", "closed"} <= set(d)
    run.check(ok, "modes: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    w = d["clicked"]["w0"]
    # 64 over slots 9-11: 21 each and 1 left (slot 12); the right drag of 8 logs: 1 each into 14 and 15, the 6 left into 16;
    # the gather takes slot 42's 32 and the drag stacks in slot order (21 from slot 9, 11 from slot 10) into slot 13
    want = {"9": None, "10": "4*10@0", "11": "4*21@0", "12": "4*1@0", "13": "4*64@0", "14": "17*1@0", "15": "17*1@0", "16": "17*6@0", "42": None}
    got = {k: w.get(k) for k in want}
    run.check(got == want, f"modes: drags and the double click give the vanilla stacks ({got})")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"modes: the server refused {refused} clicks")
    run.check(d["closed"]["cursor"] == "", "modes: nothing is left on the cursor")
    again = second_session(run, name, "modes")
    run.check(again is not None, "modes: the second session printed its dump")
    if again:
        same = steady(d["closed"]["w0"]) == steady(again["w0"])
        run.check(same, "modes: the client's inventory after the clicks is the server's")
        if not same:
            print("client:", steady(d["closed"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_throws(run):
    """Mode 4 (throw one / the stack) and a click outside the panel (the cursor stack / one of it): the server accepts the
    transactions and spawns the items, which the client sees as entities; the slots are emptied on both sides."""
    name = "McThrow"
    clicks = ["click:37,0,4", "click:38,1,4", "click:39,0,0", "click:-999,0,0", "click:40,0,0", "click:-999,1,0"]
    script = ["untilitem:44", "wait:10", "inv", "wait:5", "dump:start", *clicks, "wait:6", "dump:thrown", "esc", "wait:3", "dump:closed", "quit"]
    a = start_player(run, name, script, "throws-a.log")
    text = run.finish(a)
    d = dumps(text)
    ok = {"start", "thrown", "closed"} <= set(d)
    run.check(ok, "throws: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    w = d["thrown"]["w0"]
    run.check(w.get("37") == "5*15@0" and w.get("38") is None and w.get("39") is None and w.get("40") is None, f"throws: the slots are emptied ({w.get('37')} {w.get('38')} {w.get('39')} {w.get('40')})")
    items = [k for k in d["thrown"]["table"] if "item" in k.lower()]
    count = sum(len(d["thrown"]["table"][k]) for k in items)
    run.check(count >= 4, f"throws: the server spawned the four thrown items ({count} seen: {items})")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"throws: the server refused {refused} clicks")
    run.check(d["closed"]["cursor"] == "", "throws: nothing is left on the cursor")


def scenario_critcow(run):
    """One player: a punch on the way down at a cow is critical (1.5 half hearts of its 10 instead of 1) and the client shows the sparks
    (packet 18, action 6: `EmitterParticle`). What the playtest of the integrated server reported as "no critical hits"."""
    name = "McCrit"
    steps = ["untilentity:cow", "wait:5", "goto:cow", "wait:20", "keys:j,1", "wait:9", "attack", "wait:3", "dump:hit", "wait:10", "dump:after", "quit"]
    a = run.spawn(name, "|".join(steps), "critcow.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    text = run.finish(a)
    d = dumps(text)
    if "hit" not in d or "after" not in d:
        run.check(False, "critcow: the dumps were printed")
        print(text[-2500:])
        return
    cow = d["after"]["table"].get("cow", [None])[0]
    run.check(cow is not None and cow[4] == 8.5, f"critcow: the punch on the way down was critical, 1.5 half hearts of the cow's 10 ({cow and cow[4]})")
    m = re.search(r"dump hit: .*? crits=(\d+)", text)
    run.check(m is not None and int(m.group(1)) > 0, f"critcow: the sparks of the critical hit are shown ({m and m.group(1)} crit particles)")


def scenario_tables(run):
    """Windows opened by blocks: a crafting table (the 3x3 grid and its result, shift click on the result), a chest (what goes in is
    there when it is opened again), a furnace (the server's progress properties and the smelted result)."""
    name = "McTab"
    open_ = lambda block: [*at(block), "use", "untilopen", "wait:12"]
    script = [
        "untilitem:44", "wait:10",
        # the crafting table: four planks make a crafting table, two make sticks
        *open_("table"), "dump:table",
        "click:38,0,0", "click:1,1,0", "click:2,1,0", "click:4,1,0", "click:5,1,0", "wait:6", "dump:table4", "click:38,0,0",
        "click:0,0,0", "click:12,0,0", "wait:6", "dump:tablecrafted",
        "click:38,0,0", "click:1,1,0", "click:4,1,0", "click:38,0,0", "click:0,0,1", "wait:10", "dump:tablesticks", "esc", "wait:10",
        # the chest: the cobblestone and the planks go in with shift clicks
        *open_("chest"), "dump:chest",
        "click:54,0,1", "click:55,0,1", "wait:8", "dump:chestfilled", "esc", "wait:10",
        *open_("chest"), "dump:chestagain", "esc", "wait:10",
        # the furnace: one cobblestone and a piece of coal
        *open_("furnace"), "dump:furnace",
        "click:36,0,0", "click:0,1,0", "click:36,0,0", "click:35,0,0", "click:1,1,0", "click:35,0,0", "wait:20", "dump:furnacefilled",
        "untilslot:2", "dump:furnacedone", "click:2,0,1", "wait:10", "dump:furnacetaken", "esc", "wait:10", "dump:end", "quit",
    ]
    a = start_player(run, name, script, "tables-a.log")
    text = run.finish(a, timeout=240)
    d = dumps(text)
    need = ["table", "table4", "tablecrafted", "tablesticks", "chest", "chestfilled", "chestagain", "furnace", "furnacefilled", "furnacedone", "furnacetaken", "end"]
    ok = all(k in d for k in need)
    run.check(ok, "tables: the client printed all its dumps")
    if not ok:
        print(text[-3500:])
        return
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"tables: the server refused {refused} clicks")
    run.check(d["table"]["kind"] == "CraftingTable" and len(d["table"]["open"]) >= 8, "tables: the crafting table window opened with the inventory")
    run.check(d["table4"]["open"].get("0") == "58*1@0", f"tables: four planks give a crafting table ({d['table4']['open'].get('0')})")
    run.check(d["tablecrafted"]["open"].get("12") == "58*1@0", "tables: the crafted table went into slot 12")
    run.check(d["tablesticks"]["open"].get("0") is None and d["tablesticks"]["w0"].get("44") == "280*8@0",
              "tables: a shift click on the result of two planks makes four sticks that join the stack in the inventory")
    run.check(d["chest"]["kind"] == "Chest" and d["chest"]["open_id"] != d["table"]["open_id"], f"tables: the chest window opened ({d['chest']['kind']})")
    run.check(d["chestfilled"]["open"].get("0") == "4*64@0" and d["chestfilled"]["open"].get("1") == "5*10@0", "tables: shift clicks moved two stacks into the chest")
    inside = lambda dd: {k: v for k, v in dd["open"].items() if int(k) < 27}
    run.check(inside(d["chestagain"]) == inside(d["chestfilled"]) and bool(inside(d["chestagain"])),
              f"tables: the chest, opened again, holds what the server has ({inside(d['chestagain'])})")
    run.check(d["furnace"]["kind"] == "Furnace", "tables: the furnace window opened")
    run.check(d["furnacedone"]["open"].get("2") == "1*1@0", f"tables: the furnace smelted a stone ({d['furnacedone']['open'].get('2')})")
    run.check(d["furnacefilled"]["data"].split(",")[2].strip() == "1600", f"tables: the furnace's fuel time came from the server ({d['furnacefilled']['data']})")
    run.check(any(v == "1*1@0" for v in d["furnacetaken"]["w0"].values()), "tables: the stone was shift clicked into the inventory")
    again = second_session(run, name, "tables")
    run.check(again is not None, "tables: the second session printed its dump")
    if again:
        same = steady(d["end"]["w0"]) == steady(again["w0"])
        run.check(same, "tables: the client's inventory after the windows is the server's")
        if not same:
            print("client:", steady(d["end"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_more(run):
    """The other windows a block opens: a dispenser, a hopper, an enchanting table, a brewing stand, an anvil. Each opens over the
    server's inventory contents with the right screen."""
    name = "McMore"
    blocks = [("dispenser", "Dispenser"), ("hopper", "Hopper"), ("enchant", "Enchant"), ("brewing", "Brewing"), ("anvil", "Anvil")]
    steps = ["untilitem:44", "wait:10"]
    for block, kind in blocks:
        steps += [*at(block), "use", "untilopen", "wait:12", f"dump:{kind}", "esc", "wait:10"]
    steps += ["dump:end", "quit"]
    a = start_player(run, name, steps, "more-a.log")
    text = run.finish(a, timeout=100)
    d = dumps(text)
    for _, kind in blocks:
        got = d.get(kind)
        run.check(got is not None and got["kind"] == kind, f"more: the {kind} window opened ({got and got['kind']})")
        if got:
            run.check(len(got["open"]) >= 8, f"more: the {kind} window holds the inventory ({len(got['open'])} stacks)")
    refused = len(re.findall(r"transaction \d+ of window \d+ refused", text))
    run.check(refused == 0, f"more: the server refused {refused} clicks")
    run.check("end" in d and d["end"]["open_id"] is None, "more: the windows are closed at the end")
    if "end" not in d:
        print(text[-3000:])


def scenario_entities(run):
    """Packet 7 (use entity), attack: the player walks to the cow the world holds, and punches it three times (a step back to it
    before each, it runs); its health, which the server sends as entity data, falls by what the fist does."""
    name = "McPuncher"
    steps = ["untilentity:cow", "wait:5", "dump:before"]
    for _ in range(3):
        steps += ["goto:cow", "wait:20", "attack", "wait:14"]
    steps += ["dump:after", "quit"]
    a = run.spawn(name, "|".join(steps), "entities-a.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    text = run.finish(a)
    d = dumps(text)
    ok = "before" in d and "after" in d
    run.check(ok, "entities: the client printed its dumps")
    if not ok:
        print(text[-2500:])
        return
    cow = d["before"]["table"].get("cow", [None])[0]
    run.check(cow is not None, f"entities: the player sees the cow of the world ({cow})")
    cow2 = d["after"]["table"].get("cow", [None])[0]
    run.check(cow2 is not None and cow2[4] is not None and 6.0 <= cow2[4] < 10.0, f"entities: the punches hurt the cow ({cow2 and cow2[4]} of 10)")
    run.check(d["after"]["health"] == 20.0, "entities: the puncher is unhurt")


def scenario_pvp(run):
    """Packet 7 against a player: three punches take three half hearts, and a right click on a player is harmless. The first punch
    knocks the victim out of the crosshair, so the attacker walks up to it again before each of the next two (a fixed look and no walk
    let the later punches miss, on the original server too)."""
    victim, attacker = "McVictim", "McAttacker"
    b = run.spawn(victim, "|".join(["untilhurt", "wait:150", "dump:victim", "quit"]), "pvp-b.log", game="game-b")
    run.check(wait_login(run, victim), f"{victim}: the client is in")
    steps = ["untilentity:" + victim, "goto:" + victim, "wait:20", "dump:before"]
    for _ in range(3):
        steps += ["wait:14", "goto:" + victim, "wait:6", "goto:" + victim, "attack"]
    steps += ["use", "wait:30", "dump:after", "quit"]
    a = run.spawn(attacker, "|".join(steps), "pvp-a.log")
    run.check(wait_login(run, attacker), f"{attacker}: the client is in")
    ta = run.finish(a)
    tb = run.finish(b)
    da, db = dumps(ta), dumps(tb)
    run.check("before" in da and "after" in da, "pvp: the attacker printed its dumps")
    run.check("victim" in db, "pvp: the victim printed its dump")
    if "victim" not in db or "after" not in da:
        print(ta[-2000:], tb[-2000:])
        return
    # (how many of the punches land depends on the knockback and the walk: the original server gave 19.0, 18.0 and 18.5 here, a critical
    # punch while the attacker steps off a ledge; the exact damage is checked by `pvpcrit`)
    h = db["victim"]["health"]
    run.check(17.0 <= h < 20.0, f"pvp: the punches took half hearts from the victim ({h})")
    run.check(da["after"]["health"] == 20.0, "pvp: the attacker is unhurt")


def scenario_pvpcrit(run):
    """A punch while falling is critical (`PlayerEntity.attackTargetEntityWithCurrentItem`: fallDistance > 0, not on the ground): 1.5 half
    hearts instead of 1, and the server sends the sparks (packet 18, action 6: `EmitterParticle`). The attacker jumps next to the
    victim and punches on the way down (its movement packets carry the fall)."""
    victim, attacker = "McVictim", "McAttacker"
    b = run.spawn(victim, "|".join(["untilhurt", "wait:60", "dump:victim", "quit"]), "pvpcrit-b.log", game="game-b")
    run.check(wait_login(run, victim), f"{victim}: the client is in")
    steps = ["untilentity:" + victim, "goto:" + victim, "wait:20", "dump:before"]
    steps += ["goto:" + victim, "wait:20", "keys:j,1", "wait:9", "attack", "wait:3", "dump:hit", "wait:30"]
    steps += ["dump:after", "quit"]
    a = run.spawn(attacker, "|".join(steps), "pvpcrit-a.log")
    run.check(wait_login(run, attacker), f"{attacker}: the client is in")
    ta = run.finish(a)
    tb = run.finish(b)
    da, db = dumps(ta), dumps(tb)
    if "victim" not in db or "after" not in da:
        run.check(False, "pvpcrit: the dumps were printed")
        print(ta[-2000:], tb[-2000:])
        return
    h = db["victim"]["health"]
    run.check(h < 20.0, f"pvpcrit: the victim was hit ({h})")
    m = re.search(r"dump hit: .*? crits=(\d+)", ta)
    run.check(m is not None and int(m.group(1)) > 0, f"pvpcrit: the attacker saw the sparks of the critical hit (packet 18, action 6: {m and m.group(1)} crit particles)")
    run.check(h == 18.5, f"pvpcrit: the punch on the way down was critical, 1.5 half hearts ({h})")


def scenario_riding(run):
    """Packets 39 and 27: a minecart on a rail, a right click on it (packet 7) mounts, the rider stays where the cart carries it,
    forward input goes out, and the sneak input gets off again."""
    name = "McRider"
    steps = [
        "untilitem:37", "wait:10",
        "slot:0", "lookat:272.5,4.0,264.5", "wait:8", "use", "wait:15",          # the rail on the floor
        "slot:1", "lookat:272.5,4.05,264.5", "wait:8", "use", "wait:15",         # the minecart on the rail
        "untilentity:minecart", "wait:10", "lookat:272.5,4.4,264.5", "wait:8", "use", "untilride", "wait:10", "dump:riding",
        "keys:f,20", "wait:10", "dump:pushed",
    ]
    steps += ["keys:s,6", "untilnoride", "wait:10", "dump:off", "quit"]
    a = start_player(run, name, steps, "riding-a.log", gives=[(66, 4), (328, 1)])
    text = run.finish(a)
    d = dumps(text)
    need = ["riding", "pushed", "off"]
    ok = all(k in d for k in need)
    run.check(ok, "riding: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    cart = d["riding"]["table"].get("minecart", [None])[0]
    run.check(cart is not None and cart[0] == d["riding"]["ride"], f"riding: the server attached the player to the cart ({d['riding']['ride']})")
    if cart:
        px, py, pz = d["riding"]["pos"]
        run.check(abs(px - cart[1]) < 0.05 and abs(pz - cart[3]) < 0.05 and abs(py - (cart[2] + 0.82)) < 0.05,
                  f"riding: the rider is where the cart carries it (eye {d['riding']['pos']}, cart {cart[1:]})")
    run.check(d["pushed"]["ride"] == d["riding"]["ride"], "riding: still on the cart after the forward input")
    run.check(d["off"]["ride"] == -1, "riding: the sneak input got the rider off")
    run.check(d["off"]["pos"][1] > 4.0, f"riding: the rider stands on the floor again ({d['off']['pos']})")


def scenario_ridequit(run):
    """Leaving while riding (`PlayerManager.remove` saves `Riding`, removes the vehicle, then dismounts the player): the player quits on
    a minecart, and the second session shows what the server saved - the rider logs in on a new cart (`Riding` is read back)."""
    name = "McRideQuit"
    steps = [
        "untilitem:37", "wait:10",
        "slot:0", "lookat:272.5,4.0,264.5", "wait:8", "use", "wait:15",
        "slot:1", "lookat:272.5,4.05,264.5", "wait:8", "use", "wait:15",
        "untilentity:minecart", "wait:10", "lookat:272.5,4.4,264.5", "wait:8", "use", "untilride", "wait:10", "dump:riding", "quit",
    ]
    a = start_player(run, name, steps, "ridequit-a.log", gives=[(66, 4), (328, 1)])
    d = dumps(run.finish(a))
    run.check("riding" in d and d["riding"]["ride"] != -1, "ridequit: the player rode the cart when it quit")
    time.sleep(1.0)
    b = run.spawn(name, "|".join(["wait:30", "dump:again", "quit"]), "ridequit-b.log", game="game-b")
    again = dumps(run.finish(b)).get("again")
    run.check(again is not None, "ridequit: the second session printed its dump")
    if again:
        carts = again["table"].get("minecart", [])
        print("ridequit: second session ride=%s carts=%s pos=%s" % (again["ride"], carts, again["pos"]))
        run.check(again["ride"] != -1 and any(c[0] == again["ride"] for c in carts), "ridequit: the saved `Riding` cart is read back and the player rides it")


def pickups_in(text, after="step: drop"):
    """The `[client] pickup KIND WHAT collector=C` lines (handleEntityPickup, packet 22) after the first `after`: [(kind, what, collector)]."""
    _, _, tail = text.partition(after)
    return re.findall(r"\[client\] pickup (\S+) (\S+) collector=(\S+)", tail)


def start_player_at(run, name, spot, steps, log, gives=GIVES):
    """`start_player` at another standing spot (x, z) of the open floor (the ring of blocks is not in the way)."""
    a = run.spawn(name, "|".join([f"stand:{spot[0]},{spot[1]}", "wait:10", "look:0,90", *steps]), log)
    run.check(wait_login(run, name), f"{name}: the client is in")
    if not a.wait_for("step: look", 90) or "[client] DEAD" in a.text():
        raise Abort(f"{name} did not reach the fixed spot alive within 90 s (harness failure): " + a.text()[-400:])
    run.check(True, f"{name}: the client stands at the fixed spot")
    time.sleep(1.0)
    if gives:
        run.give(name, gives)
    return a


def scenario_drop(run, creative=False):
    """D207: the drop key. Q sends packet 14 with status 4 (one item of the held stack), Control+Q status 3 (all of it). The server throws the
    item in the look direction, the slot packet puts the client's inventory right, the item can be picked up again only after its delay
    of 40 ticks (the player stands on it from the 12th tick; the delay itself is the server's and is not timed here: a loaded machine
    makes the client's ticks and the server's differ), and then packet 22 brings it back: the client's inventory is the server's
    (a second session), and the pickup log names the stack (one cobblestone; sixteen planks)."""
    name = "McDrop" + ("C" if creative else "")
    mode = ["untilcreative"] if creative else []
    # (the server's ticks are not the client's when it is warming up or the machine is busy: the end of a cycle waits for the item to be taken)
    cycle = lambda tag, slot, key: [f"slot:{slot}", "wait:3", key, "keys:f,10", f"dump:{tag}_walk", "wait:12", f"dump:{tag}_mid", "untilnoentity:item", "wait:4", f"dump:{tag}_done"]
    steps = ["untilitem:44", *mode, "wait:10", "look:180,0", "wait:5", "dump:start",
             *cycle("q", 0, "drop"), *cycle("cq", 1, "drop:all"), "quit"]
    a = start_player_at(run, name, (273.5, 254.5), steps, "drop-a.log")
    if creative:
        run.server.proc.send(f"gamemode 1 {name}")
    text = run.finish(a, timeout=240)
    d = dumps(text)
    need = {"start", "q_walk", "q_mid", "q_done", "cq_walk", "cq_mid", "cq_done"}
    ok = need <= set(d)
    run.check(ok, "drop: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    w = lambda tag, slot: d[tag]["w0"].get(str(slot))
    run.check(w("start", 36) == "4*64@0" and w("start", 37) == "5*16@0", f"drop: the start inventory ({w('start', 36)} {w('start', 37)})")
    # Q: one cobblestone leaves slot 36 at once, and the stack stays short while the delay runs
    run.check(w("q_walk", 36) == "4*63@0", f"drop: Q took one item ({w('q_walk', 36)})")
    items = d["q_walk"]["table"].get("item", [])
    run.check(len(items) >= 1, f"drop: the thrown item is an entity ({len(items)})")
    if items:
        _, ix, iy, iz, _ = items[0]
        run.check(abs(ix - 273.5) < 1.0 and iz < 254.5 - 0.5, f"drop: it went where the player looks (-z): item at {ix:.2f},{iy:.2f},{iz:.2f}")
        dist = 254.5 - iz
        run.check(2.2 < dist < 4.0, f"drop: it flew about {dist:.2f} blocks (throw speed 0.3, from 0.3 below the eyes)")
    run.check(w("q_done", 36) == "4*64@0", f"drop: after the delay the item is picked up again ({w('q_done', 36)})")
    run.check(not d["q_done"]["table"].get("item"), "drop: the item entity is gone")
    # Control+Q: the whole stack of slot 37
    run.check(w("cq_walk", 37) is None, f"drop: Control+Q emptied slot 37 ({w('cq_walk', 37)})")
    run.check(w("cq_done", 37) == "5*16@0", f"drop: the whole stack comes back ({w('cq_done', 37)})")
    got = pickups_in(text)
    run.check(("item", "4x1", "local") in got and ("item", "5x16", "local") in got, f"drop: packet 22 for both stacks reached the client ({got})")
    run.check(len(got) == 2, f"drop: exactly two pickups ({len(got)})")
    again = second_session(run, name, "drop")
    run.check(again is not None, "drop: the second session printed its dump")
    if again:
        same = steady(d["cq_done"]["w0"]) == steady(again["w0"])
        run.check(same, "drop: the client's inventory is the server's")
        if not same:
            print("client:", steady(d["cq_done"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_dropcreative(run):
    """The same in creative mode: a creative player drops and picks up as well."""
    scenario_drop(run, creative=True)


def scenario_xp(run):
    """D207: experience orbs are absorbed in creative mode (`ExperienceOrbEntity.onPlayerCollision` asks for the delay and `xpCooldown` only):
    two experience bottles thrown at the feet give 3 to 11 points each, every orb is announced with packet 22 and the experience the client
    shows is the sum of the orbs it saw taken."""
    name = "McXp"
    steps = ["untilitem:36", "untilcreative", "wait:10", "slot:0", "look:0,90", "wait:5", "dump:start", "use", "untilxp:3", "wait:25", "dump:a", "use", "untilxp:6", "wait:25", "dump:b", "quit"]
    a = start_player_at(run, name, (273.5, 254.5), steps, "xp-a.log", gives=[(384, 4)])
    run.server.proc.send(f"gamemode 1 {name}")
    text = run.finish(a, timeout=240)
    d = dumps(text)
    ok = {"start", "a", "b"} <= set(d)
    run.check(ok, "xp: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    orbs = [(k, v) for k, v, _ in pickups_in(text, "step: use") if k == "xp_orb"]
    points = sum(int(v) for _, v in orbs)
    run.check(len(orbs) >= 2, f"xp: orbs were taken ({len(orbs)}: {[v for _, v in orbs]})")
    run.check(d["start"]["xp"] == (0, 0), f"xp: no experience at the start ({d['start']['xp']})")
    total = d["b"]["xp"][0] if d["b"]["xp"] else -1
    run.check(6 <= total <= 22, f"xp: two bottles gave {total} points")
    run.check(total == points, f"xp: the client's total is the sum of the orbs taken ({total} = {points})")
    run.check(not d["b"]["table"].get("xporb"), "xp: no orb is left lying about")
    again = second_session(run, name, "xp")
    run.check(again is not None and again["xp"] is not None, "xp: the second session printed its dump")
    if again and again["xp"]:
        run.check(again["xp"][0] == total, f"xp: the server's experience is the client's ({again['xp'][0]})")


def scenario_pick(run):
    """D207: the middle click (`Minecraft.doPick`) in creative mode over the network. On the crafting table (already in hotbar slot 2) it only
    selects that slot; on the furnace it selects slot 4; on the enchanting table (not in the hotbar, which is full) it makes the item in the
    selected slot (packet 107 names slot 40); on the anvil it replaces that again. The server's own window 0 (a second session) must hold it."""
    name = "McPick"
    steps = ["untilitem:44", "untilcreative", "wait:10", "slot:0", *at("table"), "pick", "wait:6", "dump:table",
             *at("furnace"), "pick", "wait:6", "dump:furnace",
             *at("enchant"), "pick", "wait:10", "dump:enchant",
             *at("anvil"), "pick", "wait:10", "dump:anvil", "quit"]
    a = start_player(run, name, steps, "pick-a.log")
    run.server.proc.send(f"gamemode 1 {name}")
    text = run.finish(a, timeout=240)
    d = dumps(text)
    ok = {"table", "furnace", "enchant", "anvil"} <= set(d)
    run.check(ok, "pick: the client printed its dumps")
    if not ok:
        print(text[-3000:])
        return
    run.check(d["table"]["sel"] == 2 and d["table"]["w0"].get("38") == "58*1@0", f"pick: the crafting table selects its slot ({d['table']['sel']} {d['table']['w0'].get('38')})")
    run.check(d["furnace"]["sel"] == 4, f"pick: the furnace selects slot 4 ({d['furnace']['sel']})")
    run.check(d["enchant"]["sel"] == 4 and d["enchant"]["w0"].get("40") == "116*1@0", f"pick: the enchanting table is made in the selected slot ({d['enchant']['w0'].get('40')})")
    run.check(d["anvil"]["w0"].get("40") == "145*1@0", f"pick: the anvil replaces it ({d['anvil']['w0'].get('40')})")
    again = second_session(run, name, "pick")
    run.check(again is not None, "pick: the second session printed its dump")
    if again:
        same = steady(d["anvil"]["w0"]) == steady(again["w0"])
        run.check(same, "pick: the server holds what the client made (packet 107)")
        if not same:
            print("client:", steady(d["anvil"]["w0"]))
            print("server:", steady(again["w0"]))


def scenario_remote_cart(run):
    """D227: a second player watches another ride a minecart (packet 39 for a rider that is not the watcher): the watcher's own table
    knows the rider as riding the cart, the rider is drawn seated where the cart is (not standing at the track end), and the shot is kept
    for a look (run/.../remote-cart.png)."""
    watcher, rider = "McWatch", "McRider"
    shot = (run.work / "remote-cart.png").as_posix()
    run.server.proc.send("time set 11800")
    steps_a = ["untilitem:37", "wait:10", "slot:0", "lookat:272.5,4.0,264.5", "wait:8", "use", "wait:15",
               "slot:1", "lookat:272.5,4.05,264.5", "wait:8", "use", "wait:15",
               "untilentity:minecart", "wait:10", "lookat:272.5,4.4,264.5", "wait:8", "use", "untilride", "wait:10", "dump:riding", "wait:400", "quit"]
    a = start_player(run, rider, steps_a, "rider.log", gives=[(66, 4), (328, 1)])
    time.sleep(2.0)
    steps_b = ["untilentity:minecart", "wait:30", "lookat:272.5,5.0,264.5", "wait:20", "dump:watch", f"shot:{shot}", "wait:20", "quit"]
    b = run.spawn(watcher, "|".join(["stand:275.5,267.5", "wait:10", *steps_b]), "watcher.log", game="game-b")
    run.check(wait_login(run, watcher), f"{watcher}: the client is in")
    textb = run.finish(b, timeout=200)
    d = dumps(textb).get("watch")
    run.check(d is not None, "remote_cart: the watcher printed its dump")
    run.check(Path(shot).exists(), "remote_cart: the watcher saved a shot")
    run.check("is not ported" not in textb, "remote_cart: the cart's data packets are applied in place (no 'scene entity kind minecart is not ported')")
    if d:
        carts = d["table"].get("minecart", [])
        players = d["table"].get(rider, [])
        print("remote_cart: carts", carts, "rider", players)
        run.check(bool(carts) and bool(players), "remote_cart: the watcher has the cart and the rider")
        if carts and players:
            c, p = carts[0], players[0]
            # (a rider's entry is its feet: the cart's centre plus the mount offset (-0.3) and the player's ride offset (-0.5), less its box
            # offset: the feet are 0.2 below the cart's centre less nothing)
            run.check(abs(p[1] - c[1]) < 0.05 and abs(p[3] - c[3]) < 0.05 and abs(p[2] - (c[2] - 0.8)) < 0.06, f"remote_cart: the rider sits at the cart ({p[1:4]} on {c[1:4]})")
    run.finish(a, timeout=200)


def scenario_remote_high(run):
    """D231: a player high above the floor (a creative flyer in the original report) is lit like the terrain at dusk, not pitch black:
    the watcher's shot is kept (run/.../remote-high.png). The server keeps teleporting the flyer to the same spot."""
    watcher, flyer = "McWatch", "McFlyer"
    shot = (run.work / "remote-high.png").as_posix()
    run.server.proc.send("time set 11800")
    a = start_player(run, flyer, ["wait:2000", "quit"], "flyer.log", gives=None)
    run.server.proc.send("gamemode 1 " + flyer)
    b = run.spawn(watcher, "|".join(["stand:275.5,267.5", "wait:10", f"untilentity:{flyer}", "lookat:275.5,15.6,262.5", "wait:12", "dump:w", f"shot:{shot}", "wait:20", "quit"]), "watcher.log", game="game-b")
    run.check(wait_login(run, watcher), f"{watcher}: the client is in")
    run.server.proc.send("gamemode 1 " + watcher)
    end = time.time() + 200
    while b.p.poll() is None and time.time() < end:
        run.server.proc.send(f"tp {flyer} 275.5 14.5 262.5")
        run.server.proc.send(f"tp {watcher} 275.5 14.5 267.5")
        time.sleep(0.4)
    run.finish(b, timeout=30)
    run.check(Path(shot).exists(), "remote_high: the watcher saved a shot")
    a.stop()


def scenario_remote_boat(run):
    """D231: a boat on a server (the pool of the `mp_render` world). The rider places it, gets in and rows forward; the watcher's table
    follows the boat (no rubber band to the placement point: the boat's x only grows once it moves) and shows the rider seated in it; the
    rider's own client rides where the boat is (a boat seats aside by 0.4 and 0.3 below its centre)."""
    watcher, rider = "McWatch", "McRower"
    shot = (run.work / "remote-boat.png").as_posix()
    run.server.proc.send("time set 6000")
    steps_a = ["untilitem:36", "wait:10", "slotitem:333", "lookat:281.5,3.9,267.5", "wait:8", "use", "wait:15", "untilentity:boat", "wait:20",
               "lookat:281.5,3.9,267.5", "wait:8", "use", "untilride", "wait:10", "dump:ridden", "keys:f,22", "wait:5", "dump:rowed", "wait:60", "dump:late", *linger(run, 400), "quit"]
    a = run.spawn(rider, "|".join(["stand:279.5,267.5", "wait:10", "look:0,90", *steps_a]), "rower.log")
    run.check(wait_login(run, rider), f"{rider}: the client is in")
    run.server.proc.send("gamemode 1 " + rider)
    time.sleep(2.0)
    run.give(rider, [(333, 1)])
    steps_b = ["untilentity:boat", "wait:5", "lookat:281.5,4.0,267.5", "dump:w1", "wait:25", "dump:w2", "wait:25", f"shot:{shot}", "dump:w3", "wait:40", "dump:w4", "quit"]
    b = run.spawn(watcher, "|".join(["stand:277.5,260.5", "wait:10", *steps_b]), "watcher.log", game="game-b")
    run.check(wait_login(run, watcher), f"{watcher}: the client is in")
    run.server.proc.send("gamemode 1 " + watcher)
    tb = run.finish(b, timeout=200)
    ta = run.finish(a, timeout=200)
    da, db = dumps(ta), dumps(tb)
    print("remote_boat: rider dumps", {k: (v["pos"], v["ride"]) for k, v in da.items()})
    boats = []
    for k in ("w1", "w2", "w3", "w4"):
        v = db.get(k)
        if v:
            bt = v["table"].get("boat", [])
            pl = v["table"].get(rider, [])
            print("remote_boat:", k, "boat", [b_[1:4] for b_ in bt], "rower", [p_[1:4] for p_ in pl])
            if bt:
                boats.append((bt[0][1:4], pl[0][1:4] if pl else None))
    # (the boat runs on and breaks on the pool's far wall, as in the original: the later dumps may miss it)
    run.check(len(boats) >= 3, "remote_boat: the watcher saw the boat in the first dumps")
    if len(boats) >= 3:
        # (the first dumps may come before the rider has got in: the later ones are seated)
        seated = [(b_, p_) for b_, p_ in boats if p_ and abs(p_[0] - b_[0]) < 1.5]
        run.check(len(seated) >= 2, "remote_boat: the rower is seated in the boat in at least two dumps")
        for bpos, ppos in seated:
            run.check(abs(ppos[0] - bpos[0]) < 0.6 and abs(ppos[2] - bpos[2]) < 0.6 and ppos[1] < bpos[1], f"remote_boat: the rower sits at the boat ({ppos} on {bpos})")
        xs = [b_[0][0] for b_ in boats]
        run.check(all(xs[i + 1] >= xs[i] - 0.2 for i in range(len(xs) - 1)), f"remote_boat: the boat never goes back towards where it was placed ({xs})")
    if "ridden" in da:
        run.check(da["ridden"]["ride"] != -1, "remote_boat: the rider rides the boat")


def anim_of(text, name):
    """The `moving=N anim={...}` part of `[client] dump NAME:` -> (moving blocks, {entity id: {field: value, 'kind': ...}})."""
    m = re.search(r"\[client\] dump " + re.escape(name) + r": .*? moving=(\d+) anim=\{([^}]*)\}", text)
    if not m:
        return None
    out = {}
    for item in filter(None, m.group(2).split("|")):
        eid, _, rest = item.partition(":")
        parts = rest.split(";")
        d = {"kind": parts[0]}
        for kv in parts[1:]:
            k, _, v = kv.partition("=")
            d[k] = v
        out[int(eid)] = d
    return int(m.group(1)), out


def scenario_remote_ents(run):
    """D232: the entities a server tells the client about that were not drawn or did not animate: the wither (packet 24 type 64) and
    the skulls it shoots (packet 23 type 66), a lead (the knot, packet 23 type 77, and packet 39 type 1), and the animations a client's
    own tick makes: a chicken gliding down flaps its wings, a squid swims (its tentacles and its body turn), a slime that lands
    squashes. The shot is kept for a look (run/.../remote-ents.png)."""
    name = "McSee"
    shot = (run.work / "remote-ents.png").as_posix()
    steps = ["wait:10", "untilentity:wither", "untilentity:squid", "untilentity:slime", "untilentity:chicken", "wait:30", "dump:a", "lookat:242.5,12.0,232.5", "wait:4", f"shot:{shot}", "wait:30", "dump:b",
             "wait:60", "dump:c", "wait:40", "dump:d", "quit"]
    a = run.spawn(name, "|".join(["stand:273.5,254.5", *steps]), "see.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    run.server.proc.send("gamemode 1 " + name)
    text = run.finish(a, timeout=240)
    for tag in "abcd":
        run.check(anim_of(text, tag) is not None, f"remote_ents: dump {tag} printed")
    if anim_of(text, "a") is None or anim_of(text, "d") is None:
        print(text[-3000:])
        return
    ents = [anim_of(text, t)[1] for t in "abcd"]
    kinds = {d["kind"] for e in ents for d in e.values()}
    for k in ("wither", "chicken", "squid", "slime", "Pig"):
        run.check(k in kinds, f"remote_ents: the client has a {k} ({sorted(kinds)})")
    table = dumps(text).get("a", {}).get("table", {})
    for k in ("wither", "chicken", "squid", "slime", "pig", "knot"):
        run.check(any(k in n for n in table), f"remote_ents: the table lists {k} ({sorted(table)})")
    # the pig on the lead is held by an entity (packet 39 type 1)
    held = [d for e in ents for d in e.values() if d["kind"] == "Pig"]
    run.check(bool(held) and int(held[-1]["leash"]) >= 0, f"remote_ents: the pig is on a lead ({held[-1:]})")
    # the chicken that glides: wings flap (flap speed 1 while it is in the air, the flap progress runs on)
    chick = [(eid, d) for e in ents for eid, d in e.items() if d["kind"] == "chicken"]
    air = [d for _, d in chick if d["g"] == "0"]
    run.check(bool(air) and all(float(d["fs"]) > 0.9 for d in air[-3:]), f"remote_ents: a falling chicken's wings flap ({air[-1:]})")
    fp = [float(d["fp"]) for _, d in chick if d["g"] == "0"]
    run.check(len(fp) >= 2 and fp[-1] > fp[0] + 5, f"remote_ents: the flap progress runs on ({fp[:1]} .. {fp[-1:]})")
    ground = [d for _, d in chick if d["g"] == "1"]
    run.check(bool(ground) and all(float(d["fs"]) == 0.0 for d in ground), "remote_ents: the chicken on the ground folds its wings")
    # the squid swims: the tentacles move and the body turns
    sq = [d for e in ents for d in e.values() if d["kind"] == "squid"]
    tm = {d["tm"] for d in sq}
    run.check(len(tm) >= 3, f"remote_ents: the squid's tentacles move ({sorted(tm)[:4]})")
    run.check(len({d["br"] for d in sq}) >= 2, "remote_ents: the squid's body rolls")
    run.check(Path(shot).exists(), "remote_ents: the shot was saved")


def scenario_remote_mobs(run):
    """D237: what a client's own tick makes of the mobs a server runs (`LivingEntity.mobTick` and the classes' own): a blaze smokes
    (`largesmoke` particles) and crackles (`fire.fire`), sheep walk and make their step sounds (`Entity.move`, `playStepSound`) and turn their
    body by the body control (`MobEntity.bodyMovement`: within 75 degrees of the head), a roosting bat hangs under its block with no motion, a
    wolf in a pool is wet (`WolfEntity.tick`; the shake that follows is status 8). The sound log of the client is read; the cart of
    `remote_cart` is checked there for the data packets that used to panic."""
    name = "McSee"
    env = {"MC_SOUND": "null", "MC_SOUND_LOG": "1"}
    steps = ["wait:10", "untilentity:blaze", "untilentity:bat", "untilentity:sheep", "untilentity:wolf"]
    for n in range(10):
        steps += ["wait:50", f"dump:m{n}"]
    steps += ["quit"]
    a = run.spawn(name, "|".join(["stand:273.5,254.5", *steps]), "see.log", env=env)
    run.check(wait_login(run, name), f"{name}: the client is in")
    text = run.finish(a, timeout=300)
    dd = [anim_of(text, f"m{n}") for n in range(10)]
    run.check(all(dd), "remote_mobs: the dumps were printed")
    if not all(dd):
        print(text[-3000:])
        return
    ents = [d[1] for d in dd]
    sounds = sounds_of(text)
    names = sorted({s[0] for s in sounds})
    print("remote_mobs: the client heard", names)
    smoke = [int(m.group(1)) for m in re.finditer(r"particle kinds m\d+: .*?[ ,]Smoke:(\d+)", text)]
    run.check(bool(smoke) and max(smoke) > 0, f"remote_mobs: the blaze's smoke is in the particles ({smoke[:4]})")
    run.check(any(s[0] == "fire.fire" for s in sounds), "remote_mobs: the blaze crackles")
    run.check(any(s[0].startswith("mob.sheep.step") for s in sounds), "remote_mobs: a walking sheep is heard (its own step sounds)")
    sheep = [d for e in ents for d in e.values() if d["kind"] == "sheep"]
    run.check(len(sheep) >= 10, f"remote_mobs: the sheep are in the dumps ({len(sheep)})")

    def wrap(a):
        return (a + 180.0) % 360.0 - 180.0

    off = [abs(wrap(float(d["body"]) - float(d["head"]))) for d in sheep]
    run.check(all(o <= 75.5 for o in off), f"remote_mobs: a sheep's body stays within 75 degrees of its head ({max(off):.1f})")
    bats = [d for e in ents for d in e.values() if d["kind"] == "bat"]
    run.check(bool(bats) and all(d["roost"] == "1" and float(d["vy"]) == 0.0 for d in bats), f"remote_mobs: the bat hangs still ({bats[-1:]})")
    if bats:
        y = float(bats[-1]["y"])
        run.check(abs(y - (int(y) + 1 - 0.9)) < 0.01, f"remote_mobs: and under its block ({y})")
    wolves = [d for e in ents for d in e.values() if d["kind"] == "wolf"]
    print("remote_mobs: the wolf (wet, shaking, shake) per dump", [(d["wet"], d["shaking"], d["shake"]) for d in wolves])
    run.check(any(d["wet"] == "1" for d in wolves), "remote_mobs: the wolf in the pool is wet")


def scenario_remote_dragon(run):
    """D232: the ender dragon (packet 24 type 63) and the ender crystal (packet 23 type 51) of a server game: both are in the client's
    table, the dragon beats its wings and keeps the flight history that places its body, the crystal's counter runs, and the dragon
    names the crystal that heals it (the beam)."""
    name = "McSee"
    shot = (run.work / "remote-dragon.png").as_posix()
    steps = ["wait:10", "untilentity:dragon", "untilentity:crystal", "wait:20", "dump:a", "lookat:266.5,32.0,238.5", "wait:4", f"shot:{shot}",
             "wait:40", "dump:b", "wait:60", "dump:c", "quit"]
    a = run.spawn(name, "|".join(["stand:273.5,254.5", *steps]), "see.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    run.server.proc.send("gamemode 1 " + name)
    text = run.finish(a, timeout=240)
    got = [anim_of(text, t) for t in "abc"]
    run.check(all(got), "remote_dragon: the dumps were printed")
    if not all(got):
        print(text[-3000:])
        return
    ents = [g[1] for g in got]
    dr = [d for e in ents for d in e.values() if d["kind"] == "dragon"]
    cr = [d for e in ents for d in e.values() if d["kind"] == "crystal"]
    run.check(len(dr) == 3 and len(cr) == 3, f"remote_dragon: the dragon and the crystal are in every dump ({len(dr)}, {len(cr)})")
    run.check(len({d["wing"] for d in dr}) >= 3, f"remote_dragon: the wings beat ({[d['wing'] for d in dr]})")
    run.check(all(int(d["seg"]) >= 0 for d in dr), "remote_dragon: the flight history runs")
    run.check(len({d["rt"] for d in cr}) == 3, f"remote_dragon: the crystal's counter runs ({[d['rt'] for d in cr]})")
    run.check(any(int(d["crystal"]) >= 0 for d in dr), f"remote_dragon: the dragon found the crystal that heals it ({[d['crystal'] for d in dr]})")
    run.check(Path(shot).exists(), "remote_dragon: the shot was saved")


def scenario_remote_dispense(run):
    """D232: a fire charge from a dispenser (a SmallFireballEntity, packet 23 type 64) is in the client's table: the player puts a
    redstone block next to the dispenser (it faces north, full of fire charges). Vanilla does not draw it (see the comment below)."""
    name = "McSee"
    shot = (run.work / "remote-dispense.png").as_posix()
    steps = ["untilitem:36", "wait:10", "slotitem:152", "lookat:271.5,4.0,259.5", "wait:6", "use", "wait:6", "lookat:272.5,6.0,250.0",
             "dump:p0", "wait:2", "dump:p1", "wait:2", "dump:p2", "wait:2", "dump:p3", "wait:1", f"shot:{shot}", "wait:2", "dump:p4", "wait:6", "dump:p5", "quit"]
    a = run.spawn(name, "|".join(["stand:273.5,254.5", "stand:273.5,262.5", "stand:272.5,262.5", "wait:5", *steps]), "see.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    run.server.proc.send("gamemode 1 " + name)
    time.sleep(1.0)
    run.give(name, [(152, 1)])
    text = run.finish(a, timeout=200)
    got = {t: anim_of(text, t) for t in ("p0", "p1", "p2", "p3", "p4", "p5")}
    run.check(all(got.values()), "remote_dispense: the dumps were printed")
    if not all(got.values()):
        print(text[-3000:])
        return
    fb = [(t, d) for t, g in got.items() for d in g[1].values() if d["kind"] == "fireball"]
    run.check(any(d["small"] == "1" and d["wither"] == "0" for _, d in fb), f"remote_dispense: the client has the fire charge ({fb[:2]})")
    # (vanilla: `AddEntityPacket` carries the velocity only when `data` - the shooter - is above 0, and a dispenser's fire charge has none:
    # the client builds `SmallFireballEntity(world, x, y, z, 0, 0, 0)`, whose acceleration is 0 / 0 = NaN, and the entity's position is NaN a
    # tick later - the original client does not draw a dispensed fire charge either. The port is as bug-for-bug as the entity)
    tab = [dumps(text).get(t, {}).get("table", {}).get("smallfireball", []) for t in ("p1", "p2", "p3", "p4", "p5")]
    pos = [t[0][1:4] for t in tab if t]
    print("remote_dispense: the fire charge's place per dump", pos)
    run.check(len(pos) >= 2, "remote_dispense: the fire charge stays in the table")
    run.check(Path(shot).exists(), "remote_dispense: the shot was saved")


def scenario_remote_piston(run):
    """D232: a piston of a server game (block event 54): a redstone block next to it makes it push the block over it; the client builds the
    moving blocks from the event (the server never sends those block entities), ticks them and ends with the head and the block in place."""
    name = "McSee"
    shot = (run.work / "remote-piston.png").as_posix()
    steps = ["untilitem:36", "wait:10", "slotitem:152", "lookat:276.5,4.0,265.5", "wait:6", "use"]
    for n in range(8):
        steps += [f"dump:q{n}", "wait:1"]
    steps += [f"shot:{shot}", "wait:10", "dump:q8", "wait:20", "dump:q9", "quit"]
    route = ["stand:273.5,254.5", "stand:278.5,254.5", "stand:278.5,268.5", "stand:276.5,268.5", "wait:5"]
    a = run.spawn(name, "|".join([*route, *steps]), "see.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    run.server.proc.send("gamemode 1 " + name)
    time.sleep(1.0)
    run.give(name, [(152, 1)])
    text = run.finish(a, timeout=200)
    got = [anim_of(text, f"q{n}") for n in range(10)]
    run.check(all(got), "remote_piston: the dumps were printed")
    if not all(got):
        print(text[-3000:])
        return
    moving = [g[0] for g in got]
    print("remote_piston: moving blocks per dump", moving)
    run.check(max(moving) >= 1, "remote_piston: the client has moving piston blocks while it extends")
    run.check(moving[-1] == 0 and moving[-2] == 0, "remote_piston: they are done (and gone) a moment later")
    run.check(Path(shot).exists(), "remote_piston: the shot was saved")


def scenario_remote_fall(run):
    """D232: a falling anvil (a FallingBlockEntity of the anvil, packet 23 type 70 with the id and the metadata in `data`) and an eye of
    ender (type 72) are in the client's table and move: the player stands on a platform in the air, puts an anvil at the side of a floating
    block (nothing under it) and throws an eye."""
    name = "McSee"
    shot = (run.work / "remote-fall.png").as_posix()
    steps = ["untilitem:37", "wait:20", "slotitem:145", "lookat:276.5,40.5,258.0", "wait:6", "use"]
    for n in range(6):
        steps += [f"dump:f{n}", "wait:2"]
    steps += ["slotitem:381", "lookat:276.5,43.0,300.0", "wait:4", "use", "wait:3", f"shot:{shot}", "dump:e0", "wait:6", "dump:e1", "wait:10", "dump:e2", "quit"]
    a = run.spawn(name, "|".join(steps), "see.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    run.server.proc.send("gamemode 1 " + name)
    time.sleep(1.0)
    run.server.proc.send(f"tp {name} 276.5 40.0 255.5")
    time.sleep(1.0)
    run.give(name, [(145, 1), (381, 1)])
    text = run.finish(a, timeout=200)
    tags = [f"f{n}" for n in range(6)] + ["e0", "e1", "e2"]
    got = {t: anim_of(text, t) for t in tags}
    run.check(all(got.values()), "remote_fall: the dumps were printed")
    if not all(got.values()):
        print(text[-3000:])
        return
    fall = [(t, d) for t, g in got.items() for d in g[1].values() if d["kind"] == "falling"]
    run.check(any(d["block"] == "145" for _, d in fall), f"remote_fall: the client has the falling anvil ({fall[:1]})")
    ys = [dumps(text).get(t, {}).get("table", {}).get("fallingblock", []) for t in tags[:6]]
    ys = [y[0][2] for y in ys if y]
    run.check(len(ys) >= 2 and ys[-1] < ys[0] - 1.0, f"remote_fall: the anvil falls ({ys[:1]} .. {ys[-1:]})")
    eye = [t for t, g in got.items() if any(d["kind"] == "eye" for d in g[1].values())]
    print("remote_fall: eye seen in", eye)
    run.check(bool(eye), "remote_fall: the client has the eye of ender")
    run.check(Path(shot).exists(), "remote_fall: the shot was saved")


def scenario_remote_end(run):
    """D232 (play-test 2: "in the End, block breaks and places are not shown until a server restart"): the player (survival) walks into an end
    portal of a server game, places a block of glass on the obsidian platform and digs it up again. The world the client made for the End
    follows the changes for its renderer (`track_dirty`: a world made at a dimension change did not, and the blocks were stored but never
    meshed), and holds them. (A creative player walking into the portal is another matter: see the report.)"""
    name = "McSee"
    shot0 = (run.work / "remote-end-placed.png").as_posix()
    shot1 = (run.work / "remote-end-dug.png").as_posix()
    steps = ["untilitem:36", "wait:5", "stand:254.5,253.5", "stand:254.5,263.5", "look:-90,0", "keys:f,17", "untildim:1", "wait:100", "dump:end", "block:101,49,2",
             "slotitem:20", "lookat:101.5,49.0,2.5", "wait:6", "use", "wait:12", "block:101,49,2", f"shot:{shot0}", "wait:2", "leftdown", "wait:25",
             "leftup", "wait:6", "block:101,49,2", f"shot:{shot1}", "wait:3", "dump:after", "quit"]
    a = run.spawn(name, "|".join(steps), "see.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    time.sleep(1.0)
    run.give(name, [(20, 64)])
    text = run.finish(a, timeout=300)
    d = dumps(text)
    run.check("end" in d and "after" in d, "remote_end: the dumps were printed")
    if "end" not in d or "after" not in d:
        print(text[-3000:])
        return
    run.check(abs(d["end"]["pos"][0] - 100.5) < 3 and 49.0 < d["end"]["pos"][1] < 55.0, f"remote_end: the player is in the End ({d['end']['pos']})")
    blocks = re.findall(r"\[client\] block (-?\d+),(-?\d+),(-?\d+): (-?\d+):(-?\d+) dimension (-?\d+) dirty-tracking (\w+)", text)
    print("remote_end: blocks", blocks)
    run.check(len(blocks) == 3, "remote_end: three probes")
    if len(blocks) == 3:
        ids = [int(b[3]) for b in blocks]
        run.check(ids == [0, 20, 0], f"remote_end: nothing, the glass placed, nothing again ({ids})")
        run.check(all(b[5] == "1" for b in blocks), "remote_end: the client's world is the End's")
        run.check(all(b[6] == "true" for b in blocks), "remote_end: the End's world follows the changes for the renderer")
    run.check(Path(shot0).exists() and Path(shot1).exists(), "remote_end: the shots were saved")


def scenario_remote_endcreative(run):
    """D238 (play-test 2, server finding): a CREATIVE player walks into an end portal of a server game. `handlePlayerMove` goes on with the
    world it read before the move, so a creative player (no "moved wrongly") is put at the packet's overworld coordinates inside the End, and
    the End's chunks around the platform are no longer watched: they unload under the entity the server teleports there every 20 ticks. The
    player's entity then leaves the End's list (`World.tickEntities`: `entitiesToRemove`) while the handler goes on with the object. The server
    must go on (it panicked at the next move packet). The client, whose terrain is the server's, waits for chunks of the platform it never gets:
    as in the original, it is not asked to finish."""
    name = "McSeeC"
    steps = ["untilitem:36", "untilcreative", "wait:5", "stand:254.5,253.5", "stand:254.5,263.5", "look:-90,0", "keys:f,17", "untildim:1", "wait:100", "quit"]
    a = run.spawn(name, "|".join(steps), "seec.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    time.sleep(1.0)
    run.give(name, [(20, 64)])
    run.server.proc.send(f"gamemode 1 {name}")
    in_end = a.wait_for("spawned at 100.00", 120)
    run.check(in_end, "remote_endcreative: the client was carried to the End")
    time.sleep(25.0)
    log = run.server.proc.text()
    run.check(run.server.proc.p.poll() is None and "panicked" not in log, "remote_endcreative: the server went on (no panic) 25 s after the portal")
    run.server.proc.send("list")
    time.sleep(1.0)
    run.check(name in run.server.proc.text()[len(log):] or run.server.proc.p.poll() is None, "remote_endcreative: the server still answers")


def scenario_pause(run):
    """Slice 1.3, the integrated server only: the game menu pauses the game (`Minecraft.paused`, `LocalConnection.setPaused`): the client
    world's clock stands still while the menu is open, the server thread saves once as it pauses ("Saving and pausing game...") and the
    game goes on when the menu closes; "Save and Quit to Title" ends the connection, stops the server and waits for it (players saved),
    and the end of a client (the window closing) does the same."""
    name = "McPause"
    steps = ["wait:10", "time:a", "key:1", "wait:5", "time:b", "wait:60", "time:c", "esc", "wait:30", "time:d", "leave"]
    a = start_player(run, name, steps, "pause-a.log", gives=[])
    text = run.finish(a, timeout=120)
    t = {m.group(1): int(m.group(2)) for m in re.finditer(r"\[client\] time (\w+): (-?\d+)", text)}
    ok = set("abcd") <= set(t)
    run.check(ok, f"pause: the client printed its clocks ({t})")
    if not ok:
        print(text[-3000:])
        return
    run.check(t["b"] >= t["a"], f"pause: the clock runs before the menu ({t['a']} -> {t['b']})")
    run.check(t["c"] == t["b"], f"pause: the clock stands still behind the game menu ({t['b']} -> {t['c']} over 60 ticks)")
    run.check(t["d"] >= t["c"] + 20, f"pause: the game goes on when the menu closes ({t['c']} -> {t['d']})")
    cut = text.index("[client] step: key:1")
    run.check("Saving and pausing game..." not in text[:cut], "pause: the login did not pause the game (the position packet closes the downloading screen in the login's tick)")
    after = text[cut:]
    run.check(after.count("Saving and pausing game...") == 1, f"pause: the server saved once as the game paused ({after.count('Saving and pausing game...')})")
    run.check("[client] left the world" in text and "[client] the integrated server stopped" in text,
              "pause: Save and Quit stopped the server and waited for its thread")
    run.check("Saving worlds" in text, "pause: the server saved the worlds as it stopped")
    run.check((run.work / "world" / "players" / f"{name}.dat").exists(), "pause: the player was saved")
    b = run.spawn(name, "|".join(["wait:20", "dump:again", "quit"]), "pause-b.log", game="game-b")
    tb = run.finish(b)
    run.check("again" in dumps(tb), "pause: the second session came back in the saved world")
    run.check("[client] the integrated server stopped" in tb, "pause: the end of the client (the window closing) stopped the server and waited for it")


def scenario_lanscreen(run):
    """Slice 1.5, the LAN run only: Open to LAN through the screens. The host opens the game menu (the game pauses), clicks "Open to LAN",
    chooses creative and "Allow Cheats: ON" and "Start LAN World": the chat says "Local game hosted on port N" (`commands.publish.started`),
    the game no longer pauses behind the menu (`isGamePaused`: the host's clock goes on with the game menu open). The joiner starts on the
    multiplayer screen: its `LanServerDetector` hears the host's `LanServerPinger` (the datagram `[MOTD]..[/MOTD][AD]port[/AD]`), the entry is
    selected and joined; it is in creative mode (the screen's game mode) and an operator (the screen's cheats): its `/give` works."""
    host, guest = "McHost", "McGuest"
    steps_h = ["wait:20", "time:a", "key:1", "wait:5", "time:b", "wait:30", "time:c", "screen:lan", "wait:3", "screen:mode", "screen:cheats", "screen:start",
               "wait:20", "esc", "wait:10", "key:1", "wait:5", "time:d", "wait:60", "time:e", "esc", "wait:600", "dump:host", "quit"]
    a = run.spawn(host, "|".join(steps_h), "host.log", screen=True)
    run.check(wait_login(run, host), f"{host}: the host is in")
    text_a_so_far = a.text()
    run.check(f"[CHAT] Local game hosted on port {run.server.port}" in text_a_so_far, f"lanscreen: the chat says 'Local game hosted on port {run.server.port}' (commands.publish.started)")
    b = run.spawn(guest, "|".join(["untilcreative", "wait:10", "say:/give McGuest 4 3", "wait:40", "dump:guest", "quit"]), "guest.log", game="game-b", lan_list=True)
    run.check(wait_login(run, guest, timeout=120), f"{guest}: the joiner is in (through the LAN list)")
    tb = run.finish(b, timeout=200)
    ta = run.finish(a, timeout=200)
    run.check("joining the LAN game" in tb and f"127.0.0.1:{run.server.port}" in tb, "lanscreen: the multiplayer screen listed the host's game (address and port from the datagram)")
    t = {m.group(1): int(m.group(2)) for m in re.finditer(r"\[client\] time (\w+): (-?\d+)", ta)}
    run.check(set("abcde") <= set(t), f"lanscreen: the host printed its clocks ({t})")
    if set("abcde") <= set(t):
        run.check(t["c"] == t["b"], f"lanscreen: the game pauses behind the menu before it is published ({t['b']} -> {t['c']})")
        run.check(t["e"] >= t["d"] + 40, f"lanscreen: a published game does not pause behind the game menu ({t['d']} -> {t['e']})")
    db = dumps(tb).get("guest")
    run.check(db is not None, "lanscreen: the joiner printed its dump")
    if db:
        run.check(any(v.startswith("4*3@") for v in steady(db["w0"]).values()), f"lanscreen: the joiner is an operator (its /give gave 3 cobblestone: {steady(db['w0'])})")


def scenario_ragdoll_walk(run):
    """PT22-R1 (ragdoll): walking, then the ragdoll key: the body falls over mid-stride carrying the walk (it used to stand straight and fall
    back). Shots of the F5 view behind the body right after the key and a few ticks later."""
    name = "McRag"
    shots = [(run.work / f"ragdoll-walk-{n}.png").as_posix() for n in range(7)]
    steps = ["stand:273.5,236.5", "wait:20", "look:-90,0", "keys:f,70", "wait:26", "ragdoll"]
    for n, w in enumerate([1, 2, 3, 3, 5, 8, 14]):
        steps += [f"wait:{w}", f"shot:{shots[n]}"]
    steps += ["wait:5", "quit"]
    a = run.spawn(name, "|".join(steps), "rag.log")
    run.check(wait_login(run, name), f"{name}: the client is in")
    text = run.finish(a, timeout=240)
    run.check("[ragdoll] body of entity" in text and "own" in text, "ragdoll_walk: the own body started")
    # (the shots and the log go where the report can see them: run/ is not readable for the agents)
    out = Path("U:/mcwt/reports/pt22-rag")
    out.mkdir(parents=True, exist_ok=True)
    for x in shots:
        if Path(x).exists():
            shutil.copy(x, out)
    (out / "rag.log").write_text(text, encoding="utf-8", errors="replace")
    print(chr(10).join(l for l in text.splitlines() if "ragdoll" in l.lower() or "step:" in l)[-3000:])
    run.check(all(Path(x).exists() for x in shots), "ragdoll_walk: the shots were saved")


SCENARIOS = {"drop": scenario_drop, "dropcreative": scenario_dropcreative, "xp": scenario_xp, "pick": scenario_pick, "horseride": scenario_horseride, "trade": scenario_trade, "horse": scenario_horse, "creative": scenario_creative, "creativeinv": scenario_creativeinv, "playerlist": scenario_playerlist, "sounds": scenario_sounds, "download": scenario_download, "menus": scenario_menus, "modes": scenario_modes, "throws": scenario_throws, "tables": scenario_tables, "more": scenario_more, "entities": scenario_entities, "riding": scenario_riding,
             "ridequit": scenario_ridequit, "pvp": scenario_pvp, "pvpcrit": scenario_pvpcrit, "critcow": scenario_critcow, "remote_cart": scenario_remote_cart, "remote_high": scenario_remote_high, "remote_boat": scenario_remote_boat, "remote_ents": scenario_remote_ents, "remote_dragon": scenario_remote_dragon, "remote_dispense": scenario_remote_dispense, "remote_piston": scenario_remote_piston, "remote_fall": scenario_remote_fall, "remote_end": scenario_remote_end, "remote_mobs": scenario_remote_mobs, "remote_endcreative": scenario_remote_endcreative, "pause": scenario_pause, "lanscreen": scenario_lanscreen, "ragdoll_walk": scenario_ragdoll_walk}
ORIGINAL_ONLY = set()
INTEGRATED_ONLY = {"pause"}
LAN_ONLY = {"lanscreen"}
# the scenarios with a second player at the same time: the integrated server has one until LAN (slice 5)
NEEDS_PEER = {"playerlist", "sounds", "download", "pvp", "pvpcrit", "remote_cart", "remote_high", "remote_boat"}
WORLD_OF = {"remote_boat": "mp_render", "remote_ents": "mp_remote", "remote_dragon": "mp_dragon", "remote_dispense": "mp_remote", "remote_piston": "mp_remote", "remote_fall": "mp_remote", "remote_end": "mp_end", "remote_mobs": "mp_mobs", "remote_endcreative": "mp_end", "horse": "mp_net_ents", "horseride": "mp_net_ents", "trade": "mp_net_ents"}  # the scenarios that need more than the plain world


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original", "integrated", "lan"), default="rust")
    ap.add_argument("--only", default=None, help="comma separated; default: all")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        pk = ["-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else [])
        subprocess.run([testpar.cargo_exe(env), "build", "--release", *pk], cwd=ROOT, env=env, check=True)
    run = Run(a)
    server_class = {"rust": RustServer, "original": OriginalServer, "integrated": IntegratedServer, "lan": LanServer}[a.server]
    for f in (run.client, run.jar, *server_class(run.base, 0, 0, False).files()):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    if a.only:
        names = a.only.split(",")
    elif a.server == "lan":
        names = [n for n in SCENARIOS if n in NEEDS_PEER or n in LAN_ONLY]
    else:
        names = [n for n in SCENARIOS if (a.server == "original" or n not in ORIGINAL_ONLY) and (a.server != "integrated" or n not in NEEDS_PEER) and (a.server == "integrated" or n not in INTEGRATED_ONLY) and n not in LAN_ONLY]
    for name in names:
        print(f"--- {name} ({a.server} server)")
        before = len(run.results)
        run.begin(name)
        try:
            SCENARIOS[name](run)
        except Abort as e:
            run.check(False, f"{name}: HARNESS ABORT: {e}")
        finally:
            tail = run.server.proc.text()[-2500:] if run.server else ""
            run.end()
        if any(not ok for ok, _ in run.results[before:]):
            print(f"\nserver log of {name} (tail):\n" + tail)
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print(f"\n{len(bad)} checks FAILED")
        return 1
    print(f"multiplayer net checks passed ({a.server} server)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
