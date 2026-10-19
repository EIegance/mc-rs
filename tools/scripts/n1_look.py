"""The look gate of the native entities (slice N1, docs/CLIENT_PERF_VULKAN.md 6.4): every scene is drawn by the Vulkan renderer twice, with
`entity_path=emulated` (every model part a display list through the fixed-function emulator) and `entity_path=native` (instanced parts), and
both pictures are compared with the vanilla golden and with each other.

    python -I tools/scripts/n1_look.py [--exe EXE] [--validation] [--worst N] [--out DIR] [--all | SCENE...]

Printed per scene (mismatch = % of pixels that differ at all, mean = mean absolute channel difference, max = largest channel difference):
  emu / nat   native / emulated against the vanilla golden: how far each path is from the original
  n-vs-e      native against emulated: what the instanced path changed (the number that matters; 0 = the same picture)
  max, big    the largest channel difference between the two Vulkan paths, and the largest cluster of differing pixels
With `--validation` the native run uses the Khronos layer and its `[render-vk] validation: N errors, M warnings` line must read 0 / 0.
The `--worst N` scenes by native-vs-emulated mismatch (then by native-vs-vanilla) get a side-by-side PNG in `--out`
(vanilla | emulated | native | native-vs-emulated difference, brightened x16).
Without scene names the entity classes are used (ents_*, occl_zoo*, nametag*, ride*, horse*, skull*, sign*, chest*, carts*, arrow*, fish*, hand*,
blocks*: every scene with a model part in it); `--all` takes every scene.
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
import vk_look  # noqa: E402

CLASSES = ("ents_", "occl_zoo", "nametag", "ride_", "horse", "skull", "sign_", "chest", "carts", "arrow", "fish", "hand_", "stats_", "ach_", "mob", "zoo")


def scene_names(all_scenes):
    names = sorted(p.stem for p in screens.SCENES.glob("*.txt")
                   if "simlive=" not in p.read_text(encoding="utf-8") and "rustonly=" not in p.read_text(encoding="utf-8")
                   and (screens.gold_dir(p.stem) / "vanilla.png").exists())
    return names if all_scenes else [n for n in names if n.startswith(CLASSES)]


def render(name, exe, path, validation):
    """Renders `name` on the Vulkan renderer with the given entity path; returns (png, log)."""
    os.environ["MC_GFX_ENTITY_PATH"] = path
    png, log = vk_look.render(name, exe, "vulkan", validation)
    dst = png.with_name(f"rust_vulkan_{path}.png")
    shutil.copyfile(png, dst)
    return dst, log


def brighten(rgb, factor=16):
    return bytes(min(255, c * factor) for c in rgb)


def side_by_side(gold, emu, nat, out):
    w, h, g = screendiff.read_png(gold)
    _, _, e = screendiff.read_png(emu)
    _, _, n = screendiff.read_png(nat)
    d = bytes(abs(a - b) for a, b in zip(e, n))
    d = brighten(d)
    rows = []
    for y in range(h):
        sl = slice(y * w * 3, (y + 1) * w * 3)
        rows.append(bytes(g[sl]) + bytes(e[sl]) + bytes(n[sl]) + d[sl])
    screendiff.write_png(out, w * 4, h, b"".join(rows))


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*")
    ap.add_argument("--exe", default=None)
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--worst", type=int, default=5)
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "n1-entities"))
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else vk_look.exe_default()
    names = a.scenes or scene_names(a.all)
    rows, bad_validation = [], []
    print(f"{'scene':22} {'emu %':>7} {'nat %':>7} | {'n-vs-e %':>8} {'mean':>7} {'max':>4} {'big':>7}  validation", flush=True)
    for name in names:
        try:
            emu, _ = render(name, exe, "emulated", False)
            nat, log = render(name, exe, "native", a.validation)
        except SystemExit as e:
            print(f"{name:22} skipped: {e}", flush=True)
            continue
        gold = screens.gold_dir(name) / "vanilla.png"
        masks = screens.masks_of(name)
        run = screens.RUN / name
        r_emu = screendiff.compare(gold, emu, run / "diff_emu.png", 0, masks)
        r_nat = screendiff.compare(gold, nat, run / "diff_nat.png", 0, masks)
        r_ne = screendiff.compare(emu, nat, run / "diff_ne.png", 0, masks)
        v = vk_look.validation_counts(log) if a.validation else None
        vtext = "-" if v is None else f"{v[0]} errors, {v[1]} warnings"
        if a.validation and v != (0, 0):
            bad_validation.append(name)
        big = r_ne["boxes"][0][4] if r_ne["boxes"] else 0
        print(f"{name:22} {r_emu['mismatch']:7.3f} {r_nat['mismatch']:7.3f} | {r_ne['mismatch']:8.3f} {r_ne['mean']:7.4f} {r_ne['max']:4} {big:7}  {vtext}", flush=True)
        rows.append((r_ne["mismatch"], r_nat["mismatch"], name, gold, emu, nat, r_emu["mismatch"]))
    if rows:
        worst_n = max(r[0] for r in rows)
        print(f"{len(rows)} scenes; worst native-vs-emulated mismatch {worst_n:.3f} %; native worse than emulated (vs vanilla) in "
              f"{sum(1 for r in rows if r[1] > r[6])} scenes")
    out = Path(a.out)
    for _, _, name, gold, emu, nat, _ in sorted(rows, reverse=True)[: a.worst]:
        out.mkdir(parents=True, exist_ok=True)
        dst = out / f"{name}.png"
        side_by_side(gold, emu, nat, dst)
        print(f"side by side (vanilla | emulated | native | n-vs-e x16): {dst}")
    if bad_validation:
        print("VALIDATION FAILED:", ", ".join(bad_validation))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
