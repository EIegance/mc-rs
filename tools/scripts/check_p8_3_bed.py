"""P8-3 (playtest, 2026-10-19): using a bed did not put the own player in the bed on the Rust client. Vanilla: the server's
`trySleep` sends `PlayerSleepPacket` (17) to the trackers and to the sleeper; the client's `handlePlayerSleep` -> `PlayerEntity.trySleep`
lies the own player down (box 0.2 x 0.2, the sleep screen with "Leave Bed", the fade); `wakeUp` comes back as `EntityAnimation` 3 and the
leave button / Escape sends `PlayerMovementAction` 3.

A live client against our `mc_serve` (or `--server integrated`: the client's own integrated server), world `mp_net` (stone floor at y 3),
at night, no monsters. The client places a bed on the floor, uses it, and the checks read the client's `state` line
(`sleeping <bool> stime <ticks> box <height>`): asleep (box 0.2) after the use, awake (box 1.8) after Escape ("Leave Bed"), and asleep
again on a second use (the server did not think it was still occupied by a sleeper the client never saw). A shot of each is kept.

Run: python -I tools/scripts/check_p8_3_bed.py [--no-build] [--server rust|integrated]
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as m  # noqa: E402
import testpar  # noqa: E402

SHOTS = Path(os.environ.get("TEMP", "/tmp"))
BED_ITEM = 355


class QuietServer(m.RustServer):
    """`mc_serve --no-monsters`: nothing hunts the scripted player (a monster near the bed would refuse the sleep)."""

    def start(self):
        shutil.copytree(self.world_src, self.work / "world")
        self.proc = m.Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed),
                            "--view", "4", "--spawn-protection", "0", "--no-monsters"], self.work / "server.log", stdin=True)


def states_of(text):
    """[(tag, sleeping, stime, box)] of the `[client] state ...` lines in order."""
    return [(m_.group(1) == "True" or m_.group(1) == "true", int(m_.group(2)), float(m_.group(3)))
            for m_ in re.finditer(r"\[client\] state .* sleeping (\w+) stime (-?\d+) box ([\d.]+)", text)]


def scenario_bed(run):
    name = "McSleeper"
    shot = lambda tag: f"shot:{(SHOTS / f'bed-{tag}.png').as_posix()}"
    # the floor's top is y 4: the bed goes on the block at (252, 3, 252) (the click on its top face), its head to the south (z 253)
    use_bed = ["lookat:252.5,4.3,252.5", "wait:6", "use", "wait:25"]
    steps = ["untilitem:36", "wait:10", "slotitem:355",
             "lookat:252.5,4.0,252.5", "wait:6", "use", "wait:15",              # place the bed
             "state", *use_bed, "state", shot("asleep"),                         # first use: asleep
             "wait:20", "state",                                                 # (still asleep, the fade runs)
             "esc", "wait:30", "state", shot("awake"),                           # Leave Bed (Escape): up again
             *use_bed, "state",                                                  # second use: asleep again
             "esc", "wait:30", "state",
             *use_bed, "state", "wait:140", "state", "quit"]                 # third use: all asleep 100 ticks, the morning wakes it
    a = m.start_player_at(run, name, (252.5, 250.5), steps, "bed.log", gives=[])
    run.server.proc.send("time set 15000")
    run.server.proc.send(f"give {name} {BED_ITEM} 2")
    text = run.finish(a, timeout=240)
    st = states_of(text)
    print("bed: (sleeping, stime, box) per state line:", st)
    run.check(len(st) >= 8, f"bed: the client printed its states ({len(st)})")
    if len(st) < 8:
        print(text[-3000:])
        return
    before, asleep, still, awake, again, up, third, morning = st[:8]
    run.check(not before[0] and before[2] > 1.7, f"bed: standing before the use {before}")
    run.check(asleep[0] and abs(asleep[2] - 0.2) < 0.01, f"bed: asleep after the first use, in a 0.2 box {asleep}")
    run.check(still[0] and still[1] > asleep[1], f"bed: still asleep, the sleep timer runs {asleep} -> {still}")
    run.check(not awake[0] and abs(awake[2] - 1.8) < 0.01, f"bed: awake after Leave Bed (Escape) {awake}")
    run.check(again[0] and abs(again[2] - 0.2) < 0.01, f"bed: asleep again on the second use (not 'occupied') {again}")
    run.check(not up[0], f"bed: awake after the second Leave Bed {up}")
    run.check(third[0], f"bed: asleep a third time {third}")
    run.check(not morning[0] and abs(morning[2] - 1.8) < 0.01, f"bed: the morning wakes the sleeper (animation 3 from the server) {morning}")
    run.check("tile.bed.occupied" not in text and "This bed is occupied" not in text, "bed: no occupied message")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--server", choices=("rust", "integrated"), default="rust", help="mc_serve, or the client's own integrated server")
    ap.add_argument("--mode", choices=("survival", "creative"), default="survival")
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    a.no_build = True
    if a.server == "rust":
        m.RustServer = QuietServer
    run = m.Run(a)
    print("--- bed")
    run.begin("bed")
    try:
        scenario_bed(run)
    except m.Abort as e:
        run.check(False, f"bed: HARNESS ABORT: {e}")
    finally:
        tail = run.server.proc.text()[-2500:] if run.server else ""
        run.end()
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print(f"\n{len(bad)} checks FAILED\nserver log (tail):\n" + tail)
        return 1
    print("P8-3 bed client checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
