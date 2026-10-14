"""Live check of the enchanting table's book in a SERVER game (D202): our `mc_serve` runs the `anim_mp` world (tools/screens/build_world.py: an
enchanting table at 16, 4, 24), the Rust client joins, stands 2.5 blocks from the table and takes two screenshots 23 ticks apart.
A server never sends a table's block entity; the client makes it when it compiles the section (`RenderChunk.compile`), then ticks it:
the book must be drawn and the two pictures must differ in the table's region (the book hovers, turns and flips). Offline, loopback only.

    python -I tools/scripts/check_table_remote.py [--no-build]
Output: run/table-remote/{server.log,client.log,a.png,b.png}; prints `TABLE REMOTE OK` or `TABLE REMOTE FAILED: why`.
"""
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import screendiff  # noqa: E402
from check_multiplayer import Proc, RustServer, free_port  # noqa: E402


def main():
    if "--no-build" not in sys.argv:
        subprocess.run(["cargo", "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, check=True)
    work = ROOT / "run" / "table-remote"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    world = ROOT / "run" / "anim_world"
    shutil.rmtree(world, ignore_errors=True)
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "anim_mp", str(world)], check=True)
    game = work / "game"
    game.mkdir()
    (game / "options.txt").write_text("pauseOnLostFocus:false\n")
    port = free_port()
    server = RustServer(work, port, 1, False, world_src=world)
    server.start()
    client = None
    try:
        if not server.proc.wait_for(server.ready, 600):
            print("TABLE REMOTE FAILED: the server did not start")
            return 1
        exe = ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
        a, b = work / "a.png", work / "b.png"
        script = f"stand:273.5,254.5|stand:273.5,262.5|stand:272.5,262.5|wait:10|lookat:273.5,4.8,264.5|wait:30|shot:{a}|wait:23|shot:{b}|wait:5|quit"
        cmd = [str(exe), "--jar", str(ROOT / "vendor-private" / "1.6.4" / "client.jar"), "--gameDir", str(game), "--username", "Tabler", "--no-tips",
               "--connect", f"127.0.0.1:{port}", "--do", script]
        client = Proc(cmd, work / "client.log", env={**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1"})
        end = time.time() + 150
        while client.p.poll() is None and time.time() < end:
            time.sleep(0.5)
        if not (a.exists() and b.exists()):
            print("TABLE REMOTE FAILED: no screenshots; see", work / "client.log")
            return 1
        wa, ha, pa = screendiff.read_png(a)
        wb, hb, pb = screendiff.read_png(b)
        # the table is in the middle of the picture: its 200 x 140 pixel region
        x0, x1, y0, y1 = wa // 2 - 100, wa // 2 + 100, ha // 2 - 70, ha // 2 + 70
        diff = sum(1 for y in range(y0, y1) for x in range(x0, x1) if pa[(y * wa + x) * 3:(y * wa + x) * 3 + 3] != pb[(y * wa + x) * 3:(y * wa + x) * 3 + 3])
        print(f"pixels that differ in the table region: {diff}")
        if diff == 0:
            print("TABLE REMOTE FAILED: the two pictures are the same in the table's region (no book, or it does not move)")
            return 1
        print("TABLE REMOTE OK: look at", a)
        return 0
    finally:
        if client is not None:
            client.stop()
        try:
            server.proc.p.kill()
        except Exception:
            pass
        server.proc.stop()


if __name__ == "__main__":
    sys.exit(main())
