"""The look gate of the bindless entity batches (slice N1c, docs/CLIENT_PERF_VULKAN.md 6.4): every scene is drawn by the Vulkan renderer three ways and
the pictures are compared byte for byte:

    ref       a reference build (`--ref-exe`, the N1b build of main): the per-texture batches that N1c must not change
    baseline  this build with `vk_tier=baseline`
    modern    this build with `vk_tier=modern` (the bindless table + indirect draws), with the Khronos validation layer when `--validation`

    python -I tools/scripts/n1c_look.py --ref-exe EXE [--exe EXE] [--validation] [--all | SCENE...]

The picture of a scene is a PNG (the screenshot the client writes); two PNGs of the same pixels are the same bytes, so `filecmp` is the test, and a
difference is measured (`screendiff.compare`). The modern run's log must say `tier: modern` (else the scene proved nothing about the modern path) and,
with `--validation`, `0 errors, 0 warnings`. Prints one line per scene and a last line `N1C LOOK OK` when every scene is identical on both tiers and
clean; exit status 1 otherwise. The validation layer is found by `VK_LAYER_PATH` (the PC's conda copy, see the vk5 note).
"""
import argparse
import filecmp
import os
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import n1_look  # noqa: E402
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402
import vk_look  # noqa: E402


def render(name, exe, tier, validation, tag):
    """Renders `name` on the Vulkan renderer with `vk_tier=tier`; returns (png copy, log)."""
    if tier:
        os.environ["MC_GFX_VK_TIER"] = tier
    else:
        os.environ.pop("MC_GFX_VK_TIER", None)
    os.environ.pop("MC_GFX_ENTITY_PATH", None)
    png, log = vk_look.render(name, exe, "vulkan", validation)
    dst = png.with_name(f"n1c_{tag}.png")
    shutil.copyfile(png, dst)
    return dst, log


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*")
    ap.add_argument("--exe", default=None, help="this build (default: target/release)")
    ap.add_argument("--ref-exe", required=True, help="the reference build (N1b)")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--validation", action="store_true")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else vk_look.exe_default()
    ref_exe = Path(a.ref_exe)
    names = a.scenes or n1_look.scene_names(a.all)
    bad, done, not_modern = [], 0, []
    print(f"{'scene':22} {'ref=base':>9} {'ref=modern':>10}  validation", flush=True)
    for name in names:
        try:
            ref, _ = render(name, ref_exe, None, False, "ref")
            base, _ = render(name, exe, "baseline", False, "baseline")
            modern, log = render(name, exe, "modern", a.validation, "modern")
        except SystemExit as e:
            print(f"{name:22} skipped: {e}", flush=True)
            continue
        done += 1
        same_base = filecmp.cmp(ref, base, shallow=False)
        same_modern = filecmp.cmp(ref, modern, shallow=False)
        v = vk_look.validation_counts(log) if a.validation else None
        vtext = "-" if v is None else f"{v[0]} errors, {v[1]} warnings"
        ok = same_base and same_modern and (not a.validation or v == (0, 0))
        extra = ""
        if not same_modern:
            r = screendiff.compare(ref, modern, screens.RUN / name / "diff_n1c.png", 0, screens.masks_of(name))
            extra = f"  modern differs: {r['mismatch']:.3f} % of pixels, max {r['max']}"
        if "tier: modern" not in log:
            not_modern.append(name)
            extra += "  (the modern tier did not start)"
        print(f"{name:22} {str(same_base):>9} {str(same_modern):>10}  {vtext}{extra}", flush=True)
        if not ok:
            bad.append(name)
    print(f"{done} scenes; identical to the reference on both tiers and clean: {done - len(bad)}")
    if not_modern:
        print("the modern tier did not start in:", ", ".join(not_modern))
    if bad or not_modern or not done:
        print("N1C LOOK FAILED:", ", ".join(bad))
        return 1
    print("N1C LOOK OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
