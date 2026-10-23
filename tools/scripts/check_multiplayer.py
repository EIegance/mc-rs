"""Multiplayer check (D179): the Rust client joins a server over loopback, stands in the world, sends one chat line,
saves a screenshot and exits. Asserts what the server logged (the login, the chat line) and what the client logged (the
login, the chunks, the chat echo). No Mojang server and no session server is involved: offline accounts only.

The server is our Rust one (`mc_serve`, the default) or Mojang's ORIGINAL 1.6.4 server (`--server original`: started through
`run_reference.py` on 127.0.0.1 with online-mode=false). With the original one, `--vanilla-client` also starts the original
client as a visitor, which a Rust client must then see standing in the world.

Run: python -I tools/scripts/check_multiplayer.py [--server rust|original|lan] [--vanilla-client] [--no-build] [--keep]
                                                  [--frames N] [--seed N]
Output: run/multiplayer-check[-original]/{server.log, client*.log, client*.png}. Needs vendor-private/1.6.4/client.jar and a
window system (the client opens a window, as tools/scripts/screens.py does).
"""
import argparse
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
import testpar  # noqa: E402

LINE = "hello from the rust client"
NAME = "McTest"


def free_port() -> int:
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


class Proc:
    """A child process whose output is collected on a thread (and written to a log file)."""

    def __init__(self, cmd, log: Path, cwd=None, stdin=False, env=None):
        self.log = log.open("w", encoding="utf-8", errors="replace")
        self.lines = []
        self.p = bgproc.popen_background(cmd, cwd=cwd, stdin=subprocess.PIPE if stdin else None, stdout=subprocess.PIPE,
                                         stderr=subprocess.STDOUT, text=True, errors="replace", env=env)
        self.t = threading.Thread(target=self._read, daemon=True)
        self.t.start()

    def _read(self):
        for line in self.p.stdout:
            self.lines.append(line)
            self.log.write(line)
            self.log.flush()

    def text(self) -> str:
        return "".join(self.lines)

    def wait_for(self, marker: str, timeout: float) -> bool:
        end = time.time() + timeout
        while time.time() < end:
            if marker in self.text():
                return True
            if self.p.poll() is not None:
                return marker in self.text()
            time.sleep(0.1)
        return False

    def send(self, line: str):
        self.p.stdin.write(line + "\n")
        self.p.stdin.flush()

    def stop(self):
        """Kills only the process this object started (and what it started, for the original server's launcher)."""
        if self.p.poll() is None:
            if os.name == "nt":
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(self.p.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            else:
                self.p.kill()
        self.t.join(timeout=5)
        self.log.close()


class RustServer:
    """`mc_serve`: what its console prints for a login, a chat line and a leaving player."""

    kind = "rust"
    ready = "Listening on"
    # (what the server says when it stops with a player online: the connection is simply gone)
    stop_reason = "lost: disconnect."

    def __init__(self, work: Path, port: int, seed: int, build: bool, world_src: Path = None):
        exe = ".exe" if os.name == "nt" else ""
        self.exe = ROOT / "target" / "release" / f"mc_serve{exe}"
        self.work, self.port, self.seed = work, port, seed
        self.world_src = world_src  # a world directory to start from (copied), else a new world of the seed
        self.proc = None

    def files(self):
        return [self.exe]

    def start(self):
        if self.world_src is not None:
            shutil.copytree(self.world_src, self.work / "world")
        else:
            (self.work / "world").mkdir(parents=True)
        extra = ["--spawn-protection", "0"] if self.world_src is not None else []
        if os.environ.get("MCR_ENCH_REWORK") == "1":
            # the enchanting rework (extension, ENCH-4/5): `server.properties` next to the world with the switch on (check_containers.py --ench)
            (self.work / "server.properties").write_text("online-mode=false\nenchanting-rework=true\n", encoding="utf-8")
            extra += ["--files", str(self.work)]
        self.proc = Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed),
                          "--view", "4", *extra], self.work / "server.log", stdin=True)

    def login(self, name):
        return f"{name} [", "logged in"

    def logged_in(self, text, name):
        return f"{name} [" in text and "logged in" in text

    def left(self, text):
        return "lost connection" in text or "left the game" in text

    def stop_with_players(self):
        # (a "stop" with a player online is not clean yet: the process is killed)
        self.proc.p.kill()


class OriginalServer:
    """Mojang's 1.6.4 server, started by `run_reference.py` (always online-mode=false), bound to 127.0.0.1."""

    kind = "original"
    ready = 'Done ('
    stop_reason = "kicked: Server closed"

    def __init__(self, work: Path, port: int, seed: int, build: bool, world_src: Path = None):
        self.work, self.port, self.seed = work, port, seed
        self.world_src = world_src
        self.proc = None
        self.dir = ROOT / "run" / "server-original"

    def files(self):
        return [ROOT / "vendor-private" / "1.6.4" / "server.jar"]

    def start(self):
        self.dir.mkdir(parents=True, exist_ok=True)
        shutil.rmtree(self.dir / "mpcheck", ignore_errors=True)
        if self.world_src is not None:
            shutil.copytree(self.world_src, self.dir / "mpcheck")
        props = {
            "server-ip": "127.0.0.1", "server-port": str(self.port), "online-mode": "false", "level-name": "mpcheck",
            "level-seed": str(self.seed), "view-distance": "4", "spawn-monsters": "false", "spawn-animals": "false",
            "spawn-npcs": "false", "allow-nether": "false", "motd": "multiplayer check", "gamemode": "0", "difficulty": "1",
        }
        if self.world_src is not None:
            props["spawn-protection"] = "0"
            # (with spawn-animals=false the original server drops the animals a chunk holds when it loads it: the checks' cow)
            props["spawn-animals"] = "true"
            # (likewise the original drops the villagers a chunk holds when spawn-npcs is false: the trade checks' villager)
            props["spawn-npcs"] = "true"
        path = self.dir / "server.properties"
        lines = path.read_text().splitlines() if path.exists() else []
        out = [line for line in lines if line.split("=", 1)[0] not in props]
        out += [f"{k}={v}" for k, v in props.items()]
        path.write_text("\n".join(out) + "\n")
        self.proc = Proc([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "run_reference.py"), "server", "--variant", "original",
                          "--nogui", "--port", str(self.port)], self.work / "server.log", cwd=ROOT, stdin=True)

    def logged_in(self, text, name):
        return f"{name}[/127.0.0.1:" in text and "logged in with entity id" in text

    def left(self, text):
        return "left the game" in text

    def stop_with_players(self):
        # the console's "stop": the server kicks everybody with "Server closed" and saves
        self.proc.send("stop")
        end = time.time() + 60
        while time.time() < end and self.proc.p.poll() is None:
            time.sleep(0.2)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original", "lan"), default="rust",
                    help="lan: a Rust client opens a world and publishes it (Open to LAN), others join it: the scenarios of `check_multiplayer_net.py --server lan`")
    ap.add_argument("--vanilla-client", action="store_true", help="(original server) the original client visits too")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--keep", action="store_true", help="keep the world of the server")
    ap.add_argument("--frames", type=int, default=420, help="the screenshot is taken at 1/3 of this many game ticks")
    ap.add_argument("--seed", type=int, default=3)
    a = ap.parse_args()
    if a.server == "lan":
        # (the two-player scenarios live in check_multiplayer_net.py; this is the same run under the name the slice's brief used)
        net = [sys.executable, "-I", str(ROOT / "tools" / "scripts" / "check_multiplayer_net.py"), "--server", "lan", "--seed", str(a.seed)]
        return subprocess.run(net + (["--no-build"] if a.no_build else []), cwd=ROOT).returncode
    exe = ".exe" if os.name == "nt" else ""
    if not a.no_build:
        env = testpar.cargo_env()
        pk = ["-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else [])
        subprocess.run([testpar.cargo_exe(env), "build", "--release", *pk], cwd=ROOT, env=env, check=True)
    client = ROOT / "target" / "release" / f"mc-client{exe}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    work = ROOT / "run" / ("multiplayer-check" if a.server == "rust" else "multiplayer-check-original")
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    for d in ("game", "game-b", "game-c", "game-d", "game-e"):
        (work / d).mkdir(parents=True)
    port = free_port()
    server = (RustServer if a.server == "rust" else OriginalServer)(work, port, a.seed, not a.no_build)
    for f in (client, jar, *server.files()):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    problems = []
    vanilla = None

    def rust_client(name, game, frames, log, *extra, shot=None):
        cmd = [str(client), "--jar", str(jar), "--gameDir", str(work / game), "--username", name, "--no-tips",
               "--connect", f"127.0.0.1:{port}", *extra]
        if shot is not None:
            cmd += ["--screenshot", str(shot), "--frames", str(frames)]
        # agents' test clients: at most 30 frames a second while unfocused (MC_BG_FPS, not vanilla; D205)
        return Proc(cmd, work / log, env={**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1"})

    server.start()
    try:
        if not server.proc.wait_for(server.ready, 600):
            print("the server did not start:\n" + server.proc.text()[-2000:], file=sys.stderr)
            return 1
        shot = work / "client.png"
        # the first player says its line and walks forward for 5 s; a second player then joins and looks at it
        # (with the original client as a visitor the first player has to stay in for the visitor's start-up: about 20 s more)
        c = rust_client(NAME, "game", 3900 if a.vanilla_client else 1500, "client.log", "--say", LINE, "--walk", "100", shot=shot)
        if not server.proc.wait_for(f"<{NAME}> {LINE}", 180):
            problems.append("the first client never said its line")
        time.sleep(9.0)
        vtext = ""
        if a.vanilla_client and a.server == "original":
            # the original client, as a visitor: it logs in and stands at the spawn point (no input, no window focus needed)
            vlog = work / "client-vanilla.log"
            vanilla = Proc([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "run_reference.py"), "client", "--variant", "original",
                            "--username", "McVanilla", "--server", f"127.0.0.1:{port}"], vlog, cwd=ROOT)
            if not server.proc.wait_for("McVanilla joined the game", 240):
                problems.append("the original client never joined")
            time.sleep(5.0)
        peer_shot = work / "client-peer.png"
        peer = rust_client("McOther", "game-b", 300, "client-peer.log", shot=peer_shot)
        try:
            peer.p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            problems.append("the second player did not finish in 300 s")
        peer.stop()
        ptext = peer.text()
        if vanilla is not None:
            vanilla.stop()
            vtext = vanilla.text()
        # the same name as a player who is in: the Rust server refuses the new one, the original kicks the old one
        # ("You logged in from another location"); either way one of the two clients is told why
        k1_shot = work / "client-k1.png"
        k1 = rust_client("McKick", "game-e", 400, "client-k1.log", "--say", "first", shot=k1_shot)
        if not server.proc.wait_for("<McKick> first", 180):
            problems.append("the first McKick never said its line")
        kick_shot = work / "client-kicked.png"
        kicked = rust_client("McKick", "game-c", 200, "client-kicked.log", shot=kick_shot)
        try:
            kicked.p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            problems.append("the second McKick did not finish in 300 s")
        kicked.stop()
        ktext = kicked.text()
        try:
            k1.p.wait(timeout=120)
        except subprocess.TimeoutExpired:
            problems.append("the first McKick did not finish in 120 s")
        k1.stop()
        k1text = k1.text()
        # the chat screen over the world, with a line typed in and the lines said before
        chat_shot = work / "client-chat.png"
        chatc = rust_client("McChat", "game-d", 420, "client-chat.log", "--say", "a line for the history", "--gui", "chat:/me is typing", shot=chat_shot)
        try:
            chatc.p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            problems.append("the chat client did not finish in 300 s")
        chatc.stop()
        try:
            c.p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            problems.append("the first client did not finish in 300 s")
        c.stop()
        ctext = c.text()
        time.sleep(0.5)
        c2text = ""
        lost_shot = work / "client-lost.png"
        if server.proc.p.poll() is not None:
            problems.append(f"the server died (exit code {server.proc.p.returncode})")
        else:
            # a last visit: the server goes away under the client, which shows "Connection Lost" (the Rust server) or the
            # kick of the original server's "stop" ("Server closed")
            c2 = rust_client(NAME + "2", "game", 900, "client2.log", "--say", "bye", shot=lost_shot)
            if not server.proc.wait_for(f"<{NAME}2> bye", 120):
                problems.append("the last client never said its line")
            time.sleep(1.0)
            server.stop_with_players()
            try:
                c2.p.wait(timeout=300)
            except subprocess.TimeoutExpired:
                problems.append("the last client did not finish in 300 s")
            c2.stop()
            c2text = c2.text()
        stext = server.proc.text()

        def need(cond, what):
            print(("ok      " if cond else "FAILED  ") + what)
            if not cond:
                problems.append(what)

        need(server.logged_in(stext, NAME), "server log: the login")
        need(f"<{NAME}> {LINE}" in stext, "server log: the chat line")
        need("logged in:" in ctext, "client log: the login packet")
        need(f"[CHAT] <{NAME}> {LINE}" in ctext, "client log: the chat echo from the server")
        need("summary:" in ctext and "chunks=" in ctext, "client log: the world summary")
        need(server.left(stext), "server log: the client left")
        if a.server == "original":
            # the goodbye of a client that leaves (`Quitting`), which the original server logs as the reason of the lost connection
            need(f"{NAME} lost connection: disconnect.quitting" in stext, "server log: the client's goodbye was read (disconnect.quitting)")
        # a refused or kicked client shows the server's reason
        need("kicked: You logged in from another location" in ktext + k1text, "a McKick client log: the server's reason for the second login")
        if a.server == "original":
            need("kicked: You logged in from another location" in k1text, "the first McKick was kicked by the original server")
            need("logged in:" in ktext, "the second McKick got in")
        need(kick_shot.exists() and kick_shot.stat().st_size > 5000, "screenshot of the disconnected screen")
        need(chat_shot.exists() and chat_shot.stat().st_size > 20000, "screenshot of the chat screen")
        need("<McChat> a line for the history" in stext, "server log: the line of the chat screen's client")
        need(shot.exists() and shot.stat().st_size > 20000, "screenshot saved, and not a plain screen")
        need(server.stop_reason in c2text, f"client 2 log: {server.stop_reason!r} when the server went away")
        need(lost_shot.exists() and lost_shot.stat().st_size > 5000, "screenshot of the disconnected screen after the server stopped")
        m = re.search(r"summary: chunks=(\d+) entities=(\d+) players=(\d+) packets=\d+ player=([-\d.]+),([-\d.]+),([-\d.]+)", ctext)
        need(bool(m), "client log: the summary line")
        spawn = re.search(r"spawned at ([-\d.]+) ([-\d.]+) ([-\d.]+)", ctext)
        need(bool(spawn), "client log: the first position packet")
        if m:
            need(int(m.group(1)) >= 20, f"{m.group(1)} chunks received")
        if m and spawn:
            sx, sz = float(spawn.group(1)), float(spawn.group(3))
            fx, fz = float(m.group(4)), float(m.group(6))
            moved = ((fx - sx) ** 2 + (fz - sz) ** 2) ** 0.5
            need(moved > 2.0, f"the first player walked {moved:.1f} blocks")
            pm = re.search(r"summary: chunks=\d+ entities=\d+ players=(\d+) packets=\d+ player=[-\d.]+,[-\d.]+,[-\d.]+ peers=\[([^\]]*)\]", ptext)
            need(bool(pm) and int(pm.group(1)) >= 1, "the second player sees a player entity")
            if pm:
                seen = re.search(NAME + r"@([-\d.]+),([-\d.]+)", pm.group(2))
                need(bool(seen), f"the second player sees {NAME} ({pm.group(2)})")
                if seen:
                    err = ((float(seen.group(1)) - fx) ** 2 + (float(seen.group(2)) - fz) ** 2) ** 0.5
                    need(err < 1.0, f"the server knew where the first player stood: {err:.2f} blocks from its own position")
                if vanilla is not None:
                    need("McVanilla@" in pm.group(2), f"the Rust client sees the original client standing in the world ({pm.group(2)})")
        if problems:
            print("\n--- client log (tail) ---\n" + ctext[-3000:])
            print("\n--- second player log (tail) ---\n" + ptext[-2000:])
            print("\n--- last client log (tail) ---\n" + c2text[-2000:])
            print("\n--- McKick logs (tail) ---\n" + k1text[-1200:] + "\n---\n" + ktext[-1200:])
            print("\n--- original client log (tail) ---\n" + vtext[-1500:])
            print("\n--- server log (tail) ---\n" + stext[-2500:])
            return 1
        print(f"multiplayer check passed ({a.server} server)")
        return 0
    finally:
        if vanilla is not None:
            vanilla.stop()
        server.proc.stop()
        if not a.keep:
            shutil.rmtree(work / "world", ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
