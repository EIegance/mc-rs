"""Scripted check of the live chunk re-meshing (DECISIONS D181): a run places a torch 5 blocks inside a chunk and the sections across the
chunk edges (beside it and diagonal to it, not face-adjacent to the torch's section) must get new meshes with the new light within 15 ticks.

    python -I tools/scripts/check_remesh.py [--sandbox]          needs the release client: cargo build --release -p client -p mc-server

Single player is the integrated server (slice 1.6): the client opens a copy of `tools/screens/build_world.py d210` (`--integrated`), the
torch is given on the client's console (stdin) and `MC_REMOTE_PLAY=d210:torch` (crates/client/src/game/play_d210.rs, `d210_torch`) places it
with the right click: the block change and the light come by the packets, the client's world re-meshes. Looks for `[torch] result PASS`.
`--sandbox`: the legacy sandbox variant (`MC_SANDBOX_PLAY=torch`, crates/client/src/game/play.rs, `play_torch`).
"""
import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_multiplayer_net as m  # noqa: E402
import setup_reference as s  # noqa: E402

m.WORLD_OF["remesh"] = "d210"
NAME = "McRemesh"


def sandbox():
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    if not exe.exists():
        print(f"missing {exe}: cargo build --release -p client")
        return 2
    game = s.ROOT / "run" / "remesh-check"
    shutil.rmtree(game, ignore_errors=True)
    game.mkdir(parents=True)
    shot = game / "torch.png"
    env = dict(os.environ, MC_SANDBOX_PLAY="torch", MC_NO_FOCUS="1")
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--sandbox", "--open", "new:42", "--screenshot", str(shot), "--frames", "300", "--no-tips"]
    out = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=600)
    lines = [l for l in (out.stdout + out.stderr).splitlines() if l.startswith("[torch]")]
    print("\n".join(lines))
    return 0 if any("result PASS" in l for l in lines) else 1


def integrated():
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    if not exe.exists():
        print(f"missing {exe}: cargo build --release -p client")
        return 2
    run = m.Run(argparse.Namespace(server="integrated", seed=3, no_build=True))
    ok = False
    try:
        run.begin("remesh")
        # (the cell 5 blocks into its chunk nearest the spawn is (261, 245): stand by it, then take the torches)
        cl = run.spawn(NAME, "stand:261.5,243.5|wait:3000", "client.log", env={"MC_REMOTE_PLAY": "d210:torch"})
        m.wait_login(run, NAME)
        if not cl.wait_for("[d210] remote ready", 240):
            print("the client never stood in the world:\n" + cl.text()[-1500:])
            return 1
        if not cl.wait_for("step: wait:3000", 120):
            print("the client never stood by the cell:\n" + cl.text()[-1500:])
            return 1
        time.sleep(0.5)
        run.give(NAME, [(50, "4")])
        end = time.time() + 120
        while time.time() < end and cl.p.poll() is None:
            time.sleep(0.3)
        time.sleep(0.5)
        lines = [l for l in cl.text().splitlines() if l.startswith("[torch]")]
        print("\n".join(lines))
        ok = any("result PASS" in l for l in lines)
    except m.Abort as e:
        print(f"HARNESS ABORT: {e}")
    finally:
        run.end()
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--sandbox", action="store_true")
    a = ap.parse_args()
    code = sandbox() if a.sandbox else integrated()
    print("REMESH OK" if code == 0 else "REMESH FAILED")
    return code


if __name__ == "__main__":
    sys.exit(main())
