#!/usr/bin/env python3
"""The enchanting rework (`enchanting-rework=true`, ENCH-4) with a Rust client and the ORIGINAL 1.6.4 client on one `mc_serve`.

    python -I tools/scripts/check_ench_mixed.py [--bindir DIR] [--client EXE] [--seconds 40]

Same set-up as check_mixed_clients.py (both clients open a window; `vendor-private/1.6.4/client.jar` and `tools/jdk` are needed, everything
is on 127.0.0.1, the world is new, every process started is killed in `finally`; the original client only through run_reference.py).

Asserts: the server announces the extension and writes `enchanting-rework.properties`; the original client joins and stays in (it never
sees an `MCRS|Ench` byte: a vanilla client does not register the channel, and an unknown channel is ignored anyway); the Rust client joins,
registers the channel and logs the Config it was sent; both stay in while the server runs, see each other's chat, and neither is kicked or
crashed; the server logs no panic. The table itself (lapis slot, costs, refusals, a vanilla client paying inventory lapis, both flavours on
one server) is `crates/mc-server/tests/ench_table_net.rs`: no real client can be told to click an enchanting button from here.
"""
import argparse
import os
import re
import shutil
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
    ap.add_argument("--seconds", type=int, default=40)
    ap.add_argument("--work", default=str(ROOT / "run" / "ench-mixed"), help="where the worlds and logs go")
    a = ap.parse_args()
    bindir = Path(a.bindir)
    client = Path(a.client) if a.client else bindir / f"mc-client{EXE}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    for f in (bindir / f"mc_serve{EXE}", client, jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    work = Path(a.work)
    shutil.rmtree(work, ignore_errors=True)
    for d in ("world", "rust"):
        (work / d).mkdir(parents=True)
    (work / "server.properties").write_text("online-mode=false\nenchanting-rework=true\n", encoding="utf-8")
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
        check("enchanting-rework=true: an extension" in server.text(), "the server announces the extension")
        check((work / "enchanting-rework.properties").exists(), "the parameter file was written next to server.properties")
        env = {**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1"}
        vanilla = Proc([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "run_reference.py"), "client", "--variant", "original", "--username", VANILLA,
                        "--server", f"127.0.0.1:{port}"], work / "client-vanilla.log", cwd=ROOT)
        procs.append(vanilla)
        check(server.wait_for(f"{VANILLA} [", 300), "the original client joined")
        time.sleep(5)
        rust = Proc([str(client), "--jar", str(jar), "--gameDir", str(work / "rust"), "--username", RUST, "--no-tips", "--connect", f"127.0.0.1:{port}",
                     "--say", "hello from the rust client", "--screenshot", str(work / "rust.png"), "--frames", str((a.seconds + 40) * 60)],
                    work / "client-rust.log", env=env)
        procs.append(rust)
        check(server.wait_for(f"<{RUST}> hello from the rust client", 240), "the Rust client joined and spoke")
        time.sleep(a.seconds)
        server.send("say a line for both")
        time.sleep(4)
        text = server.text()
        rtext, vtext = rust.text(), vanilla.text()
        check("MCRS|Ench: the server's rework Config" in rtext, "the Rust client registered the channel and was sent the Config")
        check(server.p.poll() is None, "the server is still running")
        check(f"{VANILLA} [" in text and f"{VANILLA} left the game" not in text, "the original client is still in")
        check(f"{RUST} [" in text and f"{RUST} left the game" not in text, "the Rust client is still in")
        check(f"<{RUST}> hello from the rust client" in vtext, "the original client saw the Rust player's chat")
        check("a line for both" in vtext and "a line for both" in rtext, "both clients saw the server's say line")
        check(vanilla.p.poll() is None and "Game crashed" not in vtext, "the original client did not exit or crash")
        check(not BAD.search(text), "no panic in the server log: " + (BAD.search(text) or [""])[0])
        server.send("stop")
        try:
            server.p.wait(timeout=90)
        except Exception:  # noqa: BLE001
            problems.append("stop did not end the server in 90 s")
        check(server.p.returncode == 0, f"stop exits 0 (code {server.p.returncode})")
    finally:
        for p in procs:
            try:
                p.stop()
            except Exception:  # noqa: BLE001
                pass
    print(("ENCH MIXED OK" if not problems else "ENCH MIXED FAILED: " + "; ".join(problems)), flush=True)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
