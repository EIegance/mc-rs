"""PT22-B2: pictures of glass and stone bricks under 4 blocks of water (scenes pt22_gw_*, the synthetic world ptwg) with the Vulkan client, for a set of option
variants (default = clear_glass_water on, translucent_sort on; `vanilla` = both off, the original's look).

    python -I tools/scripts/pt22_glass_water_shots.py --exe EXE --out DIR [--variants default,vanilla] [--scenes a_down,...]
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import vk_mip_shots  # noqa: E402

# the look options run at their defaults here (screens.py forces them off for its vanilla comparisons); a variant sets them itself
for _k in [k for k in screens.VANILLA_LOOK_ENV if k.startswith("MC_GFX_") or k == "MC_OPT_BACKPORTS"]:
    del screens.VANILLA_LOOK_ENV[_k]

VARIANTS = {
    "default": {},
    "vanilla": {"CLEAR_GLASS_WATER": "off", "TRANSLUCENT_SORT": "off"},
    "clearoff": {"CLEAR_GLASS_WATER": "off"},
    "sortoff": {"TRANSLUCENT_SORT": "off"},
    "lod": {},
}
# the backport blocks (stained glass and panes) and, for `lod`, the distant terrain are set outside the MC_GFX_ options
EXTRA_ENV = {"MC_OPT_BACKPORTS": "on", "MC_OPT_BP_STAINED_GLASS": "on"}
VARIANT_ENV = {"lod": {"MC_OPT_LOD": "on"}}
ALL = ["a_down", "b_pitch50", "c_side", "d_graze", "e_low_down", "f_in_glass", "g_in_brick", "h_in_wall", "i_in_down", "j_in_checker", "k_far_down", "l_over_down", "m_night", "n_side", "o_dusk_steep", "p_low25", "q_low12", "r_mid40"]


def ensure_world(scene):
    gold = screens.GOLD / scene
    if (gold / "world").exists() and (gold / "chunks.txt").exists():
        return
    shutil.rmtree(gold, ignore_errors=True)
    gold.mkdir(parents=True)
    world = "ptwg2" if scene.startswith(("pt22_gw_k", "pt22_gw_l", "pt22_gw_m", "pt22_gw_n", "pt22_gw_o", "pt22_gw_p", "pt22_gw_q", "pt22_gw_r")) else "ptwg"
    subprocess.run([sys.executable, "-I", str(screens.SRC / "build_world.py"), world, str(gold / "world")], check=True)
    (gold / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(-2, 5) for cz in range(-2, 5)), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--variants", default="default,vanilla")
    ap.add_argument("--scenes", default=",".join(ALL))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for n in a.scenes.split(","):
        scene = "pt22_gw_" + n
        ensure_world(scene)
        for v in a.variants.split(","):
            for k in ("MC_OPT_LOD",):
                os.environ.pop(k, None)
            os.environ.update(EXTRA_ENV)
            os.environ.update(VARIANT_ENV.get(v, {}))
            png, _ = vk_mip_shots.render(scene, a.exe, "vulkan", VARIANTS[v], False)
            dst = out / f"{n}_{v}.png"
            shutil.copyfile(png, dst)
            print(dst, flush=True)


if __name__ == "__main__":
    main()
