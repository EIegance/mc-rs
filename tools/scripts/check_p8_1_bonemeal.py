"""P8-1 (playtest, 2026-10-19): bone meal makes no green sparkles on the Rust client. Vanilla: `DyeItem.useOn` with bone meal ->
`world.doEvent(2005)` -> packet 61 to the player -> `WorldRenderer.doWorldEvent` -> `DyeItem.spawnParticles`: 15 `happyVillager`
(DepthSuspend) particles over the block when the block is there.

This check is a live client against our `mc_serve` (the harness of check_multiplayer_net.py, world `mp_bonemeal`): the client stands
two blocks east of each target (grass over dirt, a sapling over dirt, wheat and a carrot over wet farmland), looks at it and uses bone
meal; the client's particle histogram (`[client] particle kinds <tag>: ...,HappyVillager:N`, a depth-suspended particle with the
villager's cell) is read before and after each use. A use that reaches the client adds 15 to layer 0; a use the client never got adds
none. `--cull off` turns the particle frustum culling off (MC_GFX_PARTICLE_CULLING); each use is screenshotted (the temp directory).

Run: python -I tools/scripts/check_p8_1_bonemeal.py [--no-build]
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

TARGETS = [("grass", 250), ("sapling", 252), ("wheat", 254), ("carrot", 256)]
CULL = "on"
# (where the screenshot of the grass use goes: the --shots directory, default the system temp directory)
SHOTS = Path(os.environ.get("TEMP", "/tmp"))


class QuietServer(m.RustServer):
    """`mc_serve --no-monsters`: nothing hunts the scripted player."""

    def start(self):
        shutil.copytree(self.world_src, self.work / "world")
        self.proc = m.Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed),
                            "--view", "4", "--spawn-protection", "0", "--no-monsters"], self.work / "server.log", stdin=True)


def histogram_of(text, tag):
    """The happy villager count of the particle histogram dumped as `tag` (None when the dump is missing). Layer 0 is full of the
    ambient depth-suspended particles (4000, the cap), so only the sprite of the villager tells them apart."""
    r = re.search(r"\[client\] particle kinds " + re.escape(tag) + r": (.*)", text)
    if not r:
        return None
    for part in r.group(1).split(","):
        if part.startswith("HappyVillager:"):
            return int(part.split(":")[1])
    return 0


def scenario_bonemeal(run):
    name = "McBonemeal"
    steps = ["untilitem:36", "wait:10", "slot:0"]
    for i, (kind, z) in enumerate(TARGETS):
        steps += [f"stand:252.5,{z + 0.5}", "wait:10", "look:90,29", "wait:4", f"dump:before-{kind}", "use", "wait:3", f"dump:after-{kind}"]
        steps.append(f"shot:{(SHOTS / f'bonemeal-{kind}-cull-{CULL}.png').as_posix()}")
    steps.append("quit")
    a = m.start_player_at(run, name, (252.5, 250.5), steps, "bonemeal.log", gives=[])
    run.server.proc.send(f"give {name} 351 {len(TARGETS) + 1} 15")
    text = run.finish(a, timeout=200)
    print("bonemeal: happy villagers (HappyVillager) before / after per target")
    for kind, _ in TARGETS:
        before, after = histogram_of(text, f"before-{kind}"), histogram_of(text, f"after-{kind}")
        delta = None if before is None or after is None else after - before
        print(f"  {kind}: {before} -> {after} (+{delta})")
        run.check(delta == 15, f"bonemeal on {kind}: 15 happy villagers reach the client's particle layers (+{delta})")


SCENARIOS = {"bonemeal": scenario_bonemeal}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--server", choices=("rust", "integrated"), default="rust", help="mc_serve, or the client's own integrated server (single player)")
    ap.add_argument("--cull", choices=("on", "off"), default="on", help="the particle frustum culling (MC_GFX_PARTICLE_CULLING)")
    ap.add_argument("--mode", choices=("survival", "creative"), default="survival")
    a = ap.parse_args()
    global CULL
    CULL = a.cull
    os.environ["MC_GFX_PARTICLE_CULLING"] = "1" if a.cull == "on" else "0"
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    a.no_build = True
    if a.server == "rust":
        m.RustServer = QuietServer
    m.WORLD_OF["bonemeal"] = "mp_bonemeal" if a.mode == "survival" else "mp_bonemeal_creative"
    run = m.Run(a)
    for name in SCENARIOS:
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
    print("P8-1 bonemeal client checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
