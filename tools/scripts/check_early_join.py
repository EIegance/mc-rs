#!/usr/bin/env python3
"""The Rust client joins a server as early as a player can (P7-1, 2026-10-21): the server list is the first screen, the join is the first
step (0 .. a few dozen frames after the window opened), once per wait, with each renderer given. Also checks the crash report.

    python -I tools/scripts/check_early_join.py [--bindir DIR] [--client EXE] [--renderers gl,vulkan] [--waits 0,2,9,40] [--double]

Needs a window system. `--bindir` holds `mc_serve` (default `target/release`), `--client` the Rust `mc-client` (default `<bindir>/mc-client`;
a `vulkan` renderer needs a client built with that feature). Everything is on 127.0.0.1 and every process started is killed in `finally`.

Per run (fresh game folder with a `servers.dat` of one entry, the launcher's flags: stats folder, ctrl sprint, occlusion culling, graphics file):
`MC_MENU_DO=wait:N|screen:join` selects the listed server and presses Join Server (`--double`: `join2`, a double click that also pressed the
button: two connections at once). Asserts: the client logs `spawned at` (it joined), prints no panic, writes no crash report and is still
alive when it is stopped. Last, `MC_MENU_DO=panic` must end the client with a `crash-reports/crash-DATE-client.txt` that names the panic.
"""
import argparse
import os
import shutil
import struct
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
from check_multiplayer import Proc, free_port  # noqa: E402

EXE = ".exe" if os.name == "nt" else ""
BAD = ("panicked", "Game crashed", "Failed to handle packet", "not ported")


def utf(x: str) -> bytes:
    b = x.encode()
    return struct.pack(">H", len(b)) + b


def servers_dat(address: str) -> bytes:
    """`servers.dat`: uncompressed NBT, a list of one compound with `name` and `ip`."""
    entry = b"\x08" + utf("name") + utf("Local") + b"\x08" + utf("ip") + utf(address) + b"\x00"
    return b"\x0a" + utf("") + b"\x09" + utf("servers") + b"\x0a" + struct.pack(">i", 1) + entry + b"\x00"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bindir", default=str(ROOT / "target" / "release"))
    ap.add_argument("--client")
    ap.add_argument("--renderers", default="gl,vulkan")
    ap.add_argument("--waits", default="0,2,9,40")
    ap.add_argument("--double", action="store_true")
    ap.add_argument("--work", default=str(ROOT / "run" / "early-join"))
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
    (work / "world").mkdir(parents=True)
    problems, procs = [], []

    def check(ok, what):
        print(("ok   " if ok else "FAIL ") + what, flush=True)
        if not ok:
            problems.append(what)

    def start_client(tag: str, port: int, renderer: str, menu: str) -> Proc:
        gd = work / tag
        shutil.rmtree(gd, ignore_errors=True)
        gd.mkdir(parents=True)
        (gd / "servers.dat").write_bytes(servers_dat(f"127.0.0.1:{port}"))
        gfx = gd / "rust-graphics.txt"
        gfx.write_text(f"renderer={renderer}\nrender_distance=12\nparticle_culling=on\nframe_limiter=smooth\n")
        env = {**os.environ, "RUST_BACKTRACE": "1", "MC_MENU_DO": menu, "MC_BG_FPS": "0", "MC_STATS_PER_WORLD": "1", "MC_NO_FOCUS": "1"}
        return Proc([str(client), "--jar", str(jar), "--gameDir", str(gd), "--username", "Early", "--ctrl-sprint", "--occlusion-culling", "on",
                     "--stats-dir", str(gd / "stats"), "--stats-per-world", "on", "--graphics", str(gfx), "--open", "multiplayer"],
                    work / f"{tag}.log", cwd=gd, env=env)

    try:
        port = free_port()
        server = Proc([str(bindir / f"mc_serve{EXE}"), "--world", str(work / "world"), "--port", str(port), "--seed", "3", "--view", "10",
                       "--files", str(work)], work / "server.log", stdin=True, cwd=work)
        procs.append(server)
        if not server.wait_for("Listening on", 600):
            print("the server did not start:\n" + server.text()[-2000:], file=sys.stderr)
            return 1
        step = "join2" if a.double else "join"
        for renderer in a.renderers.split(","):
            for wait in a.waits.split(","):
                tag = f"{renderer}-{wait}"
                c = start_client(tag, port, renderer, f"wait:{wait}|screen:{step}")
                procs.append(c)
                joined = c.wait_for("[client] spawned at", 90)
                time.sleep(2)  # (a crash right after the join is as bad as one before it)
                text = c.text()
                check(joined, f"{tag}: the client joined")
                check(c.p.poll() is None, f"{tag}: the client is still running (code {c.p.poll()})")
                check(not any(b in text for b in BAD) and not (work / tag / "crash-reports").exists(), f"{tag}: no panic, no crash report")
                c.stop()
        # the crash report: a panic of the main thread ends the client with a report that names it
        c = start_client("panic", port, "gl", "panic")
        procs.append(c)
        try:
            c.p.wait(timeout=60)
        except Exception:  # noqa: BLE001
            pass
        reports = list((work / "panic" / "crash-reports").glob("crash-*-client.txt"))
        check(c.p.poll() is not None and c.p.returncode != 0, f"panic: the client ended (code {c.p.returncode})")
        check(len(reports) == 1 and "MC_MENU_DO panic step" in reports[0].read_text(errors="replace"), "panic: crash-reports/crash-DATE-client.txt names the panic")
        server.send("stop")
        try:
            server.p.wait(timeout=60)
        except Exception:  # noqa: BLE001
            problems.append("stop did not end the server in 60 s")
    finally:
        for p in procs:
            try:
                p.stop()
            except Exception:  # noqa: BLE001
                pass
    print(("EARLY JOIN OK" if not problems else "EARLY JOIN FAILED: " + "; ".join(problems)), flush=True)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
