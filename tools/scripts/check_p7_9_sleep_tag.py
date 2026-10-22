"""P7-9 (playtest 7): the name tag of a sleeping player drawn under the ground. Live: two Rust clients on `mc_serve` (world `mp_net`,
stone floor at y 3, night, no monsters). The sleeper places a bed and uses it; the watcher stands a few blocks away, looking at the bed, and
prints what it knows of the sleeper (`peers` step: place, last y, box height, eye height, sleeping, bed) before, during and after the sleep,
with shots. The numbers are compared with what the original client holds for a `RemoteClientPlayerEntity` after `handlePlayerSleep`
(trySleep: height 0.2, eyeHeight 0.2, y = bed + 0.9375 until the server's moves lerp it to the server's own y).

Run: python -I tools/scripts/check_p7_9_sleep_tag.py [--no-build] [--yaw 0]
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
import check_multiplayer_net as m  # noqa: E402
import testpar  # noqa: E402

SHOTS = Path(os.environ.get("TEMP", "/tmp"))
BED_ITEM = 355


class QuietServer(m.RustServer):
    def start(self):
        shutil.copytree(self.world_src, self.work / "world")
        self.proc = m.Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed),
                            "--view", "4", "--spawn-protection", "0", "--no-monsters"], self.work / "server.log", stdin=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--yaw", type=float, default=0.0, help="the sleeper's yaw when it places the bed (0, 90, 180, 270: the four facings)")
    ap.add_argument("--tag", default="p79")
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    a.no_build = True
    a.server = "rust"
    m.RustServer = QuietServer
    run = m.Run(a)
    run.begin("sleep")
    try:
        watcher, sleeper = "McWatcher", "McSleeper"
        shot = lambda tag: f"shot:{(SHOTS / f'{a.tag}-{tag}.png').as_posix()}"
        # the bed goes on the floor block (252, 3, 252); the watcher stands 4 blocks south-west, looking at it
        look = ["lookat:252.5,4.6,252.7"]
        wsteps = ["wait:10", *look, "wait:40", "peers", shot("before"),
                  "wait:120", "peers", shot("bed"), "wait:40", "peers", shot("asleep1"), "wait:60", "peers", shot("asleep2"),
                  "wait:100", "peers", "wait:60", "peers", shot("awake"), "wait:40", "peers", "quit"]
        w = m.start_player_at(run, watcher, (248.5, 246.5), wsteps, "watcher.log", gives=[])
        look_s = "lookat:252.5,4.0,252.5"
        ssteps = ["untilitem:36", "wait:10", "slotitem:355", look_s, "wait:6", "use", "wait:15",
                  "lookat:252.5,4.3,252.5", "wait:6", "use", "wait:300", "state", "esc", "wait:60", "state", "quit"]
        spot = {0: (252.5, 250.5), 90: (254.5, 252.5), 180: (252.5, 254.5), 270: (250.5, 252.5)}[int(a.yaw)]
        s = m.start_player_at(run, sleeper, spot, ssteps, "sleeper.log", gives=[])
        run.server.proc.send("time set 15000")
        run.server.proc.send(f"give {sleeper} {BED_ITEM} 2")
        text = run.finish(w, timeout=240)
        stext = run.finish(s, timeout=120)
        for line in text.splitlines():
            if "[client] peers" in line:
                print(line)
        for line in stext.splitlines():
            if "[client] state" in line:
                print("S", line[:200])
        run.check(re.search(r"sleeping true", text) is not None, "the watcher saw the sleeper asleep")
    except m.Abort as e:
        run.check(False, f"HARNESS ABORT: {e}")
    finally:
        tail = run.server.proc.text()[-1500:] if run.server else ""
        run.end()
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print(f"\n{len(bad)} checks FAILED\nserver log (tail):\n" + tail)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
