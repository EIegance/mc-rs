"""Writes the small CTM test resource pack of the client (crates/client/testdata/ctm_pack): connected-texture rules in the OptiFine /
MCPatcher `.properties` format, with 4 x 4 solid-colour tiles (red = the tile's number, green = the rule's group) so a test can tell which
tile a face got from the pixel. Run: python -I tools/scripts/gen_ctm_testpack.py (no arguments). Deterministic."""
import os
import struct
import sys
import zlib

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "crates", "client", "testdata", "ctm_pack")
CTM = os.path.join(ROOT, "assets", "minecraft", "optifine", "ctm")


def png(r, g, b, a=255, size=4):
    raw = b"".join(b"\x00" + bytes([r, g, b, a]) * size for _ in range(size))

    def chunk(kind, data):
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def put(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data if isinstance(data, bytes) else data.encode("utf-8"))


def rule(name, props, tiles, group):
    """A rule `name`: its properties file and the tiles 0..tiles-1 (red = number, green = group)."""
    put(os.path.join(CTM, name, name + ".properties"), "\n".join(f"{k}={v}" for k, v in props) + "\n")
    for i in range(tiles):
        put(os.path.join(CTM, name, f"{i}.png"), png(i, group, 0))


put(os.path.join(ROOT, "pack.mcmeta"), '{"pack":{"pack_format":1,"description":"CTM test pack"}}\n')
# glass block: the full 47 tiles
rule("glass", [("method", "ctm"), ("tiles", "0-46"), ("matchBlocks", "glass")], 47, 10)
# a bookshelf: horizontal on the sides
rule("shelf", [("method", "horizontal"), ("tiles", "0-3"), ("matchBlocks", "47"), ("faces", "sides")], 4, 20)
# sand by its tile: random, weighted (tile 1 never)
rule("sand", [("method", "random"), ("tiles", "0-3"), ("weights", "2 0 1 1"), ("matchTiles", "sand")], 4, 30)
# planks: repeat 2 x 2
rule("planks", [("method", "repeat"), ("tiles", "0-3"), ("width", "2"), ("height", "2"), ("matchBlocks", "5:0")], 4, 40)
# the top of stone with metadata 0: fixed
rule("fixedtop", [("method", "fixed"), ("tiles", "0"), ("matchBlocks", "1"), ("faces", "top")], 1, 50)
# cobblestone: compact
rule("cobble", [("method", "ctm_compact"), ("tiles", "0-4"), ("matchBlocks", "cobblestone")], 5, 60)
# bricks: vertical
rule("brick", [("method", "vertical"), ("tiles", "0-3"), ("matchBlocks", "brick")], 4, 70)
# sandstone: top
rule("sandstone", [("method", "top"), ("tiles", "0"), ("matchBlocks", "sandStone"), ("faces", "sides")], 1, 80)
# an overlay: not supported, must be reported and left out
rule("overlay", [("method", "overlay"), ("tiles", "0-16"), ("matchBlocks", "gravel")], 17, 90)
# horizontal+vertical and vertical+horizontal on two blocks of the same kind of ids
rule("hv", [("method", "horizontal+vertical"), ("tiles", "0-6"), ("matchBlocks", "98")], 7, 100)
rule("vh", [("method", "vertical+horizontal"), ("tiles", "0-6"), ("matchBlocks", "bookshelf"), ("faces", "top bottom")], 7, 110)
print("ctm test pack written to", os.path.normpath(ROOT), file=sys.stderr)
