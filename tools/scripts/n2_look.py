"""The look gate of the merged draws (slices N2 / N5, docs/CLIENT_PERF_VULKAN.md 6.1a / 6.4): every scene is drawn by the Vulkan renderer with the
native 2D and sky paths off and on, and the pictures are compared byte for byte.

    python -I tools/scripts/n2_look.py [--exe EXE] [-j N] [--validation] [--off KEY=V ...] [--on KEY=V ...] [--all | SCENE...]

    emulated   gui_path=emulated, sky_path=emulated: every GL call through the emulator, one draw per GL draw
    native     the defaults (gui_path=native, sky_path=native), with the Khronos validation layer when `--validation`

`--off` / `--on` replace the environment of a side (e.g. `--off MC_GFX_GUI_PATH=emulated --on MC_GFX_GUI_PATH=native` compares one option
only). The picture of a scene is a PNG (the screenshot the client writes); two PNGs of the same pixels are the same bytes, so `filecmp` is the
test, and a difference is measured (`screendiff.compare`). Scenes run `-j` at a time (each scene has its own run directory; the two sides of a
scene run one after the other). Without names: every scene with a vanilla golden (`--all` adds nothing; the list is printed). Prints one line
per scene and a last line `N2 LOOK OK n/n` when every scene is identical (and clean with `--validation`); exit status 1 otherwise.
"""
import argparse
import filecmp
import os
import re
import shutil
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

OFF = {"MC_GFX_GUI_PATH": "emulated", "MC_GFX_SKY_PATH": "emulated"}
ON = {"MC_GFX_GUI_PATH": "native", "MC_GFX_SKY_PATH": "native"}
CLEAR = ("MC_GFX_GUI_PATH", "MC_GFX_SKY_PATH", "MC_EMU_MERGE_DRAWS", "MC_EMU_MERGE_LISTS", "MC_VK_VALIDATION", "MC_EMU_PROFILE")
PRINT = threading.Lock()


def scene_names():
    return sorted(p.stem for p in screens.SCENES.glob("*.txt")
                  if "simlive=" not in p.read_text(encoding="utf-8") and "rustonly=" not in p.read_text(encoding="utf-8")
                  and (screens.gold_dir(p.stem) / "vanilla.png").exists())


def render(name, exe, env, tag):
    """`screens.render_rust` of `name` with `env` over the process environment (thread-safe: no global change). Returns (png, log)."""
    path, keys, opts = screens.load_scene(name)
    gold = screens.gold_dir(name)
    game = screens.RUN / name / "game"
    if game.exists():
        shutil.rmtree(game)
    screens.write_options(game, opts)
    if "packs" in keys:
        screens.scene_packs.build(game, keys["packs"].split(","))
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    for extra in ("particles.txt", "outline.txt"):
        if (gold / extra).exists():
            shutil.copy(gold / extra, game / extra)
    out = screens.RUN / name / f"n2_{tag}.png"
    if out.exists():
        out.unlink()
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path),
           "--screenshot", str(out), "--width", keys.get("width", "854"), "--height", keys.get("height", "480")]
    base = {k: v for k, v in os.environ.items() if k not in CLEAR}
    full = {**base, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": "vulkan", **env}
    if "# offscreen" in (gold / "chunks.txt").read_text(encoding="utf-8"):
        full["MC_SCENE_FBO"] = "1"
    r = bgproc.run_background(cmd, cwd=game, env=full, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (screens.RUN / name / f"n2_{tag}.log").write_text(r.stdout, encoding="utf-8")
    return (out if out.exists() else None), r.stdout


def validation_counts(log):
    m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", log)
    return (int(m[-1][0]), int(m[-1][1])) if m else None


def one(name, exe, off, on, validation):
    a, _ = render(name, exe, off, "off")
    b, log = render(name, exe, {**on, **({"MC_VK_VALIDATION": "1"} if validation else {})}, "on")
    if a is None or b is None:
        return name, False, "no render" + (" (off)" if a is None else "") + (" (on)" if b is None else "")
    same = filecmp.cmp(a, b, shallow=False)
    note = ""
    if not same:
        r = screendiff.compare(a, b, screens.RUN / name / "n2_diff.png")
        note = f"{r['mismatch']:.3f} % differ, max {r['max']}, boxes {r['boxes'][:3]}"
    ok = same
    if validation:
        v = validation_counts(log)
        note += f" validation {v}" if v else " validation: no line"
        ok = ok and v == (0, 0)
    if "merged draws: on" not in log and on.get("MC_GFX_GUI_PATH", "native") == "native":
        note += " (the log does not say the merged draws are on)"
        ok = False
    return name, ok, ("identical" if same else "DIFFERS ") + note


def kv(items):
    out = {}
    for it in items or []:
        k, v = it.split("=", 1)
        out[k] = v
    return out


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*")
    ap.add_argument("--exe", default=None)
    ap.add_argument("-j", type=int, default=3)
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--off", action="append")
    ap.add_argument("--on", action="append")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    off = kv(a.off) if a.off else OFF
    on = kv(a.on) if a.on else ON
    names = a.scenes or scene_names()
    bad = []
    done = 0
    with ThreadPoolExecutor(max(1, a.j)) as ex:
        for name, ok, note in ex.map(lambda n: one(n, exe, off, on, a.validation), names):
            done += 1
            with PRINT:
                print(f"{name:28} {note}", flush=True)
            if not ok:
                bad.append(name)
    if bad:
        print(f"N2 LOOK FAILED {len(bad)} of {done}: {' '.join(bad)}")
        return 1
    print(f"N2 LOOK OK {done}/{done}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
