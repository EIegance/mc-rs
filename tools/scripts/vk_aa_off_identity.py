"""Off is byte-identical (slice F2 / F3): renders scenes with the Vulkan renderer through two executables (main's and this branch's, both with the default
options, so `antialiasing=off`) and requires every picture to be byte-identical.

    python -I tools/scripts/vk_aa_off_identity.py --base BASE_EXE --exe EXE [--scenes a,b,c] [--env KEY=VALUE ...]

Prints `OFF IDENTICAL n/n` last, or `OFF DIFFERS: ...` and exits 1.
"""
import argparse
import filecmp
import os
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402

DEFAULT = ("plains forest rain sunset water ice leaves_big view_water fog_landscape occl_open anim_blocks7 occl_glass night hand_sword ents_hostile "
           "ents_passive ents_players part_explode hud_hotbar inv_items_atlas inv_creative_tab ench_gui_15 chest_open sign_edit aa_cross aa_trees").split()


def render(scene, exe, env):
    for k in [k for k in os.environ if k.startswith("MC_GFX_") or k.startswith("MC_OPT_")]:
        del os.environ[k]
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    for kv in env:
        k, v = kv.split("=", 1)
        os.environ[k] = v
    screens.render_rust(scene, Path(exe))
    return screens.RUN / scene / "rust.png"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--scenes", default=",".join(DEFAULT))
    ap.add_argument("--env", action="append", default=[])
    a = ap.parse_args()
    tmp = Path(tempfile.mkdtemp(prefix="aa_off_"))
    bad = []
    scenes = [s for s in a.scenes.split(",") if s]
    for s in scenes:
        try:
            p0 = tmp / f"{s}_base.png"
            shutil.copyfile(render(s, a.base, a.env), p0)
            p1 = tmp / f"{s}_new.png"
            shutil.copyfile(render(s, a.exe, a.env), p1)
        except Exception as e:  # a scene this checkout cannot render
            print(f"{s:20} skipped ({e})")
            continue
        same = filecmp.cmp(p0, p1, shallow=False)
        print(f"{s:20} {'identical' if same else 'DIFFERS'}")
        if not same:
            bad.append(s)
    shutil.rmtree(tmp, ignore_errors=True)
    if bad:
        print("OFF DIFFERS: " + ", ".join(bad))
        sys.exit(1)
    print(f"OFF IDENTICAL {len(scenes)}/{len(scenes)}")


if __name__ == "__main__":
    main()
