"""Scripted check of the live chunk re-meshing (DECISIONS D181): a sandbox run places a torch 5 blocks inside a chunk and the sections
across the chunk edges (beside it and diagonal to it, not face-adjacent to the torch's section) must get new meshes with the new
light within 15 ticks.

    python -I tools/scripts/check_remesh.py          needs the release client: cargo build --release -p client

Runs `MC_SANDBOX_PLAY=torch` (crates/client/src/game/play.rs, `play_torch`) on a fresh world and looks for `[torch] result PASS`.
"""
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import setup_reference as s  # noqa: E402


def main():
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    if not exe.exists():
        print(f"missing {exe}: cargo build --release -p client")
        return 2
    game = s.ROOT / "run" / "remesh-check"
    shutil.rmtree(game, ignore_errors=True)
    game.mkdir(parents=True)
    shot = game / "torch.png"
    env = dict(os.environ, MC_SANDBOX_PLAY="torch", MC_NO_FOCUS="1")
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--open", "new:42", "--screenshot", str(shot), "--frames", "300", "--no-tips"]
    out = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=600)
    lines = [l for l in (out.stdout + out.stderr).splitlines() if l.startswith("[torch]")]
    print("\n".join(lines))
    if any("result PASS" in l for l in lines):
        print("REMESH OK")
        return 0
    print("REMESH FAILED")
    return 1


if __name__ == "__main__":
    sys.exit(main())
