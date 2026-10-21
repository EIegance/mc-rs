"""Soak of single-player through the integrated server (integrated server slice 6; the gate of the switch).

    python -I tools/scripts/soak_integrated.py [--minutes 35] [--seed 7] [--bots 2] [--view 10] [--no-build]

One client (`mc-client --open new:SEED:cheats`, the real window, `MC_BG_FPS=30`) plays a fixed world for the whole time with a scripted
player (`--do @script`: walking, jumping, digging, placing, eating, drawing a bow, the inventory, the game menu that pauses and saves)
while this script types console lines on its stdin (`MC_STDIN_CHAT=1`: `give`, `tp` 100-4000 blocks away at a height, `kill`,
`gamemode`, `time set`, `weather`, `difficulty`, `effect`, `xp`, `gamerule`, `save-all` ...) on a seeded random schedule. About a third into
the run the scripted player opens the game to the LAN through the screens (creative, cheats) and `mc_bot` players join it for the rest
of the time (the same bots as `docs/SOAK_SERVE.md`'s bot soak), so the tracker, the player list and several viewers are in the soak.

The verdict reads the client's log: a `panicked at`, `crash`, `not ported`, `Can't keep up`, the exit code, the memory of the process.
If the client ends early (a "not ported" panic ends the world with the disconnect screen, a real crash exits -1) the item is
recorded and the world is reopened (`--integrated <saved world>`) with the rest of the time.

Everything started is killed in `finally` (the client, the bots); a hard timeout ends the run whatever happens.
Output: run/soak-integrated/{client-N.log, bots.log, summary.txt}.
"""
import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
import testpar  # noqa: E402

NAME = "Soak"
WORK = ROOT / "run" / "soak-integrated"
EXE = ".exe" if os.name == "nt" else ""

# the lines typed on the console: (weight, builder(rng) -> line)
GIVES = [
    (261, 1, 0), (262, 64, 0), (267, 1, 0), (276, 1, 0), (298, 1, 0), (299, 1, 0), (300, 1, 0), (301, 1, 0), (306, 1, 0), (310, 1, 0),
    (311, 1, 0), (312, 1, 0), (313, 1, 0), (46, 16, 0), (259, 1, 0), (326, 1, 0), (327, 1, 0), (368, 8, 0), (381, 4, 0), (333, 1, 0),
    (328, 1, 0), (329, 1, 0), (346, 1, 0), (355, 1, 0), (6, 8, 0), (351, 16, 15), (297, 8, 0), (364, 8, 0), (260, 8, 0), (322, 4, 0),
    (373, 4, 16), (373, 4, 8193), (373, 4, 16385), (373, 4, 16418), (384, 8, 0), (116, 1, 0), (58, 1, 0), (61, 1, 0), (54, 1, 0), (23, 1, 0),
    (158, 1, 0), (33, 1, 0), (29, 1, 0), (50, 16, 0), (76, 8, 0), (69, 4, 0), (77, 4, 0), (65, 8, 0), (1, 64, 0), (3, 64, 0), (12, 64, 0),
    (13, 64, 0), (17, 64, 0), (8, 1, 0), (10, 1, 0), (81, 4, 0), (87, 8, 0), (88, 8, 0), (79, 4, 0), (95, 4, 0), (145, 1, 0), (130, 1, 0),
    (379, 1, 0), (380, 1, 0), (389, 1, 0), (395, 1, 0), (397, 1, 3), (387, 1, 0), (340, 1, 0), (347, 1, 0), (345, 1, 0), (386, 1, 0),
]
# spawn eggs (383:id): the mobs that live in the overworld, the Nether and the End
EGGS = [50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 65, 66, 90, 91, 92, 93, 94, 95, 96, 97, 98, 100, 120]


def console_line(rng):
    kinds = [
        (18, "give"), (14, "egg"), (9, "tp"), (4, "kill"), (6, "gamemode"), (6, "time"), (4, "weather"), (3, "difficulty"), (4, "effect"),
        (3, "xp"), (2, "gamerule"), (3, "save"), (3, "chat"), (2, "clear"), (2, "enchant"), (1, "spawnpoint"), (1, "misc"), (1, "defaultgamemode"),
    ]
    kind = rng.choices([k for _, k in kinds], [w for w, _ in kinds])[0]
    if kind == "give":
        i, n, m = rng.choice(GIVES)
        return f"give {NAME} {i} {n} {m}"
    if kind == "egg":
        return f"give {NAME} 383 {rng.randint(1, 4)} {rng.choice(EGGS)}"
    if kind == "tp":
        far = rng.random() < 0.5
        r = 4000 if far else 300
        return f"tp {NAME} {rng.randint(-r, r)} {rng.randint(70, 200)} {rng.randint(-r, r)}"
    if kind == "kill":
        return f"kill {NAME}"
    if kind == "gamemode":
        return f"gamemode {rng.choice([0, 0, 1, 2])} {NAME}"
    if kind == "time":
        return "time set " + str(rng.choice([0, 6000, 12500, 13000, 14000, 18000]))
    if kind == "weather":
        return "weather " + rng.choice(["clear", "rain", "thunder"]) + " " + str(rng.choice([60, 600]))
    if kind == "difficulty":
        return f"difficulty {rng.choice([0, 1, 2, 3, 3])}"
    if kind == "effect":
        return f"effect {NAME} {rng.randint(1, 23)} {rng.choice([5, 30])} {rng.randint(0, 3)}"
    if kind == "xp":
        return f"xp {rng.choice([5, 30, 200])} {NAME}"
    if kind == "gamerule":
        return f"gamerule {rng.choice(['doFireTick', 'mobGriefing', 'keepInventory', 'doMobSpawning'])} {rng.choice(['true', 'false'])}"
    if kind == "save":
        return rng.choice(["save-all", "save-on", "save-all"])
    if kind == "chat":
        return rng.choice([f"say soak {rng.randint(0, 999)}", f"me waves {rng.randint(0, 99)}", f"tell {NAME} hello {rng.randint(0, 99)}", "list", "seed"])
    if kind == "clear":
        return f"clear {NAME}"
    if kind == "enchant":
        return f"enchant {NAME} {rng.randint(0, 50)} {rng.randint(1, 3)}"
    if kind == "spawnpoint":
        return f"spawnpoint {NAME}"
    if kind == "defaultgamemode":
        return f"defaultgamemode {rng.choice([0, 1])}"
    return rng.choice(["help", "toggledownfall", "setworldspawn", "difficulty 3"])


def script_steps(rng, ticks, publish_at):
    """The scripted player's `--do` steps for about `ticks` client ticks (a step costs a tick, `wait:N` / `keys:..,N` N ticks)."""
    steps, t = [], 0

    def add(step, cost=1):
        nonlocal t
        steps.append(step)
        t += cost

    published = False
    add("wait:40", 40)
    while t < ticks:
        if publish_at is not None and not published and t >= publish_at:
            # Open to LAN with creative and cheats, through the screens: the bots join afterwards
            for s in ("key:1", "wait:5", "screen:lan", "wait:3", "screen:mode", "screen:cheats", "screen:start", "wait:20"):
                add(s, 5 if s.startswith("wait") else 1)
            published = True
            continue
        r = rng.random()
        if r < 0.30:
            add(f"look:{rng.randint(0, 359)},{rng.randint(-30, 50)}")
            n = rng.randint(20, 160)
            add(f"keys:{rng.choice(['f', 'f', 'fj', 'fs', 'fl', 'fr', 'b'])},{n}", n)
        elif r < 0.40:
            add(f"slot:{rng.randint(0, 8)}")
            add("use")
        elif r < 0.50:
            add("leftdown")
            n = rng.randint(10, 80)
            add(f"wait:{n}", n)
            add("leftup")
        elif r < 0.58:
            add(f"slot:{rng.randint(0, 8)}")
            add("rightdown")
            n = rng.randint(10, 60)
            add(f"wait:{n}", n)
            add("rightup")
        elif r < 0.64:
            add("attack")
            add("wait:6", 6)
        elif r < 0.70:
            add(f"drop{rng.choice(['', ':all'])}")
        elif r < 0.78:
            # the survival / creative inventory
            add("inv")
            add("wait:20", 20)
            add("esc")
        elif r < 0.84:
            # the game menu pauses the game (and saves once) while it is open
            add("esc")
            n = rng.randint(30, 80)
            add(f"wait:{n}", n)
            add("esc")
        elif r < 0.88:
            add(f"sneak:{rng.choice(['on', 'off'])}")
        elif r < 0.94:
            add("keys:j,10", 10)
        else:
            n = rng.randint(20, 120)
            add(f"wait:{n}", n)
    add("sneak:off")
    add("wait:40", 40)
    add("leave")
    return steps


def rss_mb(pid):
    """The working set of a process in MB (tasklist on Windows, ps elsewhere); None when it is gone."""
    try:
        if os.name == "nt":
            out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"], capture_output=True, text=True, timeout=20).stdout
            m = re.search(r'"([\d.,\s\xa0]+) K"', out)
            return int(re.sub(r"\D", "", m.group(1))) // 1024 if m else None
        out = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True, timeout=20).stdout.strip()
        return int(out) // 1024 if out else None
    except Exception:
        return None


def kill_tree(p):
    if p is not None and p.poll() is None:
        if os.name == "nt":
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        else:
            p.kill()


class Child:
    """A process whose output goes to a log file and a list of lines (read on a thread)."""

    def __init__(self, cmd, log, env=None, stdin=False):
        self.f = open(log, "w", encoding="utf-8", errors="replace")
        self.lines = []
        self.p = bgproc.popen_background(cmd, stdin=subprocess.PIPE if stdin else None, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", env=env)
        self.t = threading.Thread(target=self._read, daemon=True)
        self.t.start()

    def _read(self):
        for line in self.p.stdout:
            self.lines.append(line)
            self.f.write(line)
            self.f.flush()

    def text(self):
        return "".join(self.lines)

    def send(self, line):
        try:
            self.p.stdin.write(line + "\n")
            self.p.stdin.flush()
        except OSError:
            pass

    def stop(self):
        kill_tree(self.p)
        self.t.join(timeout=5)
        self.f.close()


def serve_only(a, server, bot_exe, port, start, budget, samples):
    """Slice M1: mc_serve and the bots alone for the whole time; the server's working set every `--sample` seconds, the verdict in summary.txt."""
    bots = Child([str(bot_exe), "--host", "127.0.0.1", "--port", str(port), "--bots", str(a.bots), "--prefix", "SoakBot", "--seed", str(a.seed), "--minutes", f"{a.minutes:.1f}"],
                 WORK / "bots.log")
    try:
        nxt = time.time() + a.sample
        while time.time() < start + budget and server.p.poll() is None:
            if time.time() >= nxt:
                nxt += a.sample
                samples.append((int(time.time() - start), rss_mb(server.p.pid)))
                print(f"[soak] {int(time.time() - start)} s: mc_serve {samples[-1][1]} MB", flush=True)
            time.sleep(0.5)
    finally:
        bots.stop()
    out = [f"soak of mc_serve alone: seed {a.seed}, view {a.view}, bots {a.bots}, {(time.time() - start) / 60:.1f} min", f"  mc_serve memory samples (s, MB): {samples[::max(1, len(samples) // 12)]}"]
    out += ["  bots:"] + ["    " + l for l in bots.text().splitlines() if l.startswith("SoakBot") or l.startswith("----")]
    (WORK / "summary.txt").write_text("\n".join(out), encoding="utf-8")
    print("\n".join(out))


PROBLEMS = re.compile(r"panicked at|Encountered an unexpected exception|Game crashed|not ported|Can't keep up|Failed to handle packet|Internal server error|DEAD|integrated server ended with an error")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--minutes", type=float, default=35.0)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--bots", type=int, default=2)
    ap.add_argument("--view", type=int, default=10, help="the server's view distance (vanilla 10)")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--memstat", action="store_true", help="slice M1: build with the counting allocator (client feature memstat), MC_MEMSTAT=1: [memstat] lines in the client log")
    ap.add_argument("--target-dir", default=None, help="the cargo target dir of the client (default: target)")
    ap.add_argument("--work", default=None, help="the output directory (default: run/soak-integrated)")
    ap.add_argument("--server", choices=["integrated", "serve"], default="integrated",
                    help="slice M1: `serve`: the client is a plain multiplayer client on a mc_serve process (127.0.0.1), not the integrated server")
    ap.add_argument("--serve-port", type=int, default=25777)
    ap.add_argument("--no-client", action="store_true", help="slice M1, with --server serve: no client, only mc_serve and the bots (the server's own memory)")
    ap.add_argument("--sample", type=float, default=60.0, help="seconds between the memory samples")
    a = ap.parse_args()
    global WORK
    if a.work:
        WORK = Path(a.work)
    tdir = Path(a.target_dir) if a.target_dir else ROOT / "target"
    client = tdir / "release" / f"mc-client{EXE}"
    bot_exe = tdir / "release" / f"mc_bot{EXE}"
    serve_exe = tdir / "release" / f"mc_serve{EXE}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    if not a.no_build:
        env = testpar.cargo_env()
        if a.target_dir:
            env["CARGO_TARGET_DIR"] = str(tdir)
        cmd = [testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"] + (["--features", "client/memstat"] if a.memstat else [])
        subprocess.run(cmd, cwd=ROOT, env=env, check=True)
    if a.no_client:
        a.server = "serve"
    for f in (client, jar) + ((bot_exe,) if a.bots else ()) + ((serve_exe,) if a.server == "serve" else ()):
        if not f.exists():
            print(f"missing {f}")
            return 2
    shutil.rmtree(WORK, ignore_errors=True)
    game = WORK / "game"
    game.mkdir(parents=True)
    # (hard, as the bot soak; a window that is not focused would open the game menu)
    (game / "options.txt").write_text("pauseOnLostFocus:false\ndifficulty:3\n")
    rng = random.Random(a.seed)
    start = time.time()
    budget = a.minutes * 60.0
    hard_end = start + budget + 420
    problems, runs, samples = [], [], []
    bots = None
    port = None
    run = 0
    server = None
    serve_port = a.serve_port
    try:
        if a.server == "serve":
            sdir = WORK / "serve"
            (sdir / "files").mkdir(parents=True)
            server = Child([str(serve_exe), "--seed", str(a.seed), "--port", str(serve_port), "--view", str(a.view), "--op", NAME] + [x for i in range(1, a.bots + 1) for x in ("--op", f"SoakBot{i}")] + ["--jar", str(jar),
                            "--world", str(sdir / "world"), "--files", str(sdir / "files"), "--host", "127.0.0.1"], WORK / "server.log")
            t0 = time.time()
            while "Done." not in server.text() and time.time() < t0 + 240 and server.p.poll() is None:
                time.sleep(0.5)
            print(f"[soak] mc_serve pid {server.p.pid}: {'up' if 'Done.' in server.text() else 'NOT up'} after {time.time() - t0:.0f} s")
            start = time.time()
            hard_end = start + budget + 420
            if a.no_client:
                serve_only(a, server, bot_exe, serve_port, start, budget, samples)
                return 0
        while time.time() < start + budget - 20 and time.time() < hard_end and run < 8:
            run += 1
            left = start + budget - time.time()
            ticks = int(left * 20 * 0.97)
            # the client plays at 20 ticks a second, plus the loading: the script ends a little before the budget
            publish_at = int(ticks * 0.3) if a.bots and run == 1 and a.server == "integrated" else None
            script = WORK / f"script-{run}.txt"
            script.write_text("\n".join(script_steps(rng, ticks, publish_at)))
            log = WORK / f"client-{run}.log"
            cmd = [str(client), "--jar", str(jar), "--gameDir", str(game), "--username", NAME, "--no-tips", "--do", "@" + str(script)]
            if a.server == "serve":
                cmd += ["--connect", f"127.0.0.1:{serve_port}"]
            elif run == 1:
                cmd += ["--open", f"new:{a.seed}:cheats"]
            else:
                cmd += ["--integrated", str(game / "saves" / f"Preview {a.seed}")]
            env = dict(os.environ, MC_BG_FPS="30", MC_NO_FOCUS="1", MC_STDIN_CHAT="1", MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1", RUST_BACKTRACE="1",
                       MC_INTEGRATED_VIEW=str(a.view), MC_LAN_HOST="127.0.0.1")
            if a.memstat:
                env["MC_MEMSTAT"] = "1"
            c = Child(cmd, log, env=env, stdin=True)
            print(f"[soak] run {run}: client pid {c.p.pid}, {left / 60:.1f} min left, script {len(script.read_text().splitlines())} steps")
            logged_in = False
            next_event = None
            next_sample = time.time() + a.sample
            seen = 0
            early = False
            while c.p.poll() is None and time.time() < hard_end:
                now = time.time()
                if not logged_in and "[net] logged in:" in c.text():
                    logged_in = True
                    next_event = now + 20
                    print(f"[soak] run {run}: logged in after {now - start:.0f} s")
                if logged_in and now >= next_event and now < start + budget:
                    line = console_line(rng)
                    c.send(line)
                    next_event = now + rng.uniform(4, 14)
                if bots is None and a.bots and port is None:
                    m = re.search(r"Local game hosted on port (\d+)", c.text())
                    if m is None and a.server == "serve" and logged_in and now - start > 0.3 * budget:
                        m = re.match(r"(\d+)", str(serve_port))
                    if m:
                        port = int(m.group(1))
                        left_min = max(1.0, (start + budget - now) / 60 - 0.5)
                        bots = Child([str(bot_exe), "--host", "127.0.0.1", "--port", str(port), "--bots", str(a.bots), "--prefix", "SoakBot", "--seed", str(a.seed), "--minutes", f"{left_min:.1f}"],
                                     WORK / "bots.log")
                        print(f"[soak] the game is on the LAN at port {port}: {a.bots} bots for {left_min:.1f} min")
                if now >= next_sample:
                    next_sample = now + a.sample
                    mb = rss_mb(c.p.pid)
                    samples.append((int(now - start), mb))
                    text = c.text()
                    n = len(text)
                    new = [l for l in text[seen:].splitlines() if PROBLEMS.search(l)]
                    seen = n
                    for l in new[:5]:
                        print(f"[soak] {int(now - start)} s: {l.strip()[:200]}")
                    smb = rss_mb(server.p.pid) if server is not None else None
                    print(f"[soak] {int(now - start)} s: client {mb} MB, {len(c.lines)} log lines" + (f", mc_serve {smb} MB" if server is not None else ""), flush=True)
                # a "not ported" panic ends the world: the client shows the disconnect screen and waits there for ever
                if logged_in and "[client] the integrated server ended with an error" in c.text() and now > start + 5:
                    time.sleep(3)
                    print(f"[soak] run {run}: the integrated server ended with an error at {int(now - start)} s: leaving the client")
                    early = True
                    break
                time.sleep(0.5)
            code = c.p.poll()
            if code is None and not early:
                print(f"[soak] run {run}: HARD TIMEOUT, killing the client")
                problems.append(f"run {run}: hard timeout (the client did not finish)")
            c.stop()
            text = c.text()
            runs.append((run, code, time.time() - start))
            found = [l.strip() for l in text.splitlines() if PROBLEMS.search(l)]
            for l in found:
                problems.append(f"run {run}: {l[:300]}")
            print(f"[soak] run {run}: exit {code} at {time.time() - start:.0f} s, {len(found)} problem lines")
            if code == 0 and "[client] left the world" in text:
                break
            if a.server == "serve":
                break
            if time.time() < start + budget - 60:
                print(f"[soak] run {run} ended early ({code}): reopening the world")
                # the first thing after a reopen is somewhere else (the same state would hit the same gap again)
                time.sleep(2)
    finally:
        if bots is not None:
            bots.stop()
        if server is not None:
            server.stop()
    elapsed = time.time() - start
    bot_text = bots.text() if bots is not None else ""
    out = [f"soak of the integrated server: seed {a.seed}, view {a.view}, bots {a.bots}, {elapsed / 60:.1f} min wall clock, runs {runs}"]
    out += [f"  memory samples (s, MB): {samples[::max(1, len(samples) // 12)]}"]
    if bot_text:
        out += ["  bots:"] + ["    " + l for l in bot_text.splitlines() if l.startswith("SoakBot") or l.startswith("----")]
    panics = [p for p in problems if "panicked at" in p or "crash" in p.lower() or "not ported" in p]
    keepup = [p for p in problems if "Can't keep up" in p]
    out += [f"  problem lines: {len(problems)} (panics / crashes / not ported: {len(panics)}, can't keep up: {len(keepup)})"]
    out += ["    " + p for p in sorted(set(problems))[:40]]
    ok = elapsed >= budget * 0.9 and not panics and all(r[1] in (0, None) for r in runs[-1:])
    out += [f"SOAK {'OK' if ok else 'FAILED'}"]
    (WORK / "summary.txt").write_text("\n".join(out), encoding="utf-8")
    print("\n".join(out))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
