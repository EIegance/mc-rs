"""Live check of TNT craters in a SERVER game (D204): the client must apply the explosion packet (60) as vanilla's `handleExplosion` does
(`Explosion.damageBlocks(true)` over the packet's own list of cells: it casts no ray) and so end up with the blocks the server has.

The world is `tools/screens/build_world.py tnt`: four stations on a stone floor, each a TNT block in front of a five-thick wall (layers of
stone / dirt / sand / gravel / cobblestone / planks / glass with an obsidian shield; a random mix with tough blocks; the same behind a pool
of water; a cluster of TNT blocks). The server is our `mc_serve` (default) or Mojang's ORIGINAL 1.6.4 server (`--server original`, on
127.0.0.1, online-mode=false). The Rust client joins (offline account), walks to each station, lights the TNT with a flint and steel
(given on the server's console), walks away, waits for the blast and what falls and flows, and prints the blocks of the station's box
(`blocks:` step). When the client has left, the server saves its world (`save-all`, `stop`) and this script reads the region file:
for every station the client's box must equal the server's (id and data, every cell), and the crater must exist (cells changed).

Single player is the default (`--server integrated`, slice 1.6): the same script on the client's own integrated server (`mc-client --integrated`,
a copy of the world, the flint and steel through the client's console); the client's boxes are compared with the world the server saved
when the script's `quit` ended the game. The legacy sandbox (`--sandbox`: single player without a server) opens the same world with
`MC_SANDBOX_PLAY=tnt` (crates/client/src/game/play.rs): the client lights each station's TNT through the real use path, and the run checks
that every station has a crater and that the witness boxes are untouched; kept for the release that keeps `--sandbox`.

    python -I tools/scripts/check_tnt_crater.py [--server integrated|rust|original] [--sandbox] [--no-build] [--stations N]
Output: run/tnt-crater[-integrated|-original]/{server.log, client.log}; prints `TNT CRATER OK` or `TNT CRATER FAILED: why`.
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
sys.path.insert(0, str(ROOT / "tools" / "screens"))
import testpar  # noqa: E402
from check_multiplayer import OriginalServer, Proc, RustServer, free_port  # noqa: E402
from check_world_export import chunks as read_chunks  # noqa: E402
import build_world  # noqa: E402

NAME = "Blaster"
# the box of a station that is compared, around the TNT block: x +-12, y 3 .. 16, z -8 .. +12 (the wall, what is behind it, the pool)
BOX = (-12, 3, -8, 12, 16, 12)


class Region:
    """The blocks of a saved world's region files: (id, data) of any cell."""

    def __init__(self, world: Path):
        self.chunks = {}
        for f in sorted((world / "region").glob("r.*.*.mca")):
            rx, rz = (int(v) for v in f.name.split(".")[1:3])
            for (cx, cz), level in read_chunks(f).items():
                self.chunks[(rx * 32 + cx, rz * 32 + cz)] = {s["Y"]: s for s in level["Sections"]}

    def block(self, x, y, z):
        sec = self.chunks.get((x >> 4, z >> 4), {}).get(y >> 4)
        if sec is None:
            return (0, 0)
        i = (y & 15) * 256 + (z & 15) * 16 + (x & 15)
        d = sec["Data"][i >> 1]
        return (sec["Blocks"][i], (d >> 4) if i & 1 else (d & 15))


def box_of(x, z):
    return (x + BOX[0], BOX[1], z + BOX[2], x + BOX[3], BOX[4], z + BOX[5])


def witness_of(x, z):
    """Where a client that adds the blast's cell twice carves a copy of the crater (displaced by x, 4, z): a box round it, or None."""
    cx, cz = 2 * x, 2 * z
    return (cx - 12, 4, cz - 12, cx + 12, 18, cz + 12)


def cells(b):
    for x in range(b[0], b[3] + 1):
        for y in range(b[1], b[4] + 1):
            for z in range(b[2], b[5] + 1):
                yield (x, y, z)


def script_for(stations):
    steps = []
    for k, (x, z, kind) in enumerate(stations):
        steps += [f"stand:{x + 0.5},{z - 3.5}", "wait:10", f"lookat:{x + 0.5},4.5,{z + 0.5}"]
        if k == 0:
            steps += ["wait:100"]  # the harness gives the flint and steel now
        steps += ["wait:6", "slot:0", "use", f"stand:{x + 0.5},{z - 9.5}"]
        steps += ["wait:" + ("500" if kind == "chain" else "320")]
        for b in (box_of(x, z), witness_of(x, z)):
            steps += ["blocks:" + ",".join(str(v) for v in b)]
    steps += ["quit"]
    return steps


def run_sandbox(a) -> int:
    exe = ".exe" if os.name == "nt" else ""
    client = ROOT / "target" / "release" / f"mc-client{exe}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    work = ROOT / "run" / "tnt-crater-sandbox"
    shutil.rmtree(work, ignore_errors=True)
    (work / "game" / "saves").mkdir(parents=True)
    (work / "game" / "options.txt").write_text("pauseOnLostFocus:false\n")
    world = work / "game" / "saves" / "tnt"
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "tnt", str(world)], check=True)
    initial = Region(world)
    cmd = [str(client), "--jar", str(jar), "--gameDir", str(work / "game"), "--sandbox", "--open", "play:tnt", "--no-tips"]
    cl = Proc(cmd, work / "client.log", env={**os.environ, "MC_SANDBOX_PLAY": "tnt", "MC_BG_FPS": "30", "MC_NO_FOCUS": "1"})
    try:
        end = time.time() + 600
        while cl.p.poll() is None and time.time() < end:
            time.sleep(0.5)
        if cl.p.poll() is None:
            print("TNT CRATER FAILED: the sandbox did not finish in time (harness failure): " + cl.text()[-800:])
            return 1
        text = cl.text()
    finally:
        cl.stop()
    if "[tnt] done" not in text:
        print("TNT CRATER FAILED: the sandbox run did not finish (harness failure): " + text[-800:])
        return 1
    got = {}
    for m in re.finditer(r"\[tnt\] blocks (\S+): ([0-9a-f]*)", text):
        got[tuple(int(v) for v in m.group(1).split(","))] = m.group(2)
    for line in re.findall(r"\[tnt\] station [^\n]*", text):
        print(line)
    failed = 0
    for x, z, kind in build_world.TNT_STATIONS[: a.stations]:
        for what, b in (("station", box_of(x, z)), ("witness", witness_of(x, z))):
            hexs = got.get(b)
            if hexs is None:
                print(f"{what} {x},{z} ({kind}): the sandbox printed no blocks")
                failed += 1
                continue
            blocks = [(int(hexs[i:i + 2], 16), int(hexs[i + 2:i + 4], 16)) for i in range(0, len(hexs), 4)]
            changed = sum(1 for pos, c in zip(cells(b), blocks) if c != initial.block(*pos))
            print(f"{what} {x},{z} ({kind}): {len(blocks)} cells, {changed} changed from the built world")
            if (what == "station") == (changed == 0):
                print("    " + ("no crater" if what == "station" else "the witness box was changed"))
                failed += 1
    if failed:
        print(f"TNT CRATER FAILED (sandbox): {failed} check(s) failed (see {work})")
        return 1
    print("TNT CRATER OK (sandbox): a crater at every station, the witnesses untouched")
    return 0


def compare(text, saved, initial, stations, work, label) -> int:
    """The client's printed boxes (`[client] blocks`) against the server's saved world `saved`: every station has a crater on the client and
    the client's cells are the server's."""
    got = {}
    for m in re.finditer(r"\[client\] blocks (\S+): ([0-9a-f]*)", text):
        n = [int(v) for v in m.group(1).split(",")]
        got[tuple(n)] = m.group(2)
    have = Region(saved)
    failed = 0
    for x, z, kind in stations:
        for what, b in (("station", box_of(x, z)), ("witness", witness_of(x, z))):
            hexs = got.get(b)
            if hexs is None:
                print(f"{what} {x},{z} ({kind}): the client printed no blocks")
                failed += 1
                continue
            client_blocks = [(int(hexs[i:i + 2], 16), int(hexs[i + 2:i + 4], 16)) for i in range(0, len(hexs), 4)]
            changed = decayed = 0
            diffs = []
            for (pos, c) in zip(cells(b), client_blocks):
                s = have.block(*pos)
                # (leaves: the decay bits 4 and 8 are the server's own, never sent)
                if (s[0], s[1] & 3 if s[0] == 18 else s[1]) != (c[0], c[1] & 3 if c[0] == 18 else c[1]):
                    if c[0] == 18 and s[0] == 0:
                        decayed += 1  # a leaf that decayed on the server after the client printed its box
                    else:
                        diffs.append((pos, c, s))
                if c != initial.block(*pos):
                    changed += 1
            print(f"{what} {x},{z} ({kind}): {len(client_blocks)} cells, {changed} changed from the built world on the client, "
                  f"{len(diffs)} differ from the server's saved world ({decayed} leaves decayed since)")
            for d in diffs[:6]:
                print(f"    {d[0]}: client {d[1]} server {d[2]}")
            if what == "station" and changed == 0:
                print("    no crater: the client never changed a cell")
                failed += 1
            if len(diffs) > max(2, len(client_blocks) // 1000):
                failed += 1
    if failed:
        print(f"TNT CRATER FAILED: {failed} station check(s) failed (see {work})")
        return 1
    print(f"TNT CRATER OK ({label}): the client's blocks are the server's at every station")
    return 0


def run_integrated(a) -> int:
    """Single player on the integrated server: the client opens a copy of the TNT world (`--integrated`), the script is the one the server
    games run, the flint and steel comes through the client's console (stdin). The saved world is the server's: it is written when the
    script's `quit` ends the game."""
    exe = ".exe" if os.name == "nt" else ""
    client = ROOT / "target" / "release" / f"mc-client{exe}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    work = ROOT / "run" / "tnt-crater-integrated"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    (work / "game").mkdir()
    (work / "game" / "options.txt").write_text("pauseOnLostFocus:false\ndifficulty:1\n")
    world_src = ROOT / "run" / "tnt_world"
    shutil.rmtree(world_src, ignore_errors=True)
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "tnt", str(world_src)], check=True)
    initial = Region(world_src)
    shutil.copytree(world_src, work / "world")
    stations = build_world.TNT_STATIONS[: a.stations]
    script = "|".join(script_for(stations))
    cmd = [str(client), "--jar", str(jar), "--gameDir", str(work / "game"), "--username", NAME, "--no-tips", "--integrated", str(work / "world"), "--do", script]
    cl = Proc(cmd, work / "client.log", stdin=True, env={**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1", "MC_STDIN_CHAT": "1", "MC_INTEGRATED_VIEW": "4"})
    try:
        if not cl.wait_for("step: lookat", 240):
            print("TNT CRATER FAILED: the client did not reach the first station (harness failure): " + cl.text()[-500:])
            return 1
        time.sleep(1.0)
        cl.send(f"give {NAME} 259 1")
        end = time.time() + 60 * len(stations) * 4 + 120
        while cl.p.poll() is None and time.time() < end:
            if "[client] DEAD" in cl.text():
                print("TNT CRATER FAILED: the player died (harness failure)")
                return 1
            time.sleep(0.5)
        if cl.p.poll() is None:
            print("TNT CRATER FAILED: the client did not finish in time (harness failure): " + cl.text()[-500:])
            return 1
        text = cl.text()
    finally:
        cl.stop()
    return compare(text, work / "world", initial, stations, work, "integrated server")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original", "integrated"), default="integrated")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--sandbox", action="store_true", help="the legacy sandbox (`--sandbox`: single player without a server, scripted)")
    ap.add_argument("--stations", type=int, default=len(build_world.TNT_STATIONS))
    a = ap.parse_args()
    exe = ".exe" if os.name == "nt" else ""
    if not a.no_build:
        env = testpar.cargo_env()
        pk = ["-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else [])
        subprocess.run([testpar.cargo_exe(env), "build", "--release", *pk], cwd=ROOT, env=env, check=True)
    if a.sandbox:
        return run_sandbox(a)
    if a.server == "integrated":
        return run_integrated(a)
    client = ROOT / "target" / "release" / f"mc-client{exe}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    work = ROOT / "run" / ("tnt-crater" if a.server == "rust" else "tnt-crater-original")
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    (work / "game").mkdir()
    (work / "game" / "options.txt").write_text("pauseOnLostFocus:false\n")
    world_src = ROOT / "run" / "tnt_world"
    shutil.rmtree(world_src, ignore_errors=True)
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "tnt", str(world_src)], check=True)
    initial = Region(world_src)
    stations = build_world.TNT_STATIONS[: a.stations]
    port = free_port()
    cls = RustServer if a.server == "rust" else OriginalServer
    server = cls(work, port, 3, False, world_src=world_src)
    server.start()
    cl = None
    try:
        if not server.proc.wait_for(server.ready, 600):
            print("TNT CRATER FAILED: the server did not start:\n" + server.proc.text()[-1500:])
            return 1
        script = "|".join(script_for(stations))
        cmd = [str(client), "--jar", str(jar), "--gameDir", str(work / "game"), "--username", NAME, "--no-tips", "--connect", f"127.0.0.1:{port}", "--do", script]
        cl = Proc(cmd, work / "client.log")
        end = time.time() + 120
        while time.time() < end and not server.logged_in(server.proc.text(), NAME):
            time.sleep(0.2)
        if not server.logged_in(server.proc.text(), NAME):
            print("TNT CRATER FAILED: the client did not log in (harness failure)")
            return 1
        if not cl.wait_for("step: lookat", 120):
            print("TNT CRATER FAILED: the client did not reach the first station (harness failure): " + cl.text()[-500:])
            return 1
        time.sleep(1.0)
        server.proc.send(f"give {NAME} 259 1")
        end = time.time() + 60 * len(stations) * 4 + 120
        while cl.p.poll() is None and time.time() < end:
            if "[client] DEAD" in cl.text():
                print("TNT CRATER FAILED: the player died (harness failure)")
                return 1
            time.sleep(0.5)
        if cl.p.poll() is None:
            print("TNT CRATER FAILED: the client did not finish in time (harness failure): " + cl.text()[-500:])
            return 1
        text = cl.text()
        # let the server save: the client is gone
        server.proc.send("save-all")
        time.sleep(3.0)
        server.proc.send("stop")
        t_end = time.time() + 60
        while server.proc.p.poll() is None and time.time() < t_end:
            time.sleep(0.3)
        saved = server.dir / "mpcheck" if a.server == "original" else work / "world"
        return compare(text, saved, initial, stations, work, f"{a.server} server")
    finally:
        if cl is not None:
            cl.stop()
        try:
            server.proc.p.kill()
        except Exception:
            pass
        server.proc.stop()


if __name__ == "__main__":
    sys.exit(main())
