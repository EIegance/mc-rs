# CROSSROADS `lowend-upscaler`: which upscaler is the Vulkan default for Render Scale

Choices: Nearest, Bilinear (today's default), Sharp Bilinear, FSR 1, TAAU. Detail and numbers: `docs/decisions/pending/lowend-4-fsr.md`.

**Screenshots** (`.gib/new-screens/fsr/`, not in git; regenerate: `python -I tools/scripts/vk_fsr_shots.py --scales 50,75 --zoom 5 --crop leaves:xlow_taau_trees:1010,296,1105,349 --crop bush:xlow_taau_trees:760,540,855,593 --crop hill:xlow_taau_trees:880,380,975,433`, needs a client built with `--features vulkan`):
- whole frames `<scene>_<scale>_<ref|nearest|bilinear|sharp|fsr|taau>.png` for the scenes `xlow_taau_trees`, `xlow_taau_mobs`, `xlow_taau_water`, `xlow_scale50_hand` at 50 and 75 %;
- crops, left to right native, bilinear, sharp, FSR 1, TAAU (5x): `xlow_taau_trees_{50,75}_{leaves,bush,hill}.png`.

**Reading them.** Nearest is blocky and shimmers. Bilinear is soft. Sharp Bilinear is bilinear with a light edge lift. FSR 1 has the crispest edges and the most texture contrast of the spatial ones, with no halo. TAAU is closest to native on a still picture but is the only one with history (it needs motion handling, and its flicker and softness while panning are in `aa-2-taau.md`). rms against the native picture (lower is closer; it favours blur): trees 50 %: nearest 12.6, bilinear 10.7, sharp 10.8, FSR 11.6, TAAU 8.5.

**Cost** (GPU ms of the upscale pass at 1080p on a 4060 Ti, noisy, ratios only): bilinear 0.019, sharp 0.029, FSR 0.103 (EASU 0.075 + RCAS 0.028), TAAU 0.182.

**Recommendation.** Keep `bilinear` as the default until the user looks (off stays main's frame). If a crisp spatial default is wanted: FSR 1 at sharpness 50 (also the cheapest choice with no ghosting); TAAU when the cost of its fixed pass and its motion limits are acceptable.
