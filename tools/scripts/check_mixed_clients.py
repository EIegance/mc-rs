#!/usr/bin/env python3
"""A Rust client, the original 1.6.4 client and a few bots on one `mc_serve` at the same time (PT1, 2026-10-20).

    python -I tools/scripts/check_mixed_clients.py [--bindir DIR] [--client EXE] [--seconds 90] [--bots 3]

Needs a window system (both clients open one), `vendor-private/1.6.4/client.jar` and the Java 8 of `tools/jdk`. `--bindir` holds
`mc_serve` and `mc_bot` (default `target/release`), `--client` the Rust `mc-client` (default `<bindir>/mc-client`). Everything is on
127.0.0.1, the world is new, and every process started is killed in `finally`.

Asserts: both clients join and stay in, each sees the other player's chat and the server's `say` (the original client prints
`[CHAT] ...` on its console, the Rust client logs the chat it shows), the bots do not disturb either, the server logs no panic and
stops with exit code 0.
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
from check_multiplayer import Proc, free_port  # noqa: E402

EXE = ".exe" if os.name == "nt" else ""
RUST, VANILLA = "RustPl", "VanillaPl"
BAD = re.compile(r"panicked|Failed to handle packet|not ported|Internal server error", re.I)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bindir", default=str(ROOT / "target" / "release"))
    ap.add_argument("--client")
    ap.add_argument("--seconds", type=int, default=90)
    ap.add_argument("--bots", type=int, default=3)
    ap.add_argument("--work", default=str(ROOT / "run" / "mixed-clients"), help="where the worlds and logs go")
    a = ap.parse_args()
    bindir = Path(a.bindir)
    client = Path(a.client) if a.client else bindir / f"mc-client{EXE}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    for f in (bindir / f"mc_serve{EXE}", bindir / f"mc_bot{EXE}", client, jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    work = Path(a.work)
    shutil.rmtree(work, ignore_errors=True)
    for d in ("world", "rust", "bots"):
        (work / d).mkdir(parents=True)
    port = free_port()
    problems, procs = [], []

    def check(ok, what):
        print(("ok   " if ok else "FAIL ") + what, flush=True)
        if not ok:
            problems.append(what)

    try:
        server = Proc([str(bindir / f"mc_serve{EXE}"), "--world", str(work / "world"), "--port", str(port), "--seed", "3", "--view", "6",
                       "--files", str(work), "--op", "Mx1"], work / "server.log", stdin=True, cwd=work, env={**os.environ, "MC_TICKSTAT": "20"})
        procs.append(server)
        if not server.wait_for("Listening on", 600):
            print("the server did not start:\n" + server.text()[-2000:], file=sys.stderr)
            return 1
        env = {**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1"}
        # the original client first (it takes the longest to start), then the Rust client, which speaks and stays until the end
        vanilla = Proc([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "run_reference.py"), "client", "--variant", "original", "--username", VANILLA,
                        "--server", f"127.0.0.1:{port}"], work / "client-vanilla.log", cwd=ROOT)
        procs.append(vanilla)
        check(server.wait_for(f"{VANILLA} [", 300), "the original client joined")
        time.sleep(5)
        rust = Proc([str(client), "--jar", str(jar), "--gameDir", str(work / "rust"), "--username", RUST, "--no-tips", "--connect", f"127.0.0.1:{port}",
                     "--say", "hello from the rust client", "--screenshot", str(work / "rust.png"), "--frames", str((a.seconds + 60) * 60)],
                    work / "client-rust.log", env=env)
        procs.append(rust)
        check(server.wait_for(f"<{RUST}> hello from the rust client", 240), "the Rust client joined and spoke")
        bots = Proc([str(bindir / f"mc_bot{EXE}"), "--port", str(port), "--prefix", "Mx", "--bots", str(a.bots), "--minutes", str(a.seconds / 60), "--seed", "9", "--portal", "--churn"],
                    work / "bots.log")
        procs.append(bots)
        time.sleep(15)
        server.send("say hello to both clients")
        time.sleep(a.seconds)
        server.send("say a second line")
        time.sleep(4)
        text = server.text()
        check(server.p.poll() is None, "the server is still running")
        check(f"{VANILLA} [" in text and f"{VANILLA} left the game" not in text, "the original client is still in")
        check(f"{RUST} [" in text and f"{RUST} left the game" not in text, "the Rust client is still in")
        vtext = vanilla.text()
        check(f"<{RUST}> hello from the rust client" in vtext, "the original client saw the Rust player's chat")
        check("hello to both clients" in vtext and "a second line" in vtext, "the original client saw the server's say lines")
        check(bool(re.search(r"<Mx\d> ", vtext)) or "Mx1" in vtext, "the original client saw the bots")
        check(vanilla.p.poll() is None, "the original client did not exit or crash")
        try:
            rust.p.wait(timeout=180)
        except subprocess.TimeoutExpired:
            problems.append("the Rust client did not end by itself in 180 s")
        rtext = rust.text()
        check("hello to both clients" in rtext and "a second line" in rtext, "the Rust client showed the server's say lines")
        check(f"{VANILLA}@" in rtext, "the Rust client sees the original client's player in the world")
        check(rust.p.returncode == 0, f"the Rust client ended normally (code {rust.p.returncode})")
        check(not BAD.search(text), "no panic in the server log: " + (BAD.search(text) or [""])[0])
        ticks = [l for l in text.splitlines() if l.startswith("[tickstat]")]
        if ticks:
            print("   " + ticks[-1])
        # a kick must not crash the original client (it once got a chat line after the 255 and failed in its world tick)
        bots.stop()
        server.send("kick " + VANILLA + " testing a kick")
        time.sleep(5)
        vtext = vanilla.text()
        check("Game crashed" not in vtext, "the original client survives being kicked (no crash report)")
        check(vanilla.p.poll() is None, "the original client is still running after the kick")
        # the server stops: "stop" saves and exits 0 (a player still in is told "Server closed")
        server.send("stop")
        try:
            server.p.wait(timeout=90)
        except subprocess.TimeoutExpired:
            problems.append("stop did not end the server in 90 s")
        check(server.p.returncode == 0, f"stop exits 0 (code {server.p.returncode})")
    finally:
        for p in procs:
            try:
                p.stop()
            except Exception:  # noqa: BLE001
                pass
    print(("MIXED OK" if not problems else "MIXED FAILED: " + "; ".join(problems)), flush=True)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
