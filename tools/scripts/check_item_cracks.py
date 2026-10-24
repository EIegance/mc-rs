"""The crack count of the Item Model Fix (GFXFIX-1): held and dropped items at grazing angles, the Rust client with the option off and on.

    python -I tools/scripts/check_item_cracks.py [--build] [--keep | --reuse] [-v] [-j N] [--shots DIR]

For every view a Rust-only scene is rendered three times: without the item (the background), with the item and `item_model_fix=off`, and with
it on. The item's pixels are the ones that differ from the background (by more than the sky's own drift). A SLIT PIXEL of a frame is a background
pixel whose left and right neighbours, or upper and lower neighbours, are both item pixels: a thin line of what is behind the item showing through
it. Some are the item's own (the point of a wedge-shaped notch in the silhouette, a hole of the sprite) and are the same with the option on and
off. The others are what the fix is about: CLOSED = a slit pixel of the off frame that is no slit pixel of the on frame (the fix filled it),
OPENED = the other way round. The views must close slit pixels (the sum over all of them is above 0) and open few: OPENED may not exceed 50 %
of CLOSED, and no view may open more than 8 (an edge pixel that flips by the sub-pixel move of a wall can show one: the thin parts of shears). Ends with `ITEMCRACKS OK` (exit 0) or `ITEMCRACKS FAILED: <why>`.
`--shots DIR` also copies, per view, the off and the on frame there (the user's before / after pictures).
Scenes are written to a scratch folder (not tools/screens/scenes); the world is the saved world of the `hand_sword` oracle scene.
"""
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402
import testpar  # noqa: E402

WORLD = """world=ents_torch
seed=1
x=16.5
y=5.62
z=-1.0
yaw=0
pitch=-35
time=6000
weather=clear
wait=60
opt.clouds=false
"""

# (name, scene lines of the item, has no holes of its own). Held: the swing angle turns the item; dropped: `age` turns it (the spin is age / 20 rad).
VIEWS = []
for item, name, solid in ((276, "sword", True), (280, "stick", True), (261, "bow", True), (359, "shears", False), (325, "bucket", False)):
    for swing in (0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8):
        VIEWS.append((f"held_{name}_{swing:.1f}", f"hand={item}\nswing={swing}\n", solid))
for item, name, solid in ((276, "sword", True), (280, "stick", True), (359, "shears", False)):
    for age in (0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110):
        VIEWS.append((f"drop_{name}_{age}", f"e1=item 16.5 7.0 1.5 id={item} count=1 age={age} hover=0.0\n", solid))


def background_of(frame):
    """The frame of a view without the item."""
    return frame


def cracks(bg, img, w, h):
    """(item pixels, the crack pixels) of `img` against the item-free frame `bg` (both RGB bytes, w x h)."""
    item = bytearray(w * h)
    for i in range(w * h):
        # (the sky and the clouds drift by a level or two between two runs: an item pixel is one that differs by more)
        if max(abs(img[i * 3 + k] - bg[i * 3 + k]) for k in range(3)) > 12:
            item[i] = 1
    n = sum(item)
    pts = []
    for y in range(1, h - 1):
        for x in range(1, w - 1):
            i = y * w + x
            if item[i]:
                continue
            if (item[i - 1] and item[i + 1]) or (item[i - w] and item[i + w]):
                pts.append((x, y))
    return n, pts


def side_by_side(off, on, w, h, cx, cy, k=12, half=(24, 16)):
    """The box of `half` texels... pixels round (cx, cy) of both frames, `k` times enlarged, the off frame on the left and the on frame on the right."""
    x0, y0 = max(0, min(w - 2 * half[0], cx - half[0])), max(0, min(h - 2 * half[1], cy - half[1]))
    cw, ch, gap = 2 * half[0] * k, 2 * half[1] * k, 8
    out = bytearray(b"\x20\x20\x20" * ((cw * 2 + gap) * ch))
    for n, img in enumerate((off, on)):
        for y in range(2 * half[1]):
            for x in range(2 * half[0]):
                px = img[((y0 + y) * w + x0 + x) * 3:((y0 + y) * w + x0 + x) * 3 + 3]
                for dy in range(k):
                    row = (y * k + dy) * (cw * 2 + gap) + n * (cw + gap) + x * k
                    for dx in range(k):
                        out[(row + dx) * 3:(row + dx) * 3 + 3] = px
    return cw * 2 + gap, ch, out


def scene_text(extra, mode):
    env = {"off": "env.MC_OPT_ITEM_MODEL_FIX=off\n", "on": "env.MC_OPT_ITEM_MODEL_FIX=on\n", "none": ""}[mode]
    return "golden=hand_sword\nrustonly=1\nwidth=1280\nheight=720\n" + env + WORLD + (extra if mode != "none" else "")


def main(argv):
    shots = None
    jobs = 3
    if "--shots" in argv:
        i = argv.index("--shots")
        shots = Path(argv[i + 1])
        shots.mkdir(parents=True, exist_ok=True)
    if "-j" in argv:
        jobs = int(argv[argv.index("-j") + 1])
    env = testpar.cargo_env()
    if "--build" in argv:
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=s.ROOT, env=env, check=True)
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    tmp = Path(tempfile.mkdtemp(prefix="itemcracks-"))
    screens.SCENES = tmp
    jobs_list = []
    for name, extra, _ in VIEWS:
        for mode in ("none", "off", "on"):
            scene = f"crk_{name}_{mode}"
            (tmp / f"{scene}.txt").write_text(scene_text(extra, mode), encoding="utf-8", newline="\n")
            jobs_list.append(scene)
    try:
        if "--reuse" not in argv:  # (--reuse: the frames of an earlier --keep run)
            with ThreadPoolExecutor(jobs) as ex:
                for f in [ex.submit(screens.render_rust, n, exe) for n in jobs_list]:
                    f.result()
        closed_all = opened_all = 0
        failed = []
        print(f"{'view':24} {'item px':>8} {'slit off':>9} {'slit on':>8} {'closed':>7} {'opened':>7}")
        for name, _, _ in VIEWS:
            frames = {}
            for mode in ("none", "off", "on"):
                w, h, rgb = screendiff.read_png(screens.RUN / f"crk_{name}_{mode}" / "rust.png")
                frames[mode] = rgb
            n_off, p_off = cracks(frames["none"], frames["off"], w, h)
            n_on, p_on = cracks(frames["none"], frames["on"], w, h)
            closed, opened = sorted(set(p_off) - set(p_on)), sorted(set(p_on) - set(p_off))
            closed_all += len(closed)
            opened_all += len(opened)
            print(f"{name:24} {n_off:8} {len(p_off):9} {len(p_on):8} {len(closed):7} {len(opened):7}")
            if "-v" in argv:
                print(f"    closed {closed[:8]}  opened {opened[:8]}")
            if n_off == 0 or n_on == 0:
                failed.append(f"{name}: the item is not on screen")
            if len(opened) > 8:
                failed.append(f"{name}: the fix opens {len(opened)} slit pixels")
            if shots is not None:
                shutil.copy(screens.RUN / f"crk_{name}_off" / "rust.png", shots / f"{name}_off.png")
                shutil.copy(screens.RUN / f"crk_{name}_on" / "rust.png", shots / f"{name}_on.png")
                for i, (cx, cy) in enumerate(closed[:3]):  # the closed pixels: off on the left, on on the right
                    cw, ch, rgb = side_by_side(frames["off"], frames["on"], w, h, cx, cy)
                    screendiff.write_png(shots / f"{name}_closed{i}_off_left_on_right.png", cw, ch, rgb)
        print(f"slit pixels: {closed_all} closed by the fix, {opened_all} opened")
        if closed_all == 0:
            failed.append("the fix closes no slit pixel: the views do not show the gaps")
        if opened_all * 2 > closed_all:
            failed.append(f"the fix opens {opened_all} slit pixels against {closed_all} closed")
        if failed:
            print("ITEMCRACKS FAILED: " + "; ".join(failed))
            return 1
        print("ITEMCRACKS OK")
        return 0
    finally:
        for n in jobs_list if "--keep" not in argv and "--reuse" not in argv else []:
            shutil.rmtree(screens.RUN / n, ignore_errors=True)
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
