"""The resource packs of the pack scenes (`packs=alpha,beta` in a scene file, RP1): small packs written from scratch (no Mojang
data) into `<game dir>/resourcepacks/`, for the original client's capture and for the Rust client alike.

    alpha  alpha.zip     pack.png, a stone texture, an HD (32 x 32) dirt, a lava strip with its own `.mcmeta`, a glass with a `.mcmeta`
                         that does not read (the sprite is left out: missingno), a grass colour map, a blocky font, a language file
                         (`gui.done`, `resourcePack.title`, `resourcePack.folderInfo`) and the list background
    beta   a folder      with a long name and a long description, no pack.png (the default pack's icon shows), a cobblestone texture
    gamma  gamma.zip     a pack.png and a description of exactly two lines; a leaves texture

Everything is deterministic (fixed zip times, no randomness). `python -I tools/screens/scene_packs.py DIR alpha beta` writes them.
"""
import struct
import sys
import zlib
import zipfile
from pathlib import Path

PACK_FORMAT = 1


def png(width, height, pixel):
    """An RGBA PNG; pixel(x, y) -> (r, g, b, a)."""
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            raw += bytes(pixel(x, y))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b""))


def checker(a, b, cell=4):
    return lambda x, y: a if ((x // cell) + (y // cell)) % 2 == 0 else b


def mcmeta(description, extra=""):
    return ('{"pack":{"pack_format":%d,"description":"%s"}%s}' % (PACK_FORMAT, description, extra)).encode("utf-8")


def font_sheet():
    """128 x 128, 16 x 16 cells of 8 x 8: every cell a solid 5 x 7 block, so the text reads as a row of blocks (width 6 each)."""
    def px(x, y):
        return (255, 255, 255, 255) if x % 8 < 5 and y % 8 < 7 else (0, 0, 0, 0)
    return png(128, 128, px)


def colormap():
    """A 256 x 256 grass colour map: green fading to teal across, darker down."""
    return png(256, 256, lambda x, y: (40 + y // 4, 150 - x // 4 + y // 8, 60 + x // 2, 255))


def alpha_files():
    return {
        "pack.mcmeta": mcmeta("Alpha: stone, dirt, lava, glass, grass, font and words"),
        "pack.png": png(64, 64, lambda x, y: (x * 4, y * 4, 128, 255)),
        "assets/minecraft/textures/blocks/stone.png": png(16, 16, checker((200, 40, 40, 255), (60, 60, 200, 255))),
        "assets/minecraft/textures/blocks/dirt.png": png(32, 32, lambda x, y: (120 + (x + y) % 16 * 6, 80, 20 + (x * y) % 32, 255)),
        "assets/minecraft/textures/blocks/lava_still.png": png(16, 48, lambda x, y: ((60, 255, 60, 255), (255, 255, 60, 255), (255, 60, 255, 255))[y // 16]),
        "assets/minecraft/textures/blocks/lava_still.png.mcmeta": b'{"animation":{"frametime":4,"frames":[0,{"index":1,"time":2},2]}}',
        "assets/minecraft/textures/blocks/glass.png": png(16, 16, checker((255, 255, 255, 255), (0, 0, 0, 255), 2)),
        "assets/minecraft/textures/blocks/glass.png.mcmeta": b'{"animation":{"frametime":0}}',
        "assets/minecraft/textures/colormap/grass.png": colormap(),
        "assets/minecraft/textures/font/ascii.png": font_sheet(),
        "assets/minecraft/textures/gui/options_background.png": png(16, 16, checker((90, 60, 30, 255), (60, 40, 20, 255), 8)),
        "assets/minecraft/lang/en_US.lang": b"resourcePack.title=Pick a Pack\ngui.done=Finished\nresourcePack.folderInfo=(Drop the packs in here)\n",
    }


def beta_files():
    return {
        "pack.mcmeta": mcmeta("\\u00a7bBeta: a second pack with a description that is long enough to wrap onto a third line of the list, "
                              "which the screen cuts off after two lines"),
        "assets/minecraft/textures/blocks/cobblestone.png": png(16, 16, checker((250, 200, 20, 255), (20, 120, 20, 255), 8)),
    }


def gamma_files():
    return {
        "pack.mcmeta": mcmeta("Gamma: leaves in two lines of words"),
        "pack.png": png(32, 32, lambda x, y: (255 - x * 8, y * 8, 0, 255)),
        "assets/minecraft/textures/blocks/leaves_oak.png": png(16, 16, checker((255, 120, 0, 255), (120, 60, 0, 255), 2)),
    }


_HD_CACHE = {}


def hd_files(size, frames=16):
    """SOD-8 (the lazy animated-sprite uploads): an HD pack that animates the seven animated block sprites (water, lava, fire, the portal) at `size` x `size`
    texels a frame, `frames` frames each (a moving gradient), a frame every 2 ticks. Not for a golden: the scenes `anim_hd*` are Rust-only."""
    if (size, frames) not in _HD_CACHE:
        files = {"pack.mcmeta": mcmeta("HD %d: the animated blocks at %d x %d" % (size, size, size))}
        for seed, name in enumerate(["water_still", "water_flow", "lava_still", "lava_flow", "fire_layer_0", "fire_layer_1", "portal"]):
            raw = bytearray()
            for y in range(size * frames):
                f, yy = divmod(y, size)
                raw.append(0)
                for x in range(size):
                    v = (x * 3 + yy * 5 + f * 17 + seed * 40) % 256
                    raw += bytes((v, v * 2 % 256, 255 - v, 255))

            def chunk(kind, data):
                body = kind + data
                return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

            data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size * frames, 8, 6, 0, 0, 0))
                    + chunk(b"IDAT", zlib.compress(bytes(raw), 1)) + chunk(b"IEND", b""))
            files["assets/minecraft/textures/blocks/%s.png" % name] = data
            files["assets/minecraft/textures/blocks/%s.png.mcmeta" % name] = b'{"animation":{"frametime":2}}'
        _HD_CACHE[(size, frames)] = files
    return _HD_CACHE[(size, frames)]


PACKS = {
    "hd64": ("hd64.zip", lambda: hd_files(64)),
    "hd128": ("hd128.zip", lambda: hd_files(128)),
    "hd256": ("hd256.zip", lambda: hd_files(256)),
    "alpha": ("alpha.zip", alpha_files),
    "beta": ("beta_pack_with_an_extremely_long_name_that_gets_cut", beta_files),
    "gamma": ("gamma.zip", gamma_files),
}


def write_zip(path, files):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name in sorted(files):
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, files[name])


def build(game_dir, names):
    """Writes the named packs into <game_dir>/resourcepacks."""
    out = Path(game_dir) / "resourcepacks"
    out.mkdir(parents=True, exist_ok=True)
    for n in names:
        n = n.strip()
        if not n:
            continue
        fname, files = PACKS[n]
        if fname.endswith(".zip"):
            write_zip(out / fname, files())
        else:
            for name, data in files().items():
                p = out / fname / name
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_bytes(data)


if __name__ == "__main__":
    build(sys.argv[1], sys.argv[2:])
