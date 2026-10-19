"""The Vulkan look gate (docs/CLIENT_PERF_VULKAN.md 6.4, first version for VK6): render scenes with the Rust client on the Vulkan renderer
and compare them with the vanilla goldens of the screenshot oracle.

    python -I tools/scripts/vk_look.py [--exe EXE] [--validation] [--worst N] [--out DIR] [--gl] SCENE...

For each scene: the client runs with `MC_GFX_RENDERER=vulkan` (`--gl`: the GL renderer, for the reference row) through screens.py's
`render_rust` (so the world, options and masks are the oracle's), the picture is kept as `run/screens/<scene>/rust_vulkan.png`, and
compared with `oracle/golden/screens/<scene>/vanilla.png`. Printed per scene:
  mismatch  % of pixels that differ at all (the same measure as `screens.py diff`)
  mean      mean absolute channel difference
  drawn     % of pixels the Vulkan frame drew (anything but its own corner colour = the clear colour): the share of the frame the
            emulator has contributed. Until the native terrain (VK9) the world is not there, so a scene with a world behind its GUI
            differs wherever that world is; a full-screen GUI (the statistics screens) is the strict case.
  inside    % of the *drawn* pixels that differ: how well what Vulkan drew matches vanilla
  big       the largest cluster of differing pixels (screendiff.clusters)
With `--validation` the client runs the Khronos layer (`MC_VK_VALIDATION=1`) and the `[render-vk] validation: N errors, M warnings`
line of its log is parsed: any error or warning fails the scene. The `--worst N` scenes (by mismatch) get a side-by-side PNG (vanilla |
Vulkan | diff) in `--out` (default docs/reports/vk-choices/vk6-gui).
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


def exe_default():
    return s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")


def render(name, exe, renderer, validation):
    """Renders the scene; returns (png path, log text)."""
    os.environ["MC_GFX_RENDERER"] = renderer
    if validation:
        os.environ["MC_VK_VALIDATION"] = "1"
    else:
        os.environ.pop("MC_VK_VALIDATION", None)
    screens.render_rust(name, exe)
    run = screens.RUN / name
    dst = run / f"rust_{renderer}.png"
    shutil.copyfile(run / "rust.png", dst)
    log = (run / "rust.log").read_text(encoding="utf-8", errors="replace")
    return dst, log


def drawn_stats(vk_png, gold_png):
    """(share of pixels the Vulkan frame drew, share of those that differ from vanilla), by the frame's corner colour."""
    w, h, vk = screendiff.read_png(vk_png)
    _, _, gold = screendiff.read_png(gold_png)
    clear = bytes(vk[0:3])
    drawn = bad = 0
    for p in range(w * h):
        o = p * 3
        if bytes(vk[o:o + 3]) != clear:
            drawn += 1
            if vk[o:o + 3] != gold[o:o + 3]:
                bad += 1
    return 100.0 * drawn / (w * h), (100.0 * bad / drawn if drawn else 0.0)


def side_by_side(gold_png, vk_png, diff_png, out):
    wa, ha, a = screendiff.read_png(gold_png)
    _, _, b = screendiff.read_png(vk_png)
    _, _, c = screendiff.read_png(diff_png)
    rows = []
    for y in range(ha):
        rows.append(bytes(a[y * wa * 3:(y + 1) * wa * 3]) + bytes(b[y * wa * 3:(y + 1) * wa * 3]) + bytes(c[y * wa * 3:(y + 1) * wa * 3]))
    screendiff.write_png(out, wa * 3, ha, b"".join(rows))


def validation_counts(log):
    m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", log)
    return (int(m[-1][0]), int(m[-1][1])) if m else None


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="+")
    ap.add_argument("--exe", default=None)
    ap.add_argument("--gl", action="store_true", help="render with the GL renderer (the reference row)")
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--worst", type=int, default=3)
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "vk6-gui"))
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else exe_default()
    renderer = "gl" if a.gl else "vulkan"
    rows, bad_validation = [], []
    print(f"{'scene':22} {'mismatch %':>10} {'mean':>7} {'drawn %':>8} {'inside %':>9} {'big':>8}  validation")
    for name in a.scenes:
        try:
            png, log = render(name, exe, renderer, a.validation and renderer == "vulkan")
        except SystemExit as e:  # no oracle capture here (the goldens are per machine), or the client gave no picture
            print(f"{name:22} skipped: {e}", flush=True)
            continue
        gold = screens.gold_dir(name) / "vanilla.png"
        diff = screens.RUN / name / f"diff_{renderer}.png"
        r = screendiff.compare(gold, png, diff, 0, screens.masks_of(name))
        drawn, inside = drawn_stats(png, gold)
        v = validation_counts(log) if a.validation else None
        vtext = "-" if v is None else f"{v[0]} errors, {v[1]} warnings"
        if a.validation and renderer == "vulkan" and v != (0, 0):
            bad_validation.append(name)
        big = r["boxes"][0][4] if r["boxes"] else 0
        print(f"{name:22} {r['mismatch']:10.3f} {r['mean']:7.3f} {drawn:8.2f} {inside:9.2f} {big:8}  {vtext}", flush=True)
        rows.append((r["mismatch"], name, gold, png, diff))
    out = Path(a.out)
    for _, name, gold, png, diff in sorted(rows, reverse=True)[: a.worst]:
        dst = out / f"{name}_{renderer}.png"
        out.mkdir(parents=True, exist_ok=True)
        side_by_side(gold, png, diff, dst)
        print(f"side by side (vanilla | {renderer} | diff): {dst}")
    if bad_validation:
        print("VALIDATION FAILED:", ", ".join(bad_validation))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
