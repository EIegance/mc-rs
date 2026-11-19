"""VOX-LIFE pictures (playtest 0716 items 15 and 16): the gathering around the bell and a farmer at work, drawn from positions the server simulation gave.

The simulation tests `voxlife_probe_gather_positions` and `voxlife_probe_field_positions` (mc-core, vox) fail on purpose and print `PROBE {json}` in their panic
message; save that JSON (one per code version) and draw it:

    python -I tools/scripts/voxlife_shots.py --exe mc-client.exe --probe-gather gather.json --probe-field field.json --tag after --out OUTDIR

Each picture is the Rust client's `--scene` of a small synthetic world (tools/screens/build_world.py's writer: a flat world, the bell, a few houses, the 9x9 field)
with the villagers as frozen scene entities at the simulated places (the scene shows no pose, only where they stand and which way they face). The game runs through
bgproc (a background window, MC_NO_FOCUS=1; one PC game session at a time).
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(ROOT / "tools" / "screens"))
import bgproc  # noqa: E402
import build_world as bw  # noqa: E402

OX, OZ = 32, 32  # the sim's (0, 0) in the scene world
DY = -57  # the sim's y 61 (standing) is the scene's y 4


def house(w, x, z, size=5, h=3):
    for dx in range(size):
        for dz in range(size):
            for y in range(4, 4 + h):
                edge = dx in (0, size - 1) or dz in (0, size - 1)
                if edge and not (dz == 0 and dx == size // 2 and y < 6):
                    w.set(x + dx, y, z + dz, 5 if y > 4 else 4)
            w.set(x + dx, 4 + h, z + dz, 5)


def gather_world():
    w = bw.World()
    w.set(OX, 4, OZ, 216, 1)
    w.set(OX, 5, OZ, 1)
    for hx, hz in [(-17, -16), (-4, -19), (10, -18), (18, -4), (-21, 2), (18, 10)]:
        house(w, OX + hx, OZ + hz)
    return w


def field_world():
    w = bw.World()
    for x in range(4, 13):
        for z in range(-4, 5):
            if (x, z) != (8, 0):
                w.set(OX + x, 3, OZ + z, 60, 7)
    w.set(OX + 8, 4, OZ, 206, 0)
    for k in range(-4, 5):
        w.set(OX + 3, 3, OZ + k, 3)
    return w


def entity_lines(rows, prof_of=lambda n: 0):
    out = []
    for n, (x, z, yaw) in enumerate(rows):
        out.append(f"e{n + 1}=villager {OX + x:.2f} 4 {OZ + z:.2f} yaw={(yaw % 360):.0f} profession={prof_of(n)}")
    return out


def shoot(a, name, world, scene_lines, cam):
    game = Path(a.out) / f"game_{a.tag}_{name}"
    if game.exists():
        shutil.rmtree(game)
    (game / "saves").mkdir(parents=True)
    world.write(game / "saves" / "scene", (OX, 4, OZ))
    (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 4) for cz in range(0, 4)), encoding="utf-8")
    opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1", "guiScale": "0",
            "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1", "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
    x, y, z, yaw, pitch, tm = cam
    scene = game / "scene.txt"
    scene.write_text("\n".join(["seed=1", f"x={x}", f"y={y}", f"z={z}", f"yaw={yaw}", f"pitch={pitch}", f"time={tm}", "weather=clear", "wait=60", *scene_lines]) + "\n", encoding="utf-8")
    png = Path(a.out) / f"{a.tag}_{name}.png"
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": "vulkan", "MC_SCENE_FBO": "1", "MC_OPT_BACKPORTS": "on"}
    cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png), "--width", "1600", "--height", "900"]
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (Path(a.out) / f"{a.tag}_{name}.log").write_text(r.stdout or "", encoding="utf-8")
    print(name, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--probe-gather")
    ap.add_argument("--probe-field")
    ap.add_argument("--tag", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    Path(a.out).mkdir(parents=True, exist_ok=True)
    if a.probe_gather:
        d = json.loads(Path(a.probe_gather).read_text(encoding="utf-8"))
        for key, title in [("gather", "gather"), ("meal", "meal")]:
            shoot(a, title, gather_world(), entity_lines(d[key], lambda n: 5 if n % 5 == 4 else 1), (OX + 2.0, 8.5, OZ + 14.0, 180, 27, 12100))
    if a.probe_field:
        d = json.loads(Path(a.probe_field).read_text(encoding="utf-8"))
        for key in ("early", "mid"):
            w = field_world()
            for zi, row in enumerate(d[key]["grid"]):
                for xi, ch in enumerate(row):
                    if ch != "9":
                        w.set(OX + 4 + xi, 4, OZ - 4 + zi, 59, int(ch))
            fx, fz, fy = d[key]["farmer"]
            lines = entity_lines([(fx, fz, fy)], lambda n: 0)
            shoot(a, f"farm_{key}", w, lines, (OX + 8.0, 12.5, OZ + 6.0, 180, 66, 6000))


if __name__ == "__main__":
    main()
