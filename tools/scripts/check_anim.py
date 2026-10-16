"""Live check of the block atlas animation (D202): runs the Rust client (single player on the integrated server since slice 1.6; `--sandbox`
for the legacy sandbox scene) with MC_ATLAS_DUMP, which writes the
atlas texture after every client tick, and compares every animated sprite's rectangle with the frame vanilla's
`TextureAtlasSprite.tick` would have uploaded (an independent re-implementation of the tick in this script, from the
`.mcmeta` files of the jar and the sprite positions of a captured atlas). Prints `ANIM OK <n> ticks` or the first difference.

    python -I tools/scripts/check_anim.py [--ticks N] [--sandbox]

The atlas animates in `Minecraft.tick` (`if (!paused) textureManager.tick()`), so the n-th dump is the atlas after n animation ticks whatever
the game's own age is (the downloading screen of a server game pauses it for a tick or two); the dumps are taken in order.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths  # noqa: E402
import screendiff  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
JAR = ROOT / "vendor-private" / "1.6.4" / "client.jar"
ATLAS_TXT = golden_paths.find_or_shared("screens/plains/atlas.txt", ROOT)
CLIENT = ROOT / "target" / "release" / "mc-client.exe"
SPRITES = ["fire_layer_0", "fire_layer_1", "lava_flow", "lava_still", "portal", "water_flow", "water_still"]


def main():
    ticks = int(sys.argv[sys.argv.index("--ticks") + 1]) if "--ticks" in sys.argv else 60
    pos = {}
    for line in ATLAS_TXT.read_text().splitlines()[1:]:
        f = line.split()
        pos[f[0]] = tuple(int(v) for v in f[1:5])
    z = zipfile.ZipFile(JAR)
    strips, meta = {}, {}
    tmp = Path(tempfile.mkdtemp(prefix="check_anim_"))
    try:
        for n in SPRITES:
            p = tmp / f"{n}.png"
            p.write_bytes(z.read(f"assets/minecraft/textures/blocks/{n}.png"))
            strips[n] = screendiff.read_png(p)
            meta[n] = json.loads(z.read(f"assets/minecraft/textures/blocks/{n}.png.mcmeta"))["animation"]
        dump = tmp / "dump"
        dump.mkdir()
        game_dir = tmp / "game"
        sandbox = "--sandbox" in sys.argv
        env = dict(os.environ, MC_ATLAS_DUMP=str(dump), MC_NO_FOCUS="1", **({"MC_SANDBOX_PLAY": "anim"} if sandbox else {}))
        subprocess.run([str(CLIENT), "--jar", str(JAR), "--gameDir", str(game_dir), *(["--sandbox"] if sandbox else []), "--open", "new:5", "--no-tips",
                        "--screenshot", str(tmp / "s.png"), "--frames", str(ticks * 3 + 60)], env=env, timeout=240,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        dumps = sorted(dump.glob("atlas_*.raw"), key=lambda f: int(f.stem.split("_")[1]))

        def frame_px(n, idx):
            w, h, px = strips[n]
            return bytes(px[idx * w * w * 3:(idx + 1) * w * w * 3])

        # vanilla state: activeFrame / frameTicks per sprite; the atlas shows strip frame 0 first
        state = {}
        for n in SPRITES:
            m = meta[n]
            frames = m.get("frames")
            if frames:
                idx = [f if isinstance(f, int) else f["index"] for f in frames]
                tm = [-1 if isinstance(f, int) else f.get("time", -1) for f in frames]
            else:
                w, h, _ = strips[n]
                idx = list(range(h // w))
                tm = [-1] * len(idx)
            state[n] = {"idx": idx, "tm": tm, "dft": m.get("frametime", 1), "active": 0, "ticks": 0, "shown": 0}
        n_ok = 0
        for t in range(1, ticks + 1):
            for n in SPRITES:
                s = state[n]
                s["ticks"] += 1
                ft = s["dft"] if s["tm"][s["active"]] == -1 else s["tm"][s["active"]]
                if s["ticks"] >= ft:
                    old = s["idx"][s["active"]]
                    s["active"] = (s["active"] + 1) % len(s["idx"])
                    s["ticks"] = 0
                    new = s["idx"][s["active"]]
                    if old != new:
                        s["shown"] = new
            if t > len(dumps):
                print(f"ANIM FAIL: no dump for tick {t} ({len(dumps)} dumps); the game did not run that long")
                return 1
            f = dumps[t - 1]
            raw = f.read_bytes()
            aw = int.from_bytes(raw[0:4], "little")
            body = raw[8:]
            for n in SPRITES:
                x, y, w, h = pos[n]
                got = bytearray()
                for row in range(h):
                    for col in range(w):
                        o = ((y + row) * aw + x + col) * 4
                        got += body[o:o + 3]
                want = frame_px(n, state[n]["shown"])
                if bytes(got) != want:
                    print(f"ANIM FAIL tick {t} sprite {n}: the atlas does not show strip frame {state[n]['shown']}")
                    return 1
            n_ok += 1
        print(f"ANIM OK {n_ok} ticks, {len(SPRITES)} sprites")
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
