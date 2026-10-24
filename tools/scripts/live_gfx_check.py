"""LIVE-GFX: a graphics option switched while the game runs draws what a fresh start with it draws (docs/decisions/pending/live-gfx.md).

    python -I tools/scripts/live_gfx_check.py [--exe EXE] [--validation] [--cases a,b] [--scenes x,y] [--list] [--out DIR] [--tolerance N]

Needs the PC's GPU (the Vulkan renderer, a build with `--features vulkan`). For every case and scene the Rust client renders the scene twice
through screens.py's `render_rust` (the oracle's world, options and size):

  live   starts with the option(s) at A (`MC_GFX_<KEY>=A`), and when the scene is ready `MC_SCENE_LIVE_GFX=<key>=B` edits the option(s) to B through
         `gfx_options::edit_many`, exactly what a click on the in-game Rust Graphics screen does; the picture is taken 12 frames and 4 ticks later
  fresh  starts with the option(s) at B (`MC_SCENE_LIVE_GFX=-`: the same waiting, no edit)

and the two pictures must be identical (`--tolerance N` allows N differing pixels). With `--validation` the Khronos layer runs and the live run must
report 0 errors and 0 warnings. A case runs both directions (A to B, then B to A). Prints one line per scene and `LIVE GFX OK` / `LIVE GFX FAILED`.
"""
import argparse
import os
import re
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

LAYER_DIR = Path("U:/mcwt/n1-vklayer/x/Library/bin")

ALL_NATIVE = {"terrain_path": ("native", "emulated"), "particle_path": ("native", "emulated"), "entity_path": ("native", "emulated"),
              "gui_path": ("native", "emulated"), "item_path": ("native", "emulated"), "sky_path": ("native", "emulated"),
              "gpu_culling": ("on", "off"), "emu_thread": ("off", "on"), "entity_indirect": ("on", "off"), "vk_dry_entities_sink": ("on", "off"), "vk_native_model_walk": ("on", "off")}

# name -> (options {key: (A, B)}, fixed options of both runs, scenes)
CASES = {
    "mipmaps": ({"mipmap_levels": ("0", "4")}, {}, ["mip_far", "mip_close", "forest"]),
    "mip_levels": ({"mipmap_levels": ("2", "4")}, {}, ["mip_far", "mip_close"]),
    "anisotropic": ({"anisotropic": ("off", "16")}, {"mipmap_levels": "4"}, ["mip_far", "mip_close"]),
    "slab_shading_fix": ({"slab_shading_fix": ("off", "on")}, {}, ["slabfix_ceiling", "slabfix_ceiling_wall", "slabfix_floor_room", "slabfix_stairs"]),
    "connected_textures": ({"connected_textures": ("off", "glass+panes")}, {}, ["ctm_glass_wall", "ctm_glass_floor", "ctm_pane_window", "ctm_bars_ring"]),
    "client_relight": ({"client_relight": ("off", "on")}, {}, ["relight_cave_a", "relight_cave_b"]),
    "terrain_path": ({"terrain_path": ("native", "emulated")}, {}, ["plains", "forest", "water", "vkd_clouds", "ents_items"]),
    "particle_path": ({"particle_path": ("native", "emulated")}, {}, ["part_smoke", "part_break", "part_tile", "part_misc"]),
    "entity_path": ({"entity_path": ("native", "emulated")}, {}, ["ents_hostile", "ents_items", "chest_open", "hand_sword", "n1_mobs"]),
    "gui_path": ({"gui_path": ("native", "emulated")}, {}, ["hud_hotbar", "xui_ext_hub", "inv_items_atlas", "stats_general", "ach_toast_mid"]),
    "item_path": ({"item_path": ("native", "emulated")}, {}, ["ents_items", "hand_sword", "n3_items", "n3_inv_blocks"]),
    "sky_path": ({"sky_path": ("native", "emulated")}, {}, ["vkd_sky", "vkd_clouds", "sunset", "night"]),
    "gpu_culling": ({"gpu_culling": ("on", "off")}, {}, ["plains", "forest", "mip_far"]),
    "emu_thread": ({"emu_thread": ("off", "on")}, {}, ["ents_hostile", "hud_hotbar", "part_smoke", "forest"]),
    "entity_indirect": ({"entity_indirect": ("on", "off")}, {"vk_tier": "modern"}, ["ents_hostile", "ents_items", "n1_mobs", "occl_zoo2"]),
    "vk_dry_entities_sink": ({"vk_dry_entities_sink": ("on", "off")}, {}, ["occl_caves", "occl_zoo2", "occl_chests", "occl_names"]),
    "vk_native_model_walk": ({"vk_native_model_walk": ("on", "off")}, {}, ["occl_open", "occl_zoo2", "n1_mobs", "ents_hostile"]),
    "all_paths": (ALL_NATIVE, {}, ["ents_items", "part_smoke", "hud_hotbar", "vkd_sky", "forest", "n3_items"]),
}


def render(scene, exe, renderer, start, fixed, live, validation):
    """Renders `scene` once; returns (png path, log text)."""
    if validation and "VK_LAYER_PATH" not in os.environ and LAYER_DIR.exists():
        os.environ["VK_LAYER_PATH"] = str(LAYER_DIR)
    for k in [k for k in os.environ if k.startswith("MC_GFX_") or k == "MC_SCENE_LIVE_GFX"]:
        del os.environ[k]
    os.environ["MC_GFX_RENDERER"] = renderer
    for k, v in {**fixed, **start}.items():
        os.environ["MC_GFX_" + k.upper()] = v
    os.environ["MC_SCENE_LIVE_GFX"] = live
    if validation and renderer == "vulkan":
        os.environ["MC_VK_VALIDATION"] = "1"
    else:
        os.environ.pop("MC_VK_VALIDATION", None)
    screens.render_rust(scene, Path(exe))
    run = screens.RUN / scene
    log = (run / "rust.log").read_text(encoding="utf-8", errors="replace")
    return run / "rust.png", log


def differing(a, b):
    wa, ha, pa = screendiff.read_png(a)
    wb, hb, pb = screendiff.read_png(b)
    if (wa, ha) != (wb, hb):
        return wa * ha
    return sum(1 for i in range(0, len(pa), 3) if pa[i:i + 3] != pb[i:i + 3])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--cases", default=",".join(CASES), help="comma separated: " + ", ".join(CASES))
    ap.add_argument("--scenes", default="", help="only these scenes of the cases")
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--tolerance", type=int, default=0)
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "live-gfx"))
    ap.add_argument("--list", action="store_true")
    a = ap.parse_args()
    if a.list:
        for name, (opts, fixed, scenes) in CASES.items():
            print(f"{name:18} {opts} {fixed} {scenes}")
        return 0
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    only = {x for x in a.scenes.split(",") if x}
    bad = ran = 0
    for case in [c for c in a.cases.split(",") if c]:
        opts, fixed, scenes = CASES[case]
        for scene in [x for x in scenes if not only or x in only]:
            for direction in ("forward", "back"):
                i = 0 if direction == "forward" else 1
                start = {k: v[i] for k, v in opts.items()}
                goal = {k: v[1 - i] for k, v in opts.items()}
                tag = f"{case}_{scene}_{direction}"
                live_png, live_log = render(scene, a.exe, a.renderer, start, fixed, ",".join(f"{k}={v}" for k, v in goal.items()), a.validation)
                shutil.copyfile(live_png, out / f"{tag}_live.png")
                fresh_png, fresh_log = render(scene, a.exe, a.renderer, goal, fixed, "-", a.validation)
                shutil.copyfile(fresh_png, out / f"{tag}_fresh.png")
                n = differing(out / f"{tag}_live.png", out / f"{tag}_fresh.png")
                notes = []
                if "live graphics change" not in live_log:
                    notes.append("the live edit never ran")
                if "panicked" in live_log:
                    notes.append("the live run panicked")
                if a.validation and a.renderer == "vulkan":
                    m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", live_log)
                    if not m or m[-1] != ("0", "0"):
                        notes.append(f"validation {m[-1] if m else 'no line'}")
                ok = n <= a.tolerance and not notes
                ran += 1
                bad += not ok
                print(f"{tag:58} {n:7} pixels differ  {'ok' if ok else 'FAILED'} {'; '.join(notes)}")
    print(f"LIVE GFX {'OK' if not bad else 'FAILED'} ({ran} runs, {bad} failed)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
