"""Scripted check of the item interactions (D207): the drop key, picking up in every game mode, experience orbs in creative and the middle
click (`Minecraft.doPick`).

    python -I tools/scripts/check_interactions.py [--no-build] [--sandbox]

Single player is the integrated server (slice 1.6), so the default runs the scenarios of `check_multiplayer_net.py --server integrated`:
`drop` (the key throws one item / `dropcreative` in creative), `xp` (the orbs of two bottles are absorbed and announced), `pick` (the middle
click in creative). The client is the server there; the numbers are the server's: the item flies where the player looks and comes back after
its delay, the orbs add up to the experience the client shows, the middle click's item reaches the server's window (a second session).

`--sandbox` is the legacy sandbox variant: it runs `MC_SANDBOX_PLAY=drop|drop:all:creative|xp|pick|pick:creative`
(crates/client/src/game/play_items.rs) in a fresh world and reads its `[hands]` lines. The throw of the drop key is re-derived here from
`PlayerEntity.dropItem(stack, false)` and `java.util.Random` (the body's Random is pinned to seed 1234 by the script): the item is made 0.3
below the eyes, with 0.3 along the look direction plus the scatter of three `nextFloat` draws. (The server's Random cannot be pinned; the
same formula is the server's `drop_item`, which the pickup oracles cover.)
"""
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import testpar  # noqa: E402


def f32(x):
    return struct.unpack("f", struct.pack("f", x))[0]


class JavaRandom:
    def __init__(self, seed):
        self.seed = (seed ^ 0x5DEECE66D) & ((1 << 48) - 1)

    def next(self, bits):
        self.seed = (self.seed * 0x5DEECE66D + 0xB) & ((1 << 48) - 1)
        return self.seed >> (48 - bits)

    def next_float(self):
        return self.next(24) / float(1 << 24)


def expected_throw(seed, yaw, pitch):
    """The velocity `PlayerEntity.dropItem(stack, false)` gives (yaw, pitch in degrees)."""
    pi = f32(math.pi)
    r = JavaRandom(seed)
    sin, cos = math.sin, math.cos
    f = f32(0.3)
    vx = f32(-sin(f32(yaw / 180.0 * pi)) * cos(f32(pitch / 180.0 * pi)) * f)
    vz = f32(cos(f32(yaw / 180.0 * pi)) * cos(f32(pitch / 180.0 * pi)) * f)
    vy = f32(-sin(f32(pitch / 180.0 * pi)) * f + f32(0.1))
    angle = f32(r.next_float() * pi * 2.0)
    g = f32(f32(0.02) * r.next_float())
    vx += cos(angle) * g
    vy += f32((r.next_float() - r.next_float()) * f32(0.1))
    vz += sin(angle) * g
    return vx, vy, vz


results = []


def check(cond, what):
    print(("ok      " if cond else "FAILED  ") + what)
    results.append(cond)


def run_mode(exe, jar, mode):
    game = ROOT / "run" / "interactions-check"
    shutil.rmtree(game, ignore_errors=True)
    game.mkdir(parents=True)
    env = dict(os.environ, MC_SANDBOX_PLAY=mode, MC_SOUND="null", MC_SOUND_LOG="1", MC_BG_FPS="30", MC_NO_FOCUS="1")
    cmd = [str(exe), "--jar", str(jar), "--gameDir", str(game), "--sandbox", "--open", "new:42", "--screenshot", str(game / "a.png"), "--frames", "100000", "--no-tips"]
    t = time.time()
    p = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=600)
    print(f"--- {mode}: exit {p.returncode} after {time.time() - t:.0f} s")
    return p.stdout + p.stderr


def check_drop(text, whole, creative):
    tag = ("drop:all" if whole else "drop") + (":creative" if creative else "")
    m = re.search(r"\[hands\] body eye (\S+) (\S+) (\S+) yaw (\S+) pitch (\S+)", text)
    d = re.search(r"\[hands\] dropped id (\d+) size (\d+) at (\S+) (\S+) (\S+) velocity (\S+) (\S+) (\S+) delay (\d+)", text)
    check(bool(m and d), f"{tag}: the key made an item entity")
    if not (m and d):
        print(text[-2000:])
        return
    ex, ey, ez, yaw, pitch = (float(v) for v in m.groups())
    iid, size, x, y, z, vx, vy, vz, delay = d.groups()
    x, y, z, vx, vy, vz = (float(v) for v in (x, y, z, vx, vy, vz))
    check((int(iid), int(size)) == (4, 5 if whole else 1), f"{tag}: the stack is {size} of item {iid} ({'the whole stack' if whole else 'one item'})")
    check(abs(x - ex) < 1e-6 and abs(z - ez) < 1e-6 and abs(y - (ey - 0.3)) < 1e-6, f"{tag}: it is made 0.3 below the eyes ({x:.4f} {y:.4f} {z:.4f})")
    check(int(delay) == 40, f"{tag}: pickup delay {delay}")
    want = expected_throw(1234, yaw, pitch)
    check(all(abs(a - b) < 1e-6 for a, b in zip((vx, vy, vz), want)), f"{tag}: velocity {vx:.6f} {vy:.6f} {vz:.6f} = the throw re-derived from Random(1234) {want[0]:.6f} {want[1]:.6f} {want[2]:.6f}")
    after = re.search(r"slot0 after the key: (.*)", text).group(1)
    check(after == ("None" if whole else "Some((4, 4))"), f"{tag}: the slot after the key is {after}")
    k = re.search(r"picked up at k=(\d+): slot0 now (\d+), (\d+) pickup particles", text)
    check(bool(k) and int(k.group(1)) == 40 and int(k.group(2)) == 5, f"{tag}: the stack comes back on the 40th tick after the key ({k.group(0) if k else None})")
    check(bool(k) and int(k.group(3)) == 1, f"{tag}: the pickup particle was made")
    pops = re.findall(r"\[sound\] random\.pop .*volume=0\.200", text)
    check(len(pops) >= 2, f"{tag}: the server's and the client's random.pop were played ({len(pops)})")
    standing = re.search(r"standing on the item at \S+ \S+ \(delay (\d+)\)", text)
    check(bool(standing) and int(standing.group(1)) > 0, f"{tag}: the player stood on the item inside its delay ({standing.group(0) if standing else None}) without taking it")


def check_xp(text):
    t26 = re.search(r"xp at tick 26: total (\d+) level (\d+), (\d+) orbs left, (\d+) pickup", text)
    t40 = re.search(r"xp at tick 140: total (\d+) level (\d+), (\d+) orbs left", text)
    check(bool(t26 and t40), "xp: the script reported")
    if not (t26 and t40):
        print(text[-2000:])
        return
    check(t26.group(1) == "5" and t26.group(4) == "1", f"xp: the orb at the feet is absorbed in creative at once ({t26.group(0)})")
    check(t40.group(1) == "22" and t40.group(2) == "1" and t40.group(3) == "0", f"xp: the orb four blocks away flew to the player (it looks for one `networkId % 100` ticks after it was made) and was absorbed too ({t40.group(0)})")
    check(len(re.findall(r"\[sound\] random\.orb", text)) >= 4, "xp: both orb sounds of both orbs")


def check_pick(text, creative):
    got = {a: (b, c) for a, b, c in re.findall(r"\[hands\] pick (.+?): selected (\d+) holds (.*)", text)}
    if creative:
        # (stone: the first empty hotbar slot, 2; wool 5 is in slot 1; the others the next empty slots)
        want = {
            "stone": ("2", "Some((1, 1, 0))"),
            "wool 5": ("1", "Some((35, 3, 5))"),
            "lapis ore": ("3", "Some((21, 1, 4))"),
            "log 6": ("4", "Some((17, 1, 2))"),
            "double slab 2": ("5", "Some((44, 1, 2))"),
            "wheat 7": ("6", "Some((295, 1, 0))"),
            "farmland": ("7", "Some((3, 1, 0))"),
        }
    else:
        want = {name: ("1", "Some((35, 3, 5))") for name in ("wool 5", "lapis ore", "log 6", "double slab 2", "wheat 7", "farmland")}
        want["stone"] = ("0", "Some((4, 64, 0))")
    for name, w in want.items():
        check(got.get(name) == w, f"pick{':creative' if creative else ''} {name}: {got.get(name)} (want {w})")


def main():
    exe = ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    if "--no-build" not in sys.argv:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    if "--sandbox" not in sys.argv:
        # the integrated server's scenarios (the numbers are the server's)
        cmd = [sys.executable, "-I", str(ROOT / "tools" / "scripts" / "check_multiplayer_net.py"), "--server", "integrated", "--only", "drop,dropcreative,xp,pick", "--no-build"]
        code = subprocess.run(cmd, cwd=ROOT).returncode
        print("interaction checks passed (integrated server)" if code == 0 else "interaction checks FAILED (integrated server)")
        return code
    for f in (exe, jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    check_drop(run_mode(exe, jar, "drop"), False, False)
    check_drop(run_mode(exe, jar, "drop:all:creative"), True, True)
    check_xp(run_mode(exe, jar, "xp"))
    check_pick(run_mode(exe, jar, "pick"), False)
    check_pick(run_mode(exe, jar, "pick:creative"), True)
    if not all(results):
        print(f"{results.count(False)} checks FAILED")
        return 1
    print("interaction checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
