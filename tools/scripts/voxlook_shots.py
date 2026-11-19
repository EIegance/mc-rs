"""Screenshots of the VOX look fixes (playtest 0.7.16 items 11-14: guard arms, the arm limit of the folded arms, the held tools, the bell) without an oracle
capture: the synthetic worlds `ents` (flat grass) and `voxbells` of tools/screens/build_world.py, rendered by `mc-client --scene --screenshot` through bgproc (a
background window, MC_NO_FOCUS=1, one game session at a time).

    python -I tools/scripts/voxlook_shots.py OUTDIR --exe path/to/mc-client.exe --tag before|after [--renderer vulkan|gl] [--views guards,babies,...]

One PNG per view: OUTDIR/<tag>_<view>_<renderer>.png. Views: guards_front, guards_side, guard_close_a / _b (the guards' arms), adults_music, babies_music (the arm limit: celebrate,
ring, surrender, throw), items_a, items_b, items_c (the professions' held items), bells_floor, bells_hang, bells_wall (the forms of the bell with the selection
box drawn; `bp_vox_blocks` on)."""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCRATCH = Path("D:/mc-offload/scratch/agent-ae770fe7d7f2d1763")

PROF = {"unemployed": 0, "farmer": 1, "fisherman": 2, "shepherd": 3, "fletcher": 4, "librarian": 5, "cartographer": 6, "cleric": 7, "armorer": 8, "weaponsmith": 9,
        "toolsmith": 10, "butcher": 11, "leatherworker": 12, "mason": 13, "guard": 15}
# the 1.6.4 family (the texture): farmer 0, librarian 1, priest 2, smith 3, butcher 4
FAMILY = {"farmer": 0, "fisherman": 0, "shepherd": 0, "fletcher": 4, "librarian": 1, "cartographer": 1, "cleric": 2, "armorer": 3, "weaponsmith": 3, "toolsmith": 3,
          "butcher": 4, "leatherworker": 4, "mason": 3, "guard": 3}
HELD = {"farmer": 292, "fisherman": 346, "shepherd": 359, "fletcher": 262, "librarian": 340, "cartographer": 395, "cleric": 373, "armorer": 265, "weaponsmith": 267,
        "toolsmith": 257, "butcher": 319, "leatherworker": 334, "mason": 336}


def meta(prof, level=1, rank=0):
    return PROF[prof] | (level << 8) | (rank << 14)


def row(x0, step, z, specs):
    """Entity lines `e<k>=villager x 4 z yaw=...` for specs (dicts of extra keys), left to right."""
    out = []
    for k, sp in enumerate(specs):
        sp = dict(sp)
        yaw = sp.pop("yaw", 180)
        out.append(f"e{k + 1}=villager {x0 + k * step:.2f} 4 {z} yaw={yaw} head={yaw} " + " ".join(f"{a}={b}" for a, b in sp.items()))
    return out


def item_spec(prof):
    return {"profession": FAMILY[prof], "vox": meta(prof), "voxact": 0, "held": HELD[prof]}


def guard(**kw):
    sp = {"profession": 3, "vox": meta("guard", 2)}
    sp.update(kw)
    return sp


def music(act, baby, prof="unemployed", **kw):
    sp = {"profession": 0, "vox": meta(prof), "voxact": act, "ticks": 5}
    if baby:
        sp["age"] = -24000
    sp.update(kw)
    return sp


# view -> (world, camera (x, y, z, yaw, pitch), entity lines, extra scene lines)
ZE = 28.5
VIEWS = {
    "guards_front": ("ents", (16.5, 5.3, 25.3, 0, 8), row(14.0, 1.3, ZE, [
        guard(vox=meta("guard", 2, 1)),
        guard(held=267),
        guard(held=267, helmet=306, chest=307, legs=308, boots=309, vox=meta("guard", 2, 3)),
        guard(helmet=310, chest=311, legs=312, boots=313, vox=meta("guard", 2, 2)),
        guard(held=267, helmet=306, chest=307, attack=0.5),
    ]), []),
    "guards_side": ("ents", (16.5, 5.3, 25.3, 0, 8), row(14.0, 1.3, ZE, [
        guard(held=267, yaw=90),
        guard(held=267, helmet=306, chest=307, legs=308, yaw=90, vox=meta("guard", 2, 1)),
        guard(helmet=310, chest=311, legs=312, yaw=90),
        guard(held=261, helmet=298, chest=299, yaw=135),
    ]), []),
    # close-ups of the arms: armour boots only (the separate arms by the sides) turned 25 degrees; a sword guard turned 60 degrees, a baby celebrating from the front
    "guard_close_a": ("ents", (16.5, 5.0, 25.4, 0, 8), row(16.5, 1.0, ZE, [guard(boots=313, yaw=155)]), []),
    "guard_close_b": ("ents", (16.5, 5.0, 25.4, 0, 8), row(16.5, 1.0, ZE, [guard(held=267, boots=313, yaw=120)]), []),
    "baby_close": ("ents", (16.5, 4.6, 26.2, 0, 6), row(16.5, 1.0, ZE, [music(7, True)]), []),
    "adults_music": ("ents", (16.5, 5.6, 25.0, 0, 6), row(13.9, 1.2, ZE, [music(7, False), music(9, False), music(11, False), music(10, False), music(6, False)]), []),
    "babies_music": ("ents", (16.5, 4.9, 26.3, 0, 8), row(14.3, 0.9, ZE, [music(7, True), music(9, True), music(11, True), music(10, True), music(6, True)]), []),
    "babies_music_side": ("ents", (16.5, 4.9, 26.3, 0, 8), row(14.3, 0.9, ZE, [music(7, True, yaw=90), music(9, True, yaw=90), music(11, True, yaw=90), music(7, True, yaw=135)]), []),
    "items_a": ("ents", (16.5, 5.2, 25.3, 0, 8), row(14.4, 1.2, ZE, [item_spec(p) for p in ("farmer", "fisherman", "toolsmith", "weaponsmith")]), []),
    # the other tools a villager can be given (a stone axe, a shovel, the shears, a stick) from the front and the side
    "tools_extra": ("ents", (16.5, 5.2, 25.3, 0, 8), row(14.4, 1.2, ZE, [dict(item_spec("farmer"), held=h) for h in (258, 256, 359, 280)]), []),
    "tools_extra_side": ("ents", (16.5, 5.2, 25.3, 0, 8), row(14.4, 1.2, ZE, [dict(item_spec("farmer"), held=h, yaw=90) for h in (258, 256, 359, 280)]), []),
    "items_b": ("ents", (16.5, 5.2, 25.3, 0, 8), row(14.4, 1.2, ZE, [item_spec(p) for p in ("armorer", "shepherd", "fletcher", "librarian")]), []),
    "items_c": ("ents", (16.5, 5.2, 25.3, 0, 8), row(14.4, 1.2, ZE, [item_spec(p) for p in ("cartographer", "cleric", "butcher", "leatherworker", "mason")]), []),
    "items_side": ("ents", (16.5, 5.2, 25.3, 0, 8), row(14.4, 1.2, ZE, [dict(item_spec(p), yaw=90) for p in ("farmer", "fisherman", "toolsmith", "weaponsmith")]), []),
}
# the bells: the camera in front of each bell, level with the middle of the lifted model (y 4.45), the outline of what the crosshair is on drawn
for name, xs in (("floor", [8]), ("hang", [10, 12]), ("wall", [14, 17])):
    for bx in xs:
        VIEWS[f"bells_{name}_{bx}"] = ("voxbells", (bx + 0.5, 4.45, 18.3, 0, 0), [], ["outline=1"])
VIEWS["bells_row"] = ("voxbells", (13.0, 5.0, 14.0, 0, 8), [], [])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--views", default=",".join(VIEWS))
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for view in a.views.split(","):
        world, (x, y, z, yaw, pitch), ents, extra = VIEWS[view]
        game = SCRATCH / f"game_{a.tag}" / view
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), world, str(game / "saves" / "scene")], check=True)
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        lines = [f"seed=1", f"x={x}", f"y={y}", f"z={z}", f"yaw={yaw}", f"pitch={pitch}", "time=6000", "weather=clear", "wait=60"] + extra + ents
        scene.write_text("\n".join(lines) + "\n", encoding="utf-8")
        png_out = out / f"{a.tag}_{view}_{a.renderer}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        if world == "voxbells":
            env.update({"MC_OPT_BACKPORTS": "on", "MC_OPT_BP_VOX_BLOCKS": "on"})
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (SCRATCH / f"{a.tag}_{view}.log").write_text(r.stdout or "", encoding="utf-8")
        print(view, a.tag, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
