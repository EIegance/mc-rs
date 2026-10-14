"""Scripted sandbox checks of D210 (the play-test fixes): the real right click and the sandbox's body.

    python -I tools/scripts/check_d210.py [place] [throw] [watch] [remote]      all four by default; needs the release client
                                                                            and server: cargo build --release -p client -p mc-server

- place:  twelve end portal frames built with the right click, the camera turned for each side (the facing follows the yaw), the eyes of
          ender put in (nine portal blocks), tripwire hooks on the faces of stone pillars (`MC_SANDBOX_PLAY=d210:place`)
- throw:  a snowball, an experience bottle and a splash potion thrown looking east; the flight is compared with the vanilla formulas
          (`MC_SANDBOX_PLAY=d210:throw`)
- watch:  the survival body waits in a nether portal (80 ticks, no damage), arrives in the Nether, which then fills with its monsters
          (`MC_SANDBOX_VEHICLES=portal MC_SANDBOX_PORTAL_SURVIVAL=1 MC_SANDBOX_PLAY=d210:watch`)

- remote: the same placements and a throw by the packets: `mc_serve` on loopback (a new world, no spawn protection), a client joined to it
          (`MC_SANDBOX_PLAY=d210:remote`), the items given on the server's console once the client says it stands in the world

Each runs on a fresh world (`--open new:42`) of its own folder under run/d210-check with a time limit; the client is killed on a
timeout. Prints the `[d210]` lines and `D210 OK` / `D210 FAILED`.
"""
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import setup_reference as s  # noqa: E402

RUNS = {
    "place": ({"MC_SANDBOX_PLAY": "d210:place"}, 300),
    "throw": ({"MC_SANDBOX_PLAY": "d210:throw"}, 300),
    "watch": ({"MC_SANDBOX_VEHICLES": "portal", "MC_SANDBOX_PORTAL_SURVIVAL": "1", "MC_SANDBOX_PLAY": "d210:watch", "MC_D210_EXIT": "1100"}, 600),
}


def _txt(b):
    return b.decode(errors="replace") if isinstance(b, bytes) else (b or "")


def run(name):
    env_extra, timeout = RUNS[name]
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    if not exe.exists():
        print(f"missing {exe}: cargo build --release -p client")
        return False
    game = s.ROOT / "run" / "d210-check" / name
    shutil.rmtree(game, ignore_errors=True)
    game.mkdir(parents=True)
    # (a window that is not focused would pause the game)
    (game / "options.txt").write_text("pauseOnLostFocus:false\n")
    env = dict(os.environ, MC_BG_FPS="30", MC_NO_FOCUS="1", **env_extra)
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--open", "new:42", "--no-tips"]
    p = subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    try:
        # (the script ends the run itself with `process::exit`; the limit is for a stuck client)
        out, _ = p.communicate(timeout=timeout)
        text = _txt(out)
        code = p.returncode
    except subprocess.TimeoutExpired:
        p.kill()
        out, _ = p.communicate()
        text = _txt(out)
        code = None
    finally:
        if p.poll() is None:
            p.kill()
    lines = [l for l in text.splitlines() if l.startswith("[d210]") or l.startswith("[travel]") or "Not ported" in l or "panicked" in l]
    (game / "check.log").write_text("\n".join(lines), encoding="utf-8")
    # (the watch run prints a line per 20 ticks: show the first of each change and the verdict)
    shown = [l for l in lines if not (l.startswith("[d210] age") and name == "watch")] if name != "watch" else [l for l in lines if l.startswith("[d210]") and not l.startswith("[d210] age")]
    print("\n".join(shown))
    if name == "watch":
        ages = [l for l in lines if l.startswith("[d210] age")]
        print("\n".join(ages[:: max(1, len(ages) // 14)]))
    ok = any("result PASS" in l for l in lines) and not any("FAIL" in l for l in lines)
    print(f"-- {name}: {'ok' if ok else 'FAILED'} (exit {code})")
    return ok


def run_remote():
    import check_multiplayer as cm

    exe_s = ".exe" if os.name == "nt" else ""
    server_exe = s.ROOT / "target" / "release" / f"mc_serve{exe_s}"
    client_exe = s.ROOT / "target" / "release" / f"mc-client{exe_s}"
    for f in (server_exe, client_exe):
        if not f.exists():
            print(f"missing {f}: cargo build --release -p client -p mc-server")
            return False
    work = s.ROOT / "run" / "d210-check" / "remote"
    shutil.rmtree(work, ignore_errors=True)
    (work / "game").mkdir(parents=True)
    (work / "game" / "options.txt").write_text("pauseOnLostFocus:false\n")
    (work / "world").mkdir()
    port = cm.free_port()
    name = "McD210"
    server = cm.Proc([str(server_exe), "--world", str(work / "world"), "--port", str(port), "--seed", "3", "--view", "4", "--spawn-protection", "0"], work / "server.log", stdin=True)
    client = None
    ok = False
    try:
        if not server.wait_for("Listening on", 600):
            print("the server did not start:\n" + server.text()[-1500:])
            return False
        env = dict(os.environ, MC_BG_FPS="30", MC_NO_FOCUS="1", MC_SANDBOX_PLAY="d210:remote")
        cmd = [str(client_exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(work / "game"), "--username", name, "--no-tips", "--connect", f"127.0.0.1:{port}"]
        client = cm.Proc(cmd, work / "client.log", env=env)
        if not client.wait_for("[d210] remote ready", 240):
            print("the client never stood in the world:\n" + client.text()[-1500:])
            return False
        for line in ("give {n} 120 20", "give {n} 381 20", "give {n} 131 16", "give {n} 287 4", "give {n} 1 8", "give {n} 332 8"):
            server.send(line.format(n=name))
            time.sleep(0.3)
        # (the verdict line, or the client gone)
        end = time.time() + 240
        while time.time() < end and client.p.poll() is None and "result " not in client.text().split("[d210] remote:")[-1]:
            time.sleep(0.5)
        time.sleep(1.0)
        text = client.text()
        lines = [l for l in text.splitlines() if l.startswith("[d210]") and "remote ready" not in l]
        print("\n".join(lines))
        ok = any("remote:" in l and "result PASS" in l for l in lines) and not any("FAIL" in l for l in lines)
    finally:
        if client is not None:
            client.stop()
        server.stop()
    print(f"-- remote: {'ok' if ok else 'FAILED'}")
    return ok


def main():
    names = [a for a in sys.argv[1:] if a in RUNS or a == "remote"] or list(RUNS) + ["remote"]
    results = [run_remote() if n == "remote" else run(n) for n in names]
    print("D210 OK" if all(results) else "D210 FAILED")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
