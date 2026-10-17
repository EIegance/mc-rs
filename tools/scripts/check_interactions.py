"""Scripted check of the item interactions (D207): the drop key, picking up in every game mode, experience orbs in creative and the middle
click (`Minecraft.doPick`).

    python -I tools/scripts/check_interactions.py [--no-build]

Single player is the integrated server, so this runs the scenarios of `check_multiplayer_net.py --server integrated`:
`drop` (the key throws one item / `dropcreative` in creative), `xp` (the orbs of two bottles are absorbed and announced), `pick` (the middle
click in creative). The client is the server there; the numbers are the server's: the item flies where the player looks and comes back after
its delay, the orbs add up to the experience the client shows, the middle click's item reaches the server's window (a second session).
(The legacy sandbox variant, `--sandbox`, went with the sandbox, slice 1.7; the throw of the drop key from a pinned `Random(1234)` is
`mc-server`'s `singleplayer_migrated::the_drop_key_*`.)
"""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import testpar  # noqa: E402


def main():
    if "--no-build" not in sys.argv:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    cmd = [sys.executable, "-I", str(ROOT / "tools" / "scripts" / "check_multiplayer_net.py"), "--server", "integrated", "--only", "drop,dropcreative,xp,pick", "--no-build"]
    code = subprocess.run(cmd, cwd=ROOT).returncode
    print("interaction checks passed (integrated server)" if code == 0 else "interaction checks FAILED (integrated server)")
    return code


if __name__ == "__main__":
    sys.exit(main())
