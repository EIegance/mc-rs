"""Multiplayer check (D179): the Rust client joins our Rust server over loopback, stands in the world, sends one chat line,
saves a screenshot and exits. Asserts what the server logged (the login, the chat line) and what the client logged (the
login, the chunks, the chat echo). No Mojang server and no session server is involved: offline accounts only.

Run: python -I tools/scripts/check_multiplayer.py [--no-build] [--keep] [--frames N] [--seed N]
Output: run/multiplayer-check/{server.log, client.log, client.png}. Needs vendor-private/1.6.4/client.jar and a window system
(the client opens a window, as tools/scripts/screens.py does).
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

    def __init__(self, cmd, log: Path, cwd=None, stdin=False):
        self.log = log.open("w", encoding="utf-8", errors="replace")
        self.lines = []
        self.p = subprocess.Popen(cmd, cwd=cwd, stdin=subprocess.PIPE if stdin else None, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT, text=True, errors="replace")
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
        if self.p.poll() is None:
            self.p.kill()
        self.t.join(timeout=5)
        self.log.close()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--keep", action="store_true", help="keep the world of the server")
    ap.add_argument("--frames", type=int, default=420, help="the screenshot is taken at 1/3 of this many game ticks")
    ap.add_argument("--seed", type=int, default=3)
    a = ap.parse_args()
    exe = ".exe" if os.name == "nt" else ""
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "mc-server", "-p", "client"], cwd=ROOT, env=env, check=True)
    serve = ROOT / "target" / "release" / f"mc_serve{exe}"
    client = ROOT / "target" / "release" / f"mc-client{exe}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    for f in (serve, client, jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    work = ROOT / "run" / "multiplayer-check"
    shutil.rmtree(work, ignore_errors=True)
    (work / "world").mkdir(parents=True)
    (work / "game").mkdir(parents=True)
    for d in ("game-b", "game-c", "game-d"):
        (work / d).mkdir(parents=True)
    port = free_port()
    problems = []

    server = Proc([str(serve), "--world", str(work / "world"), "--port", str(port), "--seed", str(a.seed), "--view", "4"],
                  work / "server.log", stdin=True)
    try:
        if not server.wait_for("Listening on", 600):
            print("the server did not start:\n" + server.text()[-2000:], file=sys.stderr)
            return 1
        shot = work / "client.png"
        cmd = [str(client), "--jar", str(jar), "--gameDir", str(work / "game"), "--username", NAME, "--no-tips",
               "--connect", f"127.0.0.1:{port}", "--say", LINE, "--walk", "100", "--screenshot", str(shot), "--frames", "1500"]
        c = Proc(cmd, work / "client.log")
        # the first player says its line and walks forward for 5 s; a second player then joins and looks at it
        if not server.wait_for(f"<{NAME}> {LINE}", 180):
            problems.append("the first client never said its line")
        time.sleep(9.0)
        peer_shot = work / "client-peer.png"
        peer = Proc([str(client), "--jar", str(jar), "--gameDir", str(work / "game-b"), "--username", "McOther", "--no-tips",
                     "--connect", f"127.0.0.1:{port}", "--screenshot", str(peer_shot), "--frames", "300"], work / "client-peer.log")
        try:
            peer.p.wait(timeout=300)
        except subprocess.TimeoutExpired:
            problems.append("the second player did not finish in 300 s")
        peer.stop()
        ptext = peer.text()
        # the same name as the first player: the server refuses it, and the client shows why (a kick while logging in)
        kick_shot = work / "client-kicked.png"
        kicked = Proc([str(client), "--jar", str(jar), "--gameDir", str(work / "game-c"), "--username", NAME, "--no-tips",
                       "--connect", f"127.0.0.1:{port}", "--screenshot", str(kick_shot), "--frames", "200"], work / "client-kicked.log")
        try:
            kicked.p.wait(timeout=120)
        except subprocess.TimeoutExpired:
            problems.append("the refused client did not finish in 120 s")
        kicked.stop()
        ktext = kicked.text()
        # the chat screen over the world, with a line typed in and the lines said before
        chat_shot = work / "client-chat.png"
        chatc = Proc([str(client), "--jar", str(jar), "--gameDir", str(work / "game-d"), "--username", "McChat", "--no-tips",
                      "--connect", f"127.0.0.1:{port}", "--say", "a line for the history", "--gui", "chat:/me is typing",
                      "--screenshot", str(chat_shot), "--frames", "420"], work / "client-chat.log")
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
        if server.p.poll() is not None:
            problems.append(f"the server died (exit code {server.p.returncode})")
        else:
            # a last visit: the server goes away under the client, which shows "Connection Lost"
            cmd2 = [str(client), "--jar", str(jar), "--gameDir", str(work / "game"), "--username", NAME + "2", "--no-tips",
                    "--connect", f"127.0.0.1:{port}", "--say", "bye", "--screenshot", str(lost_shot), "--frames", "900"]
            c2 = Proc(cmd2, work / "client2.log")
            if not server.wait_for(f"<{NAME}2> bye", 120):
                problems.append("the last client never said its line")
            time.sleep(1.0)
            # (a "stop" with a player online is not clean yet, see the report)
            server.p.kill()
            try:
                c2.p.wait(timeout=300)
            except subprocess.TimeoutExpired:
                problems.append("the last client did not finish in 300 s")
            c2.stop()
            c2text = c2.text()
        stext = server.text()

        def need(cond, what):
            print(("ok      " if cond else "FAILED  ") + what)
            if not cond:
                problems.append(what)

        need(f"{NAME} [" in stext and "logged in" in stext, "server log: the login")
        need(f"<{NAME}> {LINE}" in stext, "server log: the chat line")
        need("logged in:" in ctext, "client log: the login packet")
        need(f"[CHAT] <{NAME}> {LINE}" in ctext, "client log: the chat echo from the server")
        need("summary:" in ctext and "chunks=" in ctext, "client log: the world summary")
        need("lost connection" in stext or "left the game" in stext, "server log: the client left")
        need("kicked: You logged in from another location" in ktext, "refused client log: the server's reason")
        need(kick_shot.exists() and kick_shot.stat().st_size > 5000, "screenshot of the disconnected screen")
        need(chat_shot.exists() and chat_shot.stat().st_size > 20000, "screenshot of the chat screen")
        need("<McChat> a line for the history" in stext, "server log: the line of the chat screen's client")
        need(shot.exists() and shot.stat().st_size > 20000, "screenshot saved, and not a plain screen")
        need("lost: disconnect." in c2text, "client 2 log: the connection lost when the server went away")
        need(lost_shot.exists() and lost_shot.stat().st_size > 5000, "screenshot of the connection lost screen")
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
        if problems:
            print("\n--- client log (tail) ---\n" + ctext[-3000:])
            print("\n--- second player log (tail) ---\n" + ptext[-2000:])
            print("\n--- last client log (tail) ---\n" + c2text[-2000:])
            print("\n--- refused client log (tail) ---\n" + ktext[-1500:])
            print("\n--- server log (tail) ---\n" + stext[-2000:])
            return 1
        print("multiplayer check passed")
        return 0
    finally:
        server.stop()
        if not a.keep:
            shutil.rmtree(work / "world", ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
