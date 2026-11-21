"""Screenshots of the World Studio's Atmosphere page and preview (ATM-5; docs/decisions/pending/atm-5.md).

    python -I tools/scripts/atm5_shots.py --exe MC_WORLD_STUDIO_EXE --out DIR [--only SUBSTR] [--delay SECONDS]

Every picture is one Studio run (the window in the background through bgproc: no focus) with MC_STUDIO_SHOT, MC_STUDIO_PAGE=atmosphere and a
MC_STUDIO_ATMOS spec (see `AtmosPage::apply_spec`): a preset is added, attached to a biome, and the preview starts in the test bed. `scale=N` makes every emitter N times
bigger (the presets' sprites are small specks of the game's particles.png; at 3 to 5 they read in a still picture).

  profile-spore       the profile editor (biomes, emitters, fog) with the preview of the spore forest at night
  emitter-spore       the emitter editor (look, sprite, colour over life) with the same preview
  ash-desert          the ash wasteland preset (grey flakes and a brown haze) on the desert
  swamp-mist          the swamp mist preset: the Simple haze in the preview
  biome-picker        a preset that has no biome yet: the picker of biomes (and regions) open next to the profile
  dusk-spore          the spore forest at dusk (13200): the picture follows the Time slider, the motes are drawn by the game's particle pass
  snow-border         the snow flurry on the ice plains, the fly camera two blocks before the border (the blend of the two biomes)
"""
import argparse
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

# the 3D view's spec: a fly camera on the ground (the page's "Stand in the biome" does the same after the bed is made)
SCENES = {
    "profile-spore": "preset=spore_forest;biome=Plains;time=18000;select=spore_forest;scale=3",
    "emitter-spore": "preset=spore_forest;biome=Plains;time=18000;select=spore_forest_spores;scale=3",
    "ash-desert": "preset=ash_wasteland;biome=Desert;time=6000;select=ash_wasteland;scale=5",
    "swamp-mist": "preset=swamp_mist;biome=Swampland;time=6000;select=swamp_mist;scale=4",
    "biome-picker": "preset=falling_leaves;select=falling_leaves;time=6000",
    "dusk-spore": "preset=spore_forest;biome=Plains;time=13200;select=spore_forest;scale=3",
    "snow-border": "preset=snow_flurry;biome=Ice Plains;time=6000;weather=snow;select=snow_flurry;border=2;scale=5",
}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--delay", type=float, default=30.0, help="seconds before the picture (the bed is made, the particles have filled the air)")
    ap.add_argument("--size", default="1600x900")
    ap.add_argument("--timeout", type=int, default=240)
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for name, spec in SCENES.items():
        if a.only and a.only not in name:
            continue
        png = out / f"{name}.png"
        png.unlink(missing_ok=True)
        env = dict(os.environ)
        env.update(
            MC_STUDIO_SHOT=str(png),
            MC_STUDIO_SHOT_DELAY=str(a.delay),
            MC_STUDIO_PAGE="atmosphere",
            MC_STUDIO_ATMOS=spec,
            MC_STUDIO_SIZE=a.size,
            MC_STUDIO_STATS="1",
        )
        t0 = time.time()
        p = bgproc.popen_background([a.exe], env=env)
        try:
            p.wait(timeout=a.timeout)
        except Exception:
            p.kill()
            print(f"{name}: timed out after {a.timeout}s", file=sys.stderr)
        print(f"{name}: {'ok' if png.exists() else 'NO PICTURE'} ({time.time() - t0:.0f}s) {png}")


if __name__ == "__main__":
    main()
