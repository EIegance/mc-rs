"""The look gate of the native Vulkan terrain (VK9, docs/CLIENT_PERF_VULKAN.md 6.4): render scenes with the Rust client's Vulkan terrain
into the offscreen target and compare the terrain pixels with the vanilla goldens of `screens.py`.

    python -I tools/scripts/vk9_terrain.py render [--exe EXE] [SCENE ...]   client with renderer=vulkan -> run/screens/<scene>/vk.png
    python -I tools/scripts/vk9_terrain.py diff [SCENE ...]                 per-scene numbers, side-by-side PNGs of the worst three
    python -I tools/scripts/vk9_terrain.py all [--exe EXE] [SCENE ...]      render + diff

Until the GL emulator exists (VK6 / VK7) the Vulkan frame holds nothing but the terrain: no sky, no entities, no GUI. The client is run
with `MC_VK_CLEAR=ff00ff`, so the pixels the terrain drew are the ones that are not magenta (`vk.png`), and only those are compared with the
golden's. Fully fogged terrain is drawn too (the fog colour is not the clear colour). The mask is eroded by one pixel, which leaves out the
terrain's silhouette against the sky (a different sub-pixel edge is no look difference).

Numbers per scene: the pixels compared, the mean absolute channel difference, the share of pixels over 16 and over 48 (largest channel
difference), and the largest 4-connected cluster of pixels over 48. The golden has what the Vulkan frame does not (the crosshair, the
hotbar, the hand): those pixels count as differences, so the figures are an upper bound.

Environment: VK_LAYER_PATH (the directory of VkLayer_khronos_validation) turns validation on (`MC_VK_VALIDATION=1`): the run is clean when the
client prints `[render-vk] validation: 0 errors, 0 warnings`.
"""
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

OUT = s.ROOT / "docs" / "reports" / "vk-choices" / "vk9-terrain"
MAGENTA = (255, 0, 255)
# scenes where translucent terrain covers the whole frame: a magenta clear would tint it, so the game's own clear colour is kept and every pixel counts
FULL_FRAME = {"view_water"}
DEFAULT_SCENES = ["plains", "forest", "explore", "water", "view_water", "occl_caves", "occl_glass", "occl_corner", "occl_window", "tnt_cave", "forest_noao", "water_noao"]


def render_vk(name, exe, validation):
    path, keys, opts = screens.load_scene(name)
    gold = screens.gold_dir(name)
    if not (gold / "world").exists():
        raise SystemExit(f"{name}: no oracle capture (run: screens.py oracle {name})")
    game = screens.RUN / name / "game-vk"
    if game.exists():
        shutil.rmtree(game)
    screens.write_options(game, opts)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    out = screens.RUN / name / "vk.png"
    if out.exists():
        out.unlink()
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path), "--screenshot", str(out),
           "--width", keys.get("width", "854"), "--height", keys.get("height", "480")]
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": "vulkan"}
    if name not in FULL_FRAME:
        env["MC_VK_CLEAR"] = "ff00ff"
    if validation:
        env["MC_VK_VALIDATION"] = "1"
    if "# offscreen" in (gold / "chunks.txt").read_text(encoding="utf-8"):
        env["MC_SCENE_FBO"] = "1"
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=900, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (screens.RUN / name / "vk.log").write_text(r.stdout, encoding="utf-8")
    if not out.exists():
        print(r.stdout[-3000:])
        raise SystemExit(f"{name}: no Vulkan render (exit {r.returncode})")
    m = re.search(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", r.stdout)
    used = "Vulkan renderer:" in r.stdout
    note = f"validation {m.group(1)} errors, {m.group(2)} warnings" if m else ("validation not on" if not validation else "NO validation line")
    print(f"{name:14} rendered {'(Vulkan)' if used else '(NOT VULKAN: fell back to GL)'} {note}", flush=True)
    return used


def largest_cluster(flags, w, h):
    """The size of the largest 4-connected set of True pixels."""
    seen = bytearray(w * h)
    best = 0
    for p0 in range(w * h):
        if not flags[p0] or seen[p0]:
            continue
        seen[p0] = 1
        stack, n = [p0], 0
        while stack:
            p = stack.pop()
            n += 1
            x = p % w
            for q in ((p - 1) if x > 0 else -1, (p + 1) if x < w - 1 else -1, p - w, p + w):
                if 0 <= q < w * h and flags[q] and not seen[q]:
                    seen[q] = 1
                    stack.append(q)
        best = max(best, n)
    return best


def diff_scene(name):
    gold = screens.gold_dir(name) / "vanilla.png"
    vk = screens.RUN / name / "vk.png"
    w, h, a = screendiff.read_png(gold)
    wb, hb, b = screendiff.read_png(vk)
    if (w, h) != (wb, hb):
        raise SystemExit(f"{name}: sizes differ {w}x{h} vs {wb}x{hb}")
    n = w * h
    drawn = bytearray(n)
    for p in range(n):
        o = p * 3
        drawn[p] = name in FULL_FRAME or (b[o], b[o + 1], b[o + 2]) != MAGENTA
    # erode by one pixel (4-neighbourhood)
    inner = bytearray(n)
    for y in range(1, h - 1):
        for x in range(1, w - 1):
            p = y * w + x
            if drawn[p] and drawn[p - 1] and drawn[p + 1] and drawn[p - w] and drawn[p + w]:
                inner[p] = 1
    cnt = sum(inner)
    total = over16 = over48 = 0
    big = bytearray(n)
    dm = bytearray(n * 3)
    for p in range(n):
        o = p * 3
        if not inner[p]:
            g = (a[o] + a[o + 1] + a[o + 2]) // 9
            dm[o] = dm[o + 1] = dm[o + 2] = g
            continue
        d = max(abs(a[o] - b[o]), abs(a[o + 1] - b[o + 1]), abs(a[o + 2] - b[o + 2]))
        total += abs(a[o] - b[o]) + abs(a[o + 1] - b[o + 1]) + abs(a[o + 2] - b[o + 2])
        if d > 16:
            over16 += 1
        if d > 48:
            over48 += 1
            big[p] = 1
        dm[o] = min(255, d * 4)
        dm[o + 1] = dm[o + 2] = 0 if d < 64 else min(255, d)
    cluster = largest_cluster(big, w, h) if over48 else 0
    r = {
        "name": name, "compared": cnt, "frame": n, "coverage": 100.0 * cnt / n, "mean": total / (3 * max(cnt, 1)),
        "over16": 100.0 * over16 / max(cnt, 1), "over48": 100.0 * over48 / max(cnt, 1), "cluster": cluster,
    }
    # side by side: golden | Vulkan (magenta where nothing was drawn) | difference
    sbs = bytearray()
    for y in range(h):
        sbs += a[y * w * 3:(y + 1) * w * 3] + b[y * w * 3:(y + 1) * w * 3] + dm[y * w * 3:(y + 1) * w * 3]
    OUT.mkdir(parents=True, exist_ok=True)
    r["png"] = OUT / f"{name}.png"
    screendiff.write_png(r["png"], 3 * w, h, bytes(sbs))
    return r


def main(argv):
    if not argv or argv[0] not in ("render", "diff", "all"):
        print(__doc__)
        return 2
    cmd, rest = argv[0], argv[1:]
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    if "--exe" in rest:
        i = rest.index("--exe")
        exe = Path(rest[i + 1])
        del rest[i:i + 2]
    names = rest or DEFAULT_SCENES
    if cmd in ("render", "all"):
        validation = bool(os.environ.get("VK_LAYER_PATH")) or os.name != "nt"
        not_vk = [n for n in names if not render_vk(n, exe, validation)]
        if not_vk:
            print(f"VK9 TERRAIN FAILED: not rendered by Vulkan: {', '.join(not_vk)}")
            return 1
    if cmd in ("diff", "all"):
        rows = [diff_scene(n) for n in names]
        print(f"{'scene':14} {'terrain px':>10} {'cover%':>7} {'mean':>6} {'>16 %':>7} {'>48 %':>7} {'cluster':>8}")
        for r in rows:
            print(f"{r['name']:14} {r['compared']:10d} {r['coverage']:7.1f} {r['mean']:6.2f} {r['over16']:7.3f} {r['over48']:7.3f} {r['cluster']:8d}")
        worst = sorted(rows, key=lambda r: (r["over48"], r["mean"]), reverse=True)[:3]
        print("worst three (golden | Vulkan | difference): " + ", ".join(str(r["png"]) for r in worst))
        (OUT / ".gitignore").write_text("*.png\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
