"""Screenshots of the guard combat (VOX, branch vox-guard-combat): the positions are the ones the tests recorded (`world/vox/combat_tests.rs` prints a SCENE line of
the siege and a DOORSCENE line of the door test: kind x y z yaw head fighting child, ';'-separated), drawn as a static scene by `mc-client --scene --screenshot`
through bgproc (a background window, MC_NO_FOCUS=1, one game session at a time). The frames do not run the server: they show the moment the test measured.

    python -I tools/scripts/voxcombat_shots.py OUTDIR --exe path/to/mc-client.exe --siege FILE --door FILE [--renderer vulkan] [--scenes sides,door,sides_top]

sides:     the siege at night, the guards split over the two sides it is attacked from (east and west), each fighting its own zombie.
sides_top: the same moment from high above.
door:      a plank house with one door (walls two high, no roof, so the inside shows), two zombies inside, the guards going in one at a time.
crowd, crowd_top: any scene line (`--crowd FILE`, e.g. the fight bench's `FIGHT_SCENE_AT=<tick>` SCENE line), the camera on the middle of its mobs
           (vox-fight-rb23b).
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
GUARD = 15
FIGHT = 1 << 17
# test world -> screens world: the test's ground top is y 60 (entities at 61), the scene's 3 (entities at 4); x / z moved into positive chunks
DX, DY, DZ = 48.0, -57.0, 40.0
# the door test's house (test coordinates): interior x 20..=26, z -3..=3, walls at 19 / 27 and -4 / 4, y 61..=63, the door at (19, 61..62, 0)
HOUSE = (19, 27, -4, 4)
DOOR = (19, 0)


def parse(line):
    """`t<tick> kind x y z yaw head fight child;...` -> (tick, [(kind, x, y, z, yaw, head, fight, child)])."""
    line = line.strip()
    for tag in ("DOORSCENE ", "SCENE "):
        if tag in line:
            line = line.split(tag, 1)[1]
    head, _, rest = line.partition(" ")
    out = []
    for part in rest.split(";"):
        f = part.split()
        if len(f) != 8:
            continue
        out.append((f[0], float(f[1]), float(f[2]), float(f[3]), float(f[4]), float(f[5]), f[6] == "1", f[7] == "1"))
    return int(head.lstrip("t")), out


def ents(mobs):
    lines = []
    for n, (kind, x, y, z, yaw, head, fight, child) in enumerate(mobs, start=1):
        x, y, z = x + DX, y + DY, z + DZ
        if kind == "zombie":
            lines.append(f"e{n}=zombie {x:.2f} {y:.2f} {z:.2f} yaw={yaw:.0f} head={head:.0f} helmet=298 swing=1.2 amount=0.6")
        elif kind == "guard":
            vox = GUARD | (3 << 8) | (FIGHT if fight else 0)
            swing = " swing=1.6 amount=0.9" if fight else ""
            lines.append(f"e{n}=villager {x:.2f} {y:.2f} {z:.2f} yaw={yaw:.0f} head={head:.0f} profession=3 vox={vox}{swing} held=267 helmet=306 chest=307 legs=308 boots=309")
        else:
            baby = " age=-20000 baby=1" if child else ""
            lines.append(f"e{n}=villager {x:.2f} {y:.2f} {z:.2f} yaw={yaw:.0f} head={head:.0f} profession=0 vox=1{baby}")
    return lines


def world(kind):
    sys.path.insert(0, str(ROOT / "tools" / "screens"))
    import build_world  # noqa: E402

    w = build_world.World()
    w.set(int(DX) + 30, 4, int(DZ) + 20, 1)
    w.set(int(DX) - 30, 4, int(DZ) - 20, 1)
    if kind == "door":
        x0, x1, z0, z1 = HOUSE
        for x in range(x0, x1 + 1):
            for z in range(z0, z1 + 1):
                if x in (x0, x1) or z in (z0, z1):
                    for y in (4, 5):
                        w.set(x + int(DX), y, z + int(DZ), 5)
        dx, dz = DOOR[0] + int(DX), DOOR[1] + int(DZ)
        # an open door (bit 4 of the lower half), hinge west wall
        w.set(dx, 4, dz, 64, 4)
        w.set(dx, 5, dz, 64, 8)
    else:
        # the village heart: the bell spot and the beds of the siege's villagers are plain grass here; a few torches mark the ring of posts
        for i in range(6):
            import math
            a = i * math.tau / 6
            w.set(int(DX + round(math.cos(a) * 9)), 4, int(DZ + round(math.sin(a) * 9)), 50, 5)
    return w


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--siege", help="a file with the SCENE line of the siege test")
    ap.add_argument("--door", help="a file with the DOORSCENE line of the door test")
    ap.add_argument("--crowd", help="a file with any SCENE line (the scenes crowd, crowd_top)")
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--scenes", default="sides,sides_top,door")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--scratch", default="D:/mc-offload/scratch/agent-a4cc7e84d37195372")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    siege = parse(Path(a.siege).read_text(encoding="utf-8")) if a.siege else (0, [])
    door = parse(Path(a.door).read_text(encoding="utf-8")) if a.door else (0, [])
    crowd = parse(Path(a.crowd).read_text(encoding="utf-8")) if a.crowd else (0, [])
    fighters = [m for m in crowd[1] if m[0] != "villager"] or crowd[1] or [("x", 0.0, 61.0, 0.0)]
    cx = sum(m[1] for m in fighters) / len(fighters) + DX
    cz = sum(m[3] for m in fighters) / len(fighters) + DZ
    cams = {
        # south-west of the middle of the fight, up, looking north-east at it (yaw 315: +x and +z)
        "crowd": ("crowd", f"x={cx - 7:.1f}\ny=10.0\nz={cz - 7:.1f}\nyaw=315\npitch=28\n", 12900),
        "crowd_top": ("crowd", f"x={cx:.1f}\ny=24.0\nz={cz - 2:.1f}\nyaw=0\npitch=80\n", 12900),
        # behind the west side looking east over the whole village, a little up
        "sides": ("siege", f"x={DX - 30:.1f}\ny=13.0\nz={DZ + 14:.1f}\nyaw=245\npitch=22\n", 12900),
        "sides_top": ("siege", f"x={DX:.1f}\ny=30.0\nz={DZ + 6:.1f}\nyaw=180\npitch=78\n", 12900),
        # outside the door, up and to the side, looking at the doorway and into the open house
        "door": ("door", f"x={DX + 11:.1f}\ny=15.0\nz={DZ + 9:.1f}\nyaw=235\npitch=48\n", 12900),
    }
    for name in a.scenes.split(","):
        kind, cam, tod = cams[name]
        mobs = {"siege": siege[1], "door": door[1], "crowd": crowd[1]}[kind]
        game = Path(a.scratch) / f"game_{name}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        w = world(kind)
        w.day_time = tod
        sys.path.insert(0, str(ROOT / "tools" / "screens"))
        import build_world  # noqa: E402

        w.write(str(game / "saves" / "scene"), (int(DX), 4, int(DZ)))
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 6) for cz in range(0, 5)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "1.0", "viewDistance": "2",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        scene.write_text("seed=1\nweather=clear\nwait=60\n" + cam + "\n".join(ents(mobs)) + "\n", encoding="utf-8")
        png = out / f"{name}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (Path(a.scratch) / f"{name}.log").write_text(r.stdout or "", encoding="utf-8")
        print(name, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
