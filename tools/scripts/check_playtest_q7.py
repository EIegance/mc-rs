"""Play-test 2, Q7 (D234): the client side of a server game, against our `mc_serve` (the harness of check_multiplayer_net.py).

  block   a sword is raised (right button held): the client's body has the item in use (the hand and the third-person model draw the
          block pose from it), the timer runs down from 72000, and letting go clears it; a shot of the pose is kept
  bow     a bow is drawn with the right button held (the body's use timer counts up the draw), released, the fully charged arrow flies
          with the critical flag of data 16 and the client leaves "crit" particles behind it
  pearl   another player listens while the first throws an ender pearl: the hurt sound of the pearl's damage is at the landing place

Run: python -I tools/scripts/check_playtest_q7.py [--only block,bow,pearl] [--no-build]
"""
import argparse
import re
import shutil
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as m  # noqa: E402
import testpar  # noqa: E402
import subprocess  # noqa: E402


class QuietServer(m.RustServer):
    """`mc_serve --no-monsters`: nothing hunts the scripted player (a slime killed the first runs)."""

    def start(self):
        shutil.copytree(self.world_src, self.work / "world")
        self.proc = m.Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed),
                            "--view", "4", "--spawn-protection", "0", "--no-monsters"], self.work / "server.log", stdin=True)


def using_of(text, name):
    """(slot, timer) of the `using=` field of the dump `name`."""
    r = re.search(r"\[client\] dump " + re.escape(name) + r": .* using=(-?\d+)/(-?\d+)", text)
    return (int(r.group(1)), int(r.group(2))) if r else None


def particles_of(text, name):
    r = re.search(r"\[client\] dump " + re.escape(name) + r": .* particles=\[([\d,]+)\] crits=(\d+) arrows=\[([^\]]*)\]", text)
    return ([int(v) for v in r.group(1).split(",")], int(r.group(2)), r.group(3).split(";") if r.group(3) else []) if r else None


def scenario_block(run):
    shot = (run.work / "block.png").as_posix()
    steps = ["untilitem:36", "wait:10", "slot:0", "dump:before", "rightdown", "wait:12", "dump:raised", f"shot:{shot}", "wait:5", "rightup", "wait:6", "dump:released", "quit"]
    a = m.start_player(run, "McBlock", steps, "block.log", gives=[(276, 1)])
    text = run.finish(a)
    before, raised, released = (using_of(text, n) for n in ("before", "raised", "released"))
    print("block: using before / raised / released", before, raised, released)
    run.check(before == (-1, 0), f"block: nothing in use before the click ({before})")
    run.check(raised is not None and raised[0] == 0 and 71000 < raised[1] < 72000, f"block: the sword is the item in use, its timer running down from 72000 ({raised})")
    run.check(released == (-1, 0), f"block: letting go of the button clears it ({released})")
    run.check(Path(shot).exists(), "block: the pose was shot (run/.../block.png)")


def scenario_bow(run):
    steps = ["untilitem:36", "wait:10", "slot:0", "look:0,-30", "wait:3", "dump:before", "rightdown", "wait:30", "dump:drawn", "rightup", "wait:2", f"shot:{(run.work / 'crit.png').as_posix()}", "wait:2", "dump:shot",
             "wait:10", "dump:flying", "wait:60", "quit"]
    a = m.start_player(run, "McArcher", steps, "bow.log", gives=[(261, 1), (262, 16)])
    text = run.finish(a, timeout=150)
    before, drawn, shot = (using_of(text, n) for n in ("before", "drawn", "shot"))
    print("bow: using before / drawn / after", before, drawn, shot)
    run.check(before == (-1, 0), f"bow: nothing in use before ({before})")
    run.check(drawn is not None and drawn[0] == 0 and drawn[1] < 72000 - 20, f"bow: the drawn bow is the item in use, 20+ ticks in ({drawn})")
    run.check(shot == (-1, 0), f"bow: releasing clears it ({shot})")
    print("bow: particles before / shot / flying", [particles_of(text, n) for n in ("before", "shot", "flying")])
    pf = particles_of(text, "flying")
    print("bow: particles / crits / arrows in flight", pf)
    run.check(pf is not None and pf[2] != [], "bow: the client has the arrow")
    if pf and pf[2]:
        crit = [a_ for a_ in pf[2] if a_.split(":")[1] == "1"]
        run.check(bool(crit), f"bow: the fully charged arrow is critical on the client (data 16): {pf[2]}")
        run.check(max(particles_of(text, n)[1] for n in ("shot", "flying")) >= 4, "bow: the client has crit particles behind it")


def scenario_pearl(run):
    """The ender pearl's damage: the thrower is teleported first, then hurt (`EnderPearlEntity.onCollision`), so the hurt sound others
    hear is at the landing place, and the thrower's own client plays its hurt sound there too (status 2 comes after packet 13)."""
    listener, actor = "McListen", "McThrower"
    env = {"MC_SOUND": "null", "MC_SOUND_LOG": "1"}
    b = run.spawn(listener, "|".join(["stand:280.5,274.5", "wait:600", "dump:end", "quit"]), "pearl-b.log", game="game-b", env=env)
    run.check(m.wait_login(run, listener), f"{listener}: the client is in")
    steps = ["untilitem:36", "wait:10", "slot:0", "dump:start", "look:0,35", "wait:3", "use", "wait:70", "dump:landed", "quit"]
    a = run.spawn(actor, "|".join(["stand:280.5,262.5", "wait:10", "look:0,90", *steps]), "pearl-a.log", game="game-a", env=env)
    run.check(m.wait_login(run, actor), f"{actor}: the client is in")
    if not a.wait_for("step: look", 90):
        raise m.Abort("the thrower did not reach the fixed spot")
    time.sleep(1.0)
    run.give(actor, [(368, 1)])
    ta = run.finish(a)
    tb = run.finish(b, timeout=200)
    d = m.dumps(ta)
    start, landed = d["start"]["pos"], d["landed"]["pos"]
    print("pearl: thrower", start, "->", landed)
    for who, t in (("thrower", ta), ("listener", tb)):
        hurt = [x for x in m.sounds_of(t) if x[0].startswith("damage.")]
        print(f"pearl: {who} heard", [(x[0], x[3]) for x in hurt])
    run.check(abs(landed[2] - start[2]) > 0.5, "pearl: the thrower was teleported")
    hurt_l = [x for x in m.sounds_of(tb) if x[0].startswith("damage.")]
    if hurt_l:
        run.check(all(abs(x[3][2] - landed[2]) < 1.0 for x in hurt_l), "pearl: the listener hears the hurt sound at the landing place")
    hurt_t = [x for x in m.sounds_of(ta) if x[0].startswith("damage.")]
    if hurt_t:
        run.check(all(abs(x[3][2] - landed[2]) < 1.0 for x in hurt_t), "pearl: the thrower's own hurt sound is at the landing place")


SCENARIOS = {"block": scenario_block, "bow": scenario_bow, "pearl": scenario_pearl}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--server", choices=("rust", "original"), default="rust")
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else []), cwd=ROOT, env=env, check=True)
    a.no_build = True
    m.RustServer = QuietServer
    run = m.Run(a)
    names = a.only.split(",") if a.only else list(SCENARIOS)
    for name in names:
        print(f"--- {name}")
        before = len(run.results)
        run.begin(name)
        try:
            SCENARIOS[name](run)
        except m.Abort as e:
            run.check(False, f"{name}: HARNESS ABORT: {e}")
        finally:
            tail = run.server.proc.text()[-2500:] if run.server else ""
            run.end()
        if any(not ok for ok, _ in run.results[before:]):
            print(f"\nserver log of {name} (tail):\n" + tail)
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print(f"\n{len(bad)} checks FAILED")
        return 1
    print("play-test Q7 client checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
