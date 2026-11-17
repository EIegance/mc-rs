"""The five shot spots of the LOD v2 rig (docs/extensions/lod/V2-PLAN.md section 3, V2-0), found once on the bench world from its blocks and biomes and pinned in
`spots.json` next to the pictures (`lod_look_shots.py spots` runs this; `shots` runs it by itself when the file is missing):

  OS  ocean shore: eye 4 above sea level, looking from sand across shallow water over the ring line
  DS  desert sand terraces: 10 up, looking over stepped sand across the ring line
  FS  forest / plains slope: 30 up, a hillside with level borders in view
  ZF  the FS camera with the zoom key held (the shots script passes `zoom=1`)
  PL  plains: 3 up, flat grass to the horizon
  HO  high ocean: 40 above the sea, pitch 15 down, open sea to 220 blocks ahead (the user's shot 60: the LOD / real boundary seen across water)

Every camera is clear of any solid block (`CLEAR`): the eye is at least 1 + 1.62 + 0.3 above the top of every collidable block (leaves and logs count) of the 3 x 3
columns round it, so the integrated server does not push the player back to the spawn (which re-centres the LOD) and the camera never sits inside a canopy.

Pure Python (no numpy): a tiny Anvil reader (`Anvil`) for the saved world's `region/*.mca` and a scorer over camera / heading candidates. Deterministic: no
randomness, ties go to the first candidate in scan order. `python -I tools/scripts/lod_spots.py selftest` checks the reader and the scorer on synthetic worlds.

    python -I tools/scripts/lod_spots.py find --world U:/mcwt/.../world --spawn 12.5 -40.5 [--out spots.json] [--radius 384]
"""
import argparse
import json
import math
import struct
import sys
import zlib
from pathlib import Path

SEA = 63
WATER = {8, 9}
SAND = {12}
# ids a ground search looks through: air, leaves, logs, plants, snow layer, vines
LOOK_THROUGH = {0, 17, 18, 31, 32, 37, 38, 39, 40, 78, 106}
DESERT = {2, 17}
PLAINS = {1}
FOREST = {4, 18, 3, 34}
# ids the player walks through (and water): everything else, leaves and logs included, stops the player's box
PASS = {0, 6, 8, 9, 10, 11, 30, 31, 32, 37, 38, 39, 40, 50, 51, 55, 59, 65, 66, 78, 83, 106, 111, 127, 141, 142}
# the eye above the highest collidable block: the block's top (+ 1), the eye height of the player and a margin
CLEAR = 1.0 + 1.62 + 0.3
# bump when the spot rules change: a `spots.json` of another version is made again
RIG_VERSION = 2
# spot name -> (eye above the ground (OS, HO: above sea level), pitch, zoom)
SPOT_RULES = {"OS": (4.0, 2.0, 0), "DS": (10.0, 8.0, 0), "FS": (30.0, 12.0, 0), "ZF": (30.0, 12.0, 1), "PL": (3.0, 2.0, 0), "HO": (40.0, 15.0, 0)}
YAWS = [0.0, 45.0, 90.0, 135.0, 180.0, -135.0, -90.0, -45.0]


# ---------------------------------------------------------------- Anvil reader
def _read_nbt(b):
    """The root compound of an NBT blob as nested dicts (byte arrays as bytes, lists as lists)."""
    pos = 0

    def u(fmt, n):
        nonlocal pos
        v = struct.unpack_from(">" + fmt, b, pos)[0]
        pos += n
        return v

    def name():
        nonlocal pos
        n = u("H", 2)
        s = b[pos:pos + n].decode("utf-8", "replace")
        pos += n
        return s

    def payload(t):
        nonlocal pos
        if t == 1:
            return u("b", 1)
        if t == 2:
            return u("h", 2)
        if t == 3:
            return u("i", 4)
        if t == 4:
            return u("q", 8)
        if t == 5:
            return u("f", 4)
        if t == 6:
            return u("d", 8)
        if t == 7:
            n = u("i", 4)
            v = b[pos:pos + n]
            pos += n
            return v
        if t == 8:
            return name()
        if t == 9:
            it = u("b", 1)
            n = u("i", 4)
            return [payload(it) for _ in range(n)]
        if t == 10:
            d = {}
            while True:
                tt = u("b", 1)
                if tt == 0:
                    return d
                k = name()
                d[k] = payload(tt)
        if t == 11:
            n = u("i", 4)
            v = list(struct.unpack_from(">" + "i" * n, b, pos))
            pos += 4 * n
            return v
        raise ValueError(f"nbt tag {t}")

    t = u("b", 1)
    name()
    return payload(t)


def _decompress(raw, comp):
    """A region chunk's payload: zlib (2), gzip (1), or zstd (this game writes it; sniffed by its magic, needs `pip install zstandard`)."""
    if raw[:4] == bytes([0x28, 0xB5, 0x2F, 0xFD]):
        import zstandard

        return zstandard.ZstdDecompressor().decompressobj().decompress(raw)
    if comp == 2:
        return zlib.decompress(raw)
    return __import__("gzip").decompress(raw)


class Anvil:
    """Reads columns of a world's overworld regions: `column(x, z)` -> (biome, top id, ground y, water depth) or None where no chunk is saved."""

    def __init__(self, world_dir):
        self.dir = Path(world_dir) / "region"
        self.regions = {}
        self.chunks = {}

    def _region(self, rx, rz):
        k = (rx, rz)
        if k not in self.regions:
            f = self.dir / f"r.{rx}.{rz}.mca"
            self.regions[k] = f.read_bytes() if f.exists() else None
        return self.regions[k]

    def chunk(self, cx, cz):
        k = (cx, cz)
        if k in self.chunks:
            return self.chunks[k]
        out = None
        data = self._region(cx >> 5, cz >> 5)
        if data and len(data) >= 8192:
            ent = struct.unpack_from(">I", data, 4 * ((cx & 31) + (cz & 31) * 32))[0]
            off, cnt = (ent >> 8) * 4096, ent & 255
            if cnt:
                length, comp = struct.unpack_from(">IB", data, off)
                raw = data[off + 5:off + 4 + length]
                level = _read_nbt(_decompress(raw, comp)).get("Level", {})
                secs = {}
                for s in level.get("Sections", []):
                    secs[s["Y"]] = s["Blocks"]
                out = {"secs": secs, "biomes": level.get("Biomes", b"\x00" * 256)}
        self.chunks[k] = out
        return out

    def collide_top(self, x, z):
        """The y of the highest block of the column the player's box cannot stand inside (leaves and logs count), or None where no chunk is saved."""
        c = self.chunk(x >> 4, z >> 4)
        if c is None:
            return None
        lx, lz = x & 15, z & 15
        for sy in sorted(c["secs"], reverse=True):
            blocks = c["secs"][sy]
            for ly in range(15, -1, -1):
                if blocks[(ly << 8) | (lz << 4) | lx] not in PASS:
                    return sy * 16 + ly
        return 0

    def column(self, x, z):
        c = self.chunk(x >> 4, z >> 4)
        if c is None:
            return None
        lx, lz = x & 15, z & 15
        biome = c["biomes"][lz * 16 + lx] if len(c["biomes"]) == 256 else 0
        top = None
        depth = 0
        for sy in sorted(c["secs"], reverse=True):
            blocks = c["secs"][sy]
            for ly in range(15, -1, -1):
                b = blocks[(ly << 8) | (lz << 4) | lx]
                if b in LOOK_THROUGH:
                    continue
                y = sy * 16 + ly
                if top is None:
                    top = b
                if b in WATER:
                    depth += 1
                    continue
                return biome, top, y, depth
        return biome, top or 0, 0, depth


# ---------------------------------------------------------------- the scorer
def _dir(yaw):
    r = math.radians(yaw)
    return -math.sin(r), math.cos(r)


def _ray(col, x, z, yaw, d0, d1, step=4):
    """The columns along a heading (None entry = not generated); `None` as a whole when the ray leaves the saved world."""
    dx, dz = _dir(yaw)
    out = []
    for d in range(d0, d1 + 1, step):
        c = col(int(round(x + dx * d)), int(round(z + dz * d)))
        if c is None:
            return None
        out.append(c)
    return out


def score(kind, col, x, z, yaw):
    """The score of a camera at (x, z) heading `yaw` for a spot kind (higher is better), or None when it does not qualify."""
    here = col(x, z)
    if here is None:
        return None
    near = _ray(col, x, z, yaw, 0, 240 if kind == "HO" else 160)
    if near is None:
        return None
    ground = [c[2] for c in near]
    tops = [c[1] for c in near]
    biomes = [c[0] for c in near]
    water = [c[3] > 0 for c in near]
    depth = [c[3] for c in near]
    n = len(near)
    if kind == "OS":
        if here[3] or here[1] not in SAND or not SEA <= here[2] <= SEA + 3:
            return None
        sand_near = sum(1 for c in near[:8] if c[1] in SAND)
        shallow_ring = sum(1 for i in range(8, 22) if water[i] and depth[i] <= 3)  # 32..88 blocks: the ring line (64) is inside
        shallow = sum(1 for i in range(n) if water[i] and depth[i] <= 3)
        if not shallow_ring or sand_near < 3:
            return None
        return 4 * shallow_ring + shallow + sand_near
    if kind == "HO":
        # open sea ahead: the camera is over water and every column to 240 blocks is water of 2+ blocks (no island, no coast in the shot)
        if not here[3] or sum(1 for d in depth if d >= 2) < n:
            return None
        return 1000 + sum(min(d, 12) for d in depth)
    if kind == "DS":
        if here[0] not in DESERT or sum(1 for t in tops if t in SAND) < 0.6 * n:
            return None
        steps = sum(1 for i in range(n - 1) if abs(ground[i + 1] - ground[i]) >= 2)
        return steps * 10 - sum(1 for w in water if w)
    if kind in ("FS", "ZF"):
        if here[0] not in FOREST | PLAINS or any(water):
            return None
        rise = ground[-1] - ground[0]
        rough = sum(1 for i in range(n - 1) if abs(ground[i + 1] - ground[i]) > 4)
        if rise < 12 or rough > 2:
            return None
        return rise * 5 - rough * 10 + sum(1 for b in biomes if b in FOREST | PLAINS)
    if kind == "PL":
        if here[0] not in PLAINS or any(water) or sum(1 for b in biomes if b in PLAINS) < 0.9 * n:
            return None
        mean = sum(ground) / n
        sd = math.sqrt(sum((g - mean) ** 2 for g in ground) / n)
        if sd > 2.5:
            return None
        return 1000 - sd * 100 + sum(1 for t in tops if t == 2)
    raise ValueError(kind)


def find_spots(col, spawn, radius=384, step=24, collide=None):
    """The best (x, z, yaw) per spot kind over a square of `radius` blocks round `spawn`; ZF reuses FS. Returns {name: dict} (a name is missing when no
    candidate qualified). `collide(x, z)` is the top of the highest collidable block of a column (default: the ground `col` reports)."""
    collide = collide or (lambda x, z: col(x, z)[2])
    best = {}
    sx, sz = int(spawn[0]), int(spawn[1])
    for kind in ("OS", "DS", "FS", "PL", "HO"):
        top = None
        for dz in range(-radius, radius + 1, step):
            for dx in range(-radius, radius + 1, step):
                for yaw in YAWS:
                    s = score(kind, col, sx + dx, sz + dz, yaw)
                    if s is not None and (top is None or s > top[0]):
                        top = (s, sx + dx, sz + dz, yaw)
        if top:
            best[kind] = top
    if "FS" in best:
        best["ZF"] = best["FS"]
    out = {}
    for name, (s, x, z, yaw) in best.items():
        up, pitch, zoom = SPOT_RULES[name]
        g = col(x, z)[2]
        y = (SEA + up) if name in ("OS", "HO") else (g + up)
        tops = [collide(x + dx, z + dz) for dx in (-1, 0, 1) for dz in (-1, 0, 1)]
        y = max(y, max(t for t in tops if t is not None) + CLEAR)
        out[name] = {"x": x + 0.5, "z": z + 0.5, "y": float(y), "yaw": yaw, "pitch": pitch, "zoom": zoom, "score": s, "ground": g}
    return out


def find(world, spawn, radius=384, out=None):
    a = Anvil(world)
    spots = find_spots(a.column, spawn, radius, collide=a.collide_top)
    if out:
        Path(out).parent.mkdir(parents=True, exist_ok=True)
        Path(out).write_text(json.dumps({**spots, "_v": RIG_VERSION}, indent=1), encoding="utf-8")
    return spots


# ---------------------------------------------------------------- self test
def _nbt_blob(level):
    def s(v):
        b = v.encode()
        return struct.pack(">H", len(b)) + b

    def named(t, name, payload):
        return bytes([t]) + s(name) + payload

    secs = b"".join(named_section(y, blk) for y, blk in level["secs"].items())
    body = named(3, "xPos", struct.pack(">i", level["x"])) + named(3, "zPos", struct.pack(">i", level["z"]))
    body += named(7, "Biomes", struct.pack(">i", 256) + level["biomes"])
    body += named(9, "Sections", bytes([10]) + struct.pack(">i", len(level["secs"])) + secs)
    root = named(10, "Level", body + b"\x00")
    return bytes([10]) + s("") + root + b"\x00"


def named_section(y, blocks):
    def s(v):
        b = v.encode()
        return struct.pack(">H", len(b)) + b

    return bytes([1]) + s("Y") + struct.pack(">b", y) + bytes([7]) + s("Blocks") + struct.pack(">i", 4096) + blocks + b"\x00"


def selftest():
    import tempfile

    # 1. an Anvil region with one chunk: a stone floor to y = 5, sand at y = 6 for x < 8, water y = 6..7 for x >= 8, a tree (leaves) over x = 0
    blocks = bytearray(4096)
    for lz in range(16):
        for lx in range(16):
            for ly in range(6):
                blocks[(ly << 8) | (lz << 4) | lx] = 1
            if lx < 8:
                blocks[(6 << 8) | (lz << 4) | lx] = 12
            else:
                blocks[(6 << 8) | (lz << 4) | lx] = 9
                blocks[(7 << 8) | (lz << 4) | lx] = 9
    blocks[(7 << 8)] = 18  # leaves over (0, 0)
    chunk = _nbt_blob({"x": 0, "z": 0, "biomes": bytes([2]) * 256, "secs": {0: bytes(blocks)}})
    comp = zlib.compress(chunk)
    sector = struct.pack(">IB", len(comp) + 1, 2) + comp
    sector += b"\x00" * (-len(sector) % 4096)
    header = bytearray(8192)
    struct.pack_into(">I", header, 0, (2 << 8) | (len(sector) // 4096))
    with tempfile.TemporaryDirectory() as d:
        (Path(d) / "region").mkdir()
        (Path(d) / "region" / "r.0.0.mca").write_bytes(bytes(header) + sector)
        a = Anvil(d)
        assert a.column(0, 0) == (2, 12, 6, 0), a.column(0, 0)  # leaves are looked through: the sand is the top
        assert a.column(9, 3) == (2, 9, 5, 2), a.column(9, 3)  # two water blocks over stone at y 5
        assert a.column(40, 0) is None, "no chunk saved there"
        assert a.collide_top(0, 0) == 7, a.collide_top(0, 0)  # the leaves at y 7 stop the player's box; the water (x 9) does not: its floor is the top
        assert a.collide_top(9, 3) == 5, a.collide_top(9, 3)
    # 2. the scorer on synthetic worlds
    def world(f):
        return lambda x, z: f(x, z)

    # a beach (sand, ground 64) for z <= 20, then water 1 deep (ground 62, depth 1) from z = 21: looking +z (yaw 0) from the beach sees shallows over the ring line
    shore = world(lambda x, z: (7, 12, 64, 0) if z <= 20 else (0, 9, 62, 1))
    assert score("OS", shore, 0, -4, 0.0) is not None and score("OS", shore, 0, -4, 180.0) is None, "the shore faces the water only one way"
    sp = find_spots(shore, (0, -8), radius=48, step=8)
    assert "OS" in sp and sp["OS"]["yaw"] == 0.0 and sp["OS"]["y"] == SEA + 4 and "DS" not in sp, sp
    # desert terraces: steps of 3 every 16 blocks along x, sand; the best heading runs across the steps
    terr = world(lambda x, z: (2, 12, 64 + 3 * (x // 16), 0))
    assert score("DS", terr, 0, 0, -90.0) > score("DS", terr, 0, 0, 0.0), "across the steps beats along them"
    # plains flat vs plains slope
    flat = world(lambda x, z: (1, 2, 70, 0))
    assert score("PL", flat, 0, 0, 0.0) is not None and score("FS", flat, 0, 0, 0.0) is None
    slope = world(lambda x, z: (1, 2, 70 + z // 8, 0))
    assert score("FS", slope, 0, 0, 0.0) is not None and score("PL", slope, 0, 0, 0.0) is None
    both = find_spots(slope, (0, 0), radius=24, step=24)
    assert both["ZF"]["x"] == both["FS"]["x"] and both["ZF"]["zoom"] == 1 and both["FS"]["zoom"] == 0
    # a camera clear of every solid block: a canopy 12 above the ground raises the eye over it; the beach spot keeps its 4 above the sea
    canopy = find_spots(slope, (0, 0), radius=24, step=24, collide=lambda x, z: 70 + z // 8 + 40)
    assert canopy["FS"]["y"] >= canopy["FS"]["ground"] + 40 + CLEAR, canopy["FS"]
    assert both["FS"]["y"] == both["FS"]["ground"] + 30, "no canopy: the rule's height"
    assert all(s_["y"] >= s_["ground"] + CLEAR for s_ in canopy.values())
    assert sp["OS"]["y"] == SEA + 4
    high = find_spots(lambda x, z: (0, 9, 40, 20), (0, 0), radius=24, step=24)
    assert high["HO"]["y"] == SEA + 40 and high["HO"]["pitch"] == 15.0, high
    assert score("HO", shore, 0, 0, 0.0) is None, "no coast in the shot"
    # outside the saved world nothing qualifies
    assert score("PL", world(lambda x, z: None), 0, 0, 0.0) is None
    print("lod_spots selftest OK")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("find")
    f.add_argument("--world", required=True)
    f.add_argument("--spawn", nargs=2, type=float, required=True)
    f.add_argument("--radius", type=int, default=384)
    f.add_argument("--out", default="")
    sub.add_parser("selftest")
    a = ap.parse_args()
    if a.cmd == "selftest":
        return selftest()
    spots = find(a.world, a.spawn, a.radius, a.out or None)
    print(json.dumps(spots, indent=1))
    missing = [k for k in SPOT_RULES if k not in spots]
    if missing:
        print("no candidate for: " + ", ".join(missing), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
