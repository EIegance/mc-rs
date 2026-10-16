"""Scripted checks of D210 (the play-test fixes): the real right click and the player's body, on the integrated server.

    python -I tools/scripts/check_d210.py [place] [throw] [watch] [remote] [--sandbox]      all four by default; needs the release client
                                                                            and server: cargo build --release -p client -p mc-server

Single-player runs on the integrated server (`mc-client --integrated <world>`: the client is the server; its console is the client's stdin,
the world is a copy of `tools/screens/build_world.py d210` (a stone floor) or `d210portal` (with an obsidian frame), commands allowed). Since slice 1.6 these are the
default; the sandbox variants (`--sandbox`: `MC_SANDBOX_PLAY=d210:...` in the legacy sandbox, `--open new:42`) are kept for the release that
keeps `--sandbox`.

- place:  twelve end portal frames built with the right click (the facing follows the yaw the position packets carry), the eyes of ender
          put in (nine portal blocks), tripwire hooks on the faces of stone pillars and a pane of glass (`MC_REMOTE_PLAY=d210:place`; the
          items are given on the console once the client says it stands in the world)
- throw:  a snowball, an experience bottle and a splash potion thrown looking east; what spawns is compared with the vanilla formulas
          (start 0.1 under the eyes, speed and aim) and the stack has one item fewer (`MC_REMOTE_PLAY=d210:throw`). The flight itself is the
          server's `worldthrowarc` oracle (`oracle_throwarc`).
- watch:  the survival player lights the nether portal with flint and steel, stands in it (80 ticks, no damage), arrives in the Nether, which
          then fills with its monsters (`--do` script; the `state` lines give the health and the dimension, `dump` the entities)
- remote: the same placements and a throw by the packets against `mc_serve` on loopback (a new world, no spawn protection)

Each runs on a fresh copy of the world of its own folder under run/d210-check with a time limit; the client is killed on a timeout. Prints the
`[d210]` lines and `D210 OK` / `D210 FAILED`.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_multiplayer_net as m  # noqa: E402
import setup_reference as s  # noqa: E402

# the legacy sandbox runs
RUNS = {
    "place": ({"MC_SANDBOX_PLAY": "d210:place"}, 300),
    "throw": ({"MC_SANDBOX_PLAY": "d210:throw"}, 300),
    "watch": ({"MC_SANDBOX_VEHICLES": "portal", "MC_SANDBOX_PORTAL_SURVIVAL": "1", "MC_SANDBOX_PLAY": "d210:watch", "MC_D210_EXIT": "1100"}, 600),
}
NAME = "McD210"
m.WORLD_OF.update({"d210-place": "d210", "d210-throw": "d210", "d210-watch": "d210portal"})


def _txt(b):
    return b.decode(errors="replace") if isinstance(b, bytes) else (b or "")


def run_sandbox(name):
    env_extra, timeout = RUNS[name]
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    if not exe.exists():
        print(f"missing {exe}: cargo build --release -p client")
        return False
    game = s.ROOT / "run" / "d210-check" / ("sandbox-" + name)
    shutil.rmtree(game, ignore_errors=True)
    game.mkdir(parents=True)
    # (a window that is not focused would pause the game)
    (game / "options.txt").write_text("pauseOnLostFocus:false\n")
    env = dict(os.environ, MC_BG_FPS="30", MC_NO_FOCUS="1", **env_extra)
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--sandbox", "--open", "new:42", "--no-tips"]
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
    print(f"-- sandbox {name}: {'ok' if ok else 'FAILED'} (exit {code})")
    return ok


def integrated_run(name):
    """place / throw / watch on the integrated server of the client."""
    a = argparse.Namespace(server="integrated", seed=3, no_build=True)
    exe = ".exe" if os.name == "nt" else ""
    if not (s.ROOT / "target" / "release" / f"mc-client{exe}").exists():
        print("missing target/release/mc-client: cargo build --release -p client")
        return False
    run = m.Run(a)
    ok = False
    text = ""
    try:
        run.begin("d210-" + name)
        if name == "watch":
            # the portal at z 236, x 262..265 (north of every place a player appears): stand 2 blocks away, look at the top of the bottom
            # obsidian block, light it, walk in (9 ticks of the forward key, 1.9 blocks with the slide after it: the portal is a thin block, `stand` would walk on in the Nether), wait for the Nether in steps of 15 ticks (the health is read in each), then let the Nether
            # fill with its monsters
            steps = ["wait:60", "stand:263.5,238.5", "wait:10", "slotitem:259", "lookat:263.5,70.0,236.5", "wait:5", "use", "wait:20", "state:lit",
                     "keys:f,9"]
            for i in range(6):
                steps += ["wait:15", f"state:portal{i}"]
            steps += ["untildim:-1", "state:nether", "wait:300", "dump:nether1", "wait:300", "dump:nether2", "state:end", "quit"]
            cl = run.spawn(NAME, "|".join(steps), "client.log")
            m.wait_login(run, NAME)
            run.give(NAME, [(259, "1")])
            text = run.finish(cl, timeout=240)
            hp = [float(x) for x in re.findall(r"dim 0 health ([\d.]+)", text)]
            in_nether = re.search(r"dim -1 health ([\d.]+)", text)
            print("\n".join(l[:200] for l in text.splitlines() if "[client] state" in l))
            ents = re.findall(r"\[client\] dump nether\d: .*?entities=\[(.*?)\] list=", text)
            mobs = [e for chunk in ents[-1:] for e in chunk.split(";") if e and not re.match(r"\d+:(item|xp|player)", e)]
            print(f"[d210] watch: health before the Nether {hp}, nether reached {bool(in_nether)}, {len(mobs)} entities in the last dump: {mobs[:12]}")
            ok = bool(hp) and all(h == 20.0 for h in hp) and bool(in_nether) and len(mobs) > 0 and "[client] DEAD" not in text
            if not hp or any(h != 20.0 for h in hp):
                print("[d210] FAIL the player was hurt (or never stood in the world) before the Nether")
            if not in_nether:
                print("[d210] FAIL the Nether was never reached")
            if not mobs:
                print("[d210] FAIL no entity in the Nether")
        else:
            gives = [(120, "16"), (381, "64"), (131, "16"), (287, "4"), (1, "8"), (20, "1")] if name == "place" else [(332, "8"), (384, "8"), (373, "8 16421")]
            cl = run.spawn(NAME, "wait:6000", "client.log", env={"MC_REMOTE_PLAY": "d210:" + name})
            m.wait_login(run, NAME)
            if not cl.wait_for("[d210] remote ready", 240):
                print("the client never stood in the world:\n" + cl.text()[-1500:])
                return False
            run.give(NAME, gives)
            end = time.time() + 240
            while time.time() < end and cl.p.poll() is None:
                time.sleep(0.5)
            time.sleep(1.0)
            text = cl.text()
            lines = [l for l in text.splitlines() if l.startswith("[d210]") and "remote ready" not in l]
            print("\n".join(lines))
            ok = any(f"{name}:" in l and "result PASS" in l for l in lines) and not any("FAIL" in l for l in lines)
    except m.Abort as e:
        print(f"HARNESS ABORT: {e}")
        ok = False
    finally:
        run.end()
    if not ok:
        print("client log tail:\n" + text[-1800:])
    print(f"-- {name}: {'ok' if ok else 'FAILED'}")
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
        env = dict(os.environ, MC_BG_FPS="30", MC_NO_FOCUS="1", MC_REMOTE_PLAY="d210:remote")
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
    ap = argparse.ArgumentParser()
    ap.add_argument("names", nargs="*", help="place throw watch remote (default: all)")
    ap.add_argument("--sandbox", action="store_true", help="the legacy sandbox variants of place / throw / watch")
    a = ap.parse_args()
    names = a.names or ["place", "throw", "watch", "remote"]
    results = []
    for n in names:
        if n == "remote":
            results.append(run_remote())
        elif a.sandbox:
            results.append(run_sandbox(n))
        else:
            results.append(integrated_run(n))
    print("D210 OK" if all(results) else "D210 FAILED")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
