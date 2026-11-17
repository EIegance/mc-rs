"""HIRES-SHOT check (docs/decisions/pending/hires-shot.md): the `hires_a` scene drawn normally (1x) and by the High-Res Screenshot frame at 1x, 2x and 4x
(`MC_HIRES_AGES`), on the PC's GPU in the background (no focus). The big pictures are checked for their size (exactly scale x the window) and the 2x / 4x ones
are box-filtered down to the window's size and compared with the normal picture (mean absolute channel difference, 0..255).

    python -I tools/scripts/hires_shot_check.py --exe EXE --out DIR [--scales 1,2,4] [--size 1920x1080]

Prints the timings the client logged (`[hires] ...`). Pure Python (no Pillow). The synthetic world `ents` is built on first use.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

SCENE = "hires_a"


def ensure_world():
    gold = screens.GOLD / SCENE
    if (gold / "world").exists() and (gold / "chunks.txt").exists():
        return
    shutil.rmtree(gold, ignore_errors=True)
    gold.mkdir(parents=True)
    subprocess.run([sys.executable, "-I", str(screens.SRC / "build_world.py"), "ents", str(gold / "world")], check=True)
    chunks = [(cx, cz) for cx in range(-2, 4) for cz in range(-2, 4)]
    (gold / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx, cz in chunks), encoding="utf-8")


def box_down(rgb, w, h, k):
    """The picture (w x h, rgb bytes) filtered down by the whole factor k (a box)."""
    ow, oh = w // k, h // k
    out = bytearray(ow * oh * 3)
    n = k * k
    rows = [rgb[y * w * 3:(y + 1) * w * 3] for y in range(h)]
    for oy in range(oh):
        for c in range(3):
            acc = [0] * ow
            for dy in range(k):
                row = rows[oy * k + dy]
                for dx in range(k):
                    col = row[c + 3 * dx::3 * k][:ow]
                    acc = [a + b for a, b in zip(acc, col)]
            out[oy * ow * 3 + c:(oy + 1) * ow * 3:3] = bytes((a + n // 2) // n for a in acc)
    return bytes(out), ow, oh


def mean_diff(a, b, w, h):
    """Mean absolute channel difference outside the chat box (the normal picture holds the "Saved screenshot as ..." lines of the big ones)."""
    assert len(a) == len(b)
    x1, y0, y1 = w * 1310 // 1920, h * 890 // 1080, h * 975 // 1080
    total = n = 0
    for y in range(h):
        ra, rb = a[y * w * 3:(y + 1) * w * 3], b[y * w * 3:(y + 1) * w * 3]
        if y0 <= y < y1:
            ra, rb = ra[x1 * 3:], rb[x1 * 3:]
        total += sum(abs(p - q) for p, q in zip(ra, rb))
        n += len(ra)
    return total / n


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--scales", default="1,2,4")
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--no-run", action="store_true", help="compare the pictures already in --out (no game run)")
    ap.add_argument("--jar", default="", help="a 1.6.4 client jar for a machine without vendor-private (it is copied to <out>/jar/client.jar)")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    if a.jar:
        (out / "jar").mkdir(exist_ok=True)
        shutil.copyfile(a.jar, out / "jar" / "client.jar")
        s.GAME = out / "jar"
    ensure_world()
    path = screens.SCENES / f"{SCENE}.txt"
    text = path.read_text(encoding="utf-8")
    w0, h0 = (int(v) for v in a.size.split("x"))
    text = re.sub(r"(?m)^width=.*$", f"width={w0}", text)
    text = re.sub(r"(?m)^height=.*$", f"height={h0}", text)
    path.write_text(text, encoding="utf-8")
    scales = [x for x in a.scales.split(",") if x]
    plan = ",".join(f"0:{sc}:{(out / f'hires_{sc}x.png').as_posix()}" for sc in scales)
    os.environ.update({"MC_GFX_RENDERER": "vulkan", "MC_HIRES_AGES": plan})
    normal = out / "normal_1x.png"
    if not a.no_run:
        for f in out.glob("*.png"):
            f.unlink()
        screens.render_rust(SCENE, Path(a.exe))
        run = screens.RUN / SCENE
        log = (run / "rust.log").read_text(encoding="utf-8", errors="replace")
        shutil.copyfile(run / "rust.png", normal)
        for line in log.splitlines():
            if line.startswith("[hires]") or "Vulkan" in line and "error" in line.lower():
                print(line)
    w, h, base = screendiff.read_png(normal)
    print(f"normal picture {w}x{h}")
    ok = (w, h) == (w0, h0)
    for sc in scales:
        p = out / f"hires_{sc}x.png"
        if not p.exists():
            print(f"{sc}x: NO PICTURE")
            ok = False
            continue
        bw, bh, big = screendiff.read_png(p)
        k = round(float(sc))
        want = (round(w0 * float(sc)), round(h0 * float(sc)))
        size_ok = (bw, bh) == want
        ok &= size_ok
        msg = f"{sc}x: {bw}x{bh} ({'exactly ' + str(sc) + 'x' if size_ok else 'WRONG SIZE, wanted ' + str(want)}), {p.stat().st_size / 1e6:.1f} MB"
        if float(sc) == k and size_ok:
            small, ow, oh = box_down(big, bw, bh, k)
            msg += f", mean pixel diff of the {k}x picture box-filtered down vs the normal one: {mean_diff(small, base, ow, oh):.3f}"
        print(msg, flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
