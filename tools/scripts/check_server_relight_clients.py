#!/usr/bin/env python3
"""The original 1.6.4 client (and the Rust client) against `mc_serve` with the extension `server-relight` on and off (P7-14, SRL-4).

    python -I tools/scripts/check_server_relight_clients.py --bindir DIR --analyzer EXE [--client EXE] [--no-rust] [--seconds 40]

`--bindir` holds `mc_serve`, `--analyzer` is the `light_dump_check` example of mc-core, `--client` the Rust `mc-client` (default
`<bindir>/mc-client`; `--no-rust` leaves it out). Everything is on 127.0.0.1 in a new world (seed 3, view 6); every process started is
killed in `finally`. The original client runs ONLY through bgproc.py (a hidden desktop: it never takes the focus or the cursor), the
Rust client with MC_NO_FOCUS=1.

One run per mode (off = the default, on = `server-relight=true`): the client joins, the console puts it in creative mode and teleports it
eight times 48 blocks east (a flight over new terrain), then it stands still for `--seconds` (the corrector and the resend settle). Then
`tools/clientprobe/RelightDump.java` (the named client with a dumper thread, the same game code as the original) writes the blocks, both
light layers and the height maps of the 7 x 7 chunks around it, and `light_dump_check` compares the light it holds with the light computed
from scratch from the blocks and heights it holds, over the chunks with a complete 3 x 3.

Asserts: the client joins, stays in and logs no exception; the server logs no panic and stops with exit code 0; the Rust client (on) ends
normally; ON has 0 wrong cells in the client's world and OFF has some (vanilla's stale light, the premise).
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
import bgproc  # noqa: E402
import run_reference  # noqa: E402
import setup_reference as s  # noqa: E402
from check_multiplayer import Proc, free_port  # noqa: E402

EXE = ".exe" if os.name == "nt" else ""
VANILLA, RUST = "VanillaPl", "RustPl"
BAD = re.compile(r"panicked|Failed to handle packet|not ported|Internal server error", re.I)
# (the skin lookup of the offline client throws UnknownHostException: skins.minecraft.net, harmless)
CLIENT_BAD = re.compile(r"Exception(?!.*skins\.minecraft\.net)|Game crashed|Disconnected|lost connection", re.I)
STEPS, STEP_SECONDS = 8, 5


def compile_probe(work: Path) -> Path:
    classes = work / "classes"
    classes.mkdir(parents=True, exist_ok=True)
    javac = str(s.JDK8 / "bin" / ("javac.exe" if os.name == "nt" else "javac"))
    src = ROOT / "tools" / "clientprobe" / "RelightDump.java"
    subprocess.run([javac, "-nowarn", "-cp", run_reference.classpath("client", "named"), "-d", str(classes), str(src)], check=True)
    return classes


def run_mode(a, on: bool, work: Path, classes: Path, problems: list):
    name = "on" if on else "off"
    mdir = work / name
    shutil.rmtree(mdir, ignore_errors=True)
    for d in ("world", "files", "vanilla", "rust", "dumps"):
        (mdir / d).mkdir(parents=True)
    (mdir / "files" / "server.properties").write_text("online-mode=false\n" + ("server-relight=true\n" if on else ""))
    port = free_port()
    procs = []
    tag = f"[{name}] "

    def check(ok, what):
        print(("ok   " if ok else "FAIL ") + tag + what, flush=True)
        if not ok:
            problems.append(tag + what)

    try:
        server = Proc([str(Path(a.bindir) / f"mc_serve{EXE}"), "--world", str(mdir / "world"), "--port", str(port), "--seed", "3", "--view", "6",
                       "--files", str(mdir / "files"), "--op", VANILLA, "--op", RUST], mdir / "server.log", stdin=True, cwd=mdir,
                      env={**os.environ, "MC_TICKSTAT": "20"})
        procs.append(server)
        if not server.wait_for("Listening on", 600):
            check(False, "the server started:\n" + server.text()[-2000:])
            return None
        check(("server-relight=true" in server.text()) == on, f"the server says whether the extension is on ({'on' if on else 'off'})")
        # the original client's game code (named jar) with the dump thread; hidden desktop, no focus, no cursor
        # (--original: the obfuscated original jar itself, which cannot be dumped: join, flight and no-break checks only)
        if a.original:
            cp, main_args = run_reference.classpath("client", "original"), ["net.minecraft.client.main.Main"]
        else:
            cp, main_args = os.pathsep.join([str(classes), run_reference.classpath("client", "named")]), ["RelightDump", str(mdir / "dumps")]
        cmd = [run_reference.java_exe(), "-Xmx1G", f"-Djava.library.path={s.NATIVES}", "-cp", cp, *main_args, "--username", VANILLA, "--session", "-", "--version", "1.6.4", "--gameDir", str(mdir / "vanilla"),
               "--assetsDir", str(s.ASSETS / "virtual" / "legacy"), "--server", "127.0.0.1", "--port", str(port)]
        vlog = (mdir / "client-vanilla.log").open("w")
        vanilla = bgproc.popen_background(cmd, cwd=mdir / "vanilla", stdout=vlog, stderr=subprocess.STDOUT)
        procs.append(vanilla)
        check(server.wait_for(f"{VANILLA} [", 300), "the original client joined")
        rust = None
        if on and not a.no_rust:
            env = {**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1"}
            total = STEPS * STEP_SECONDS + a.seconds + 40
            rust = Proc([str(a.client), "--jar", str(ROOT / "vendor-private" / "1.6.4" / "client.jar"), "--gameDir", str(mdir / "rust"), "--username", RUST,
                         "--no-tips", "--connect", f"127.0.0.1:{port}", "--screenshot", str(mdir / "rust.png"), "--frames", str(total * 30)],
                        mdir / "client-rust.log", env=env)
            procs.append(rust)
            check(server.wait_for(f"{RUST} [", 240), "the Rust client joined")
        who = [VANILLA] + ([RUST] if rust else [])
        time.sleep(8)
        for p in who:
            server.send(f"gamemode 1 {p}")
        # a flight over new terrain: 48 blocks east, eight times
        for i in range(1, STEPS + 1):
            for p in who:
                server.send(f"tp {p} {48 * i} 140 0")
            time.sleep(STEP_SECONDS)
        time.sleep(a.seconds)
        dump = mdir / "dumps" / "dump-0.bin.gz"
        if not a.original:
            (mdir / "dumps" / "dump-0.req").write_text("3")
            end = time.time() + 120
            while time.time() < end and not dump.exists():
                time.sleep(0.5)
            check(dump.exists(), "the client dumped its world")
        text = server.text()
        check(server.p.poll() is None, "the server is still running")
        check(f"{VANILLA} left the game" not in text and vanilla.poll() is None, "the original client is still in")
        vtext = (mdir / "client-vanilla.log").read_text(errors="replace")
        check(not CLIENT_BAD.search(vtext), "no exception in the original client's log: " + (CLIENT_BAD.search(vtext) or [""])[0])
        check(not BAD.search(text), "no panic in the server log: " + (BAD.search(text) or [""])[0])
        ticks = [l for l in text.splitlines() if l.startswith("[tickstat]")]
        if ticks:
            print("   " + ticks[-1], flush=True)
        if rust:
            try:
                rust.p.wait(timeout=240)
            except subprocess.TimeoutExpired:
                problems.append(tag + "the Rust client did not end by itself")
            rtext = rust.text()
            check(rust.p.returncode == 0, f"the Rust client ended normally (code {rust.p.returncode})")
            check("panicked" not in rtext, "no panic in the Rust client's log")
        server.send("stop")
        try:
            server.p.wait(timeout=90)
        except subprocess.TimeoutExpired:
            problems.append(tag + "stop did not end the server in 90 s")
        check(server.p.returncode == 0, f"stop exits 0 (code {server.p.returncode})")
        return dump if dump.exists() else None
    finally:
        for p in procs:
            try:
                if isinstance(p, Proc):
                    p.stop()
                else:
                    p.kill()
            except Exception:  # noqa: BLE001
                pass


def analyse(a, dump: Path) -> int:
    r = subprocess.run([a.analyzer, str(dump)], capture_output=True, text=True)
    print(r.stdout.strip(), r.stderr.strip()[-500:], flush=True)
    m = re.search(r"compared (\d+) wrong (\d+)", r.stdout)
    return (int(m.group(1)), int(m.group(2))) if m else (0, -1)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bindir", default=str(ROOT / "target" / "release"))
    ap.add_argument("--analyzer", required=True)
    ap.add_argument("--client")
    ap.add_argument("--no-rust", action="store_true")
    ap.add_argument("--seconds", type=int, default=40, help="how long the player stands still before the dump")
    ap.add_argument("--work", default=str(ROOT / "run" / "server-relight-clients"))
    ap.add_argument("--modes", default="off,on")
    ap.add_argument("--original", action="store_true", help="run the original (obfuscated) client jar itself, without the dump")
    a = ap.parse_args()
    a.client = Path(a.client) if a.client else Path(a.bindir) / f"mc-client{EXE}"
    work = Path(a.work)
    work.mkdir(parents=True, exist_ok=True)
    classes = compile_probe(work)
    problems, wrong = [], {}
    for mode in a.modes.split(","):
        dump = run_mode(a, mode == "on", work, classes, problems)
        if a.original:
            continue
        if dump is None:
            problems.append(f"[{mode}] no dump")
            continue
        wrong[mode] = analyse(a, dump)
    if "on" in wrong:
        ok = wrong["on"][0] > 0 and wrong["on"][1] == 0
        print(("ok   " if ok else "FAIL ") + f"ON: the original client holds {wrong['on'][1]} wrong cells in {wrong['on'][0]} chunks")
        if not ok:
            problems.append(f"ON wrong cells {wrong['on']}")
    if "off" in wrong:
        ok = wrong["off"][1] > 0
        print(("ok   " if ok else "FAIL ") + f"OFF: the original client holds {wrong['off'][1]} wrong cells in {wrong['off'][0]} chunks (vanilla's stale light)")
        if not ok:
            problems.append(f"OFF wrong cells {wrong['off']}")
    print(("SRL4 CLIENTS OK" if not problems else "SRL4 CLIENTS FAILED: " + "; ".join(problems)), flush=True)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
