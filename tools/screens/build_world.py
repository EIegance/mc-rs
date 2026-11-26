"""Builds the synthetic worlds of the screenshot-oracle scenes (D155 step 6): a flat world written from scratch (no
Mojang data) with hand-placed blocks, because 1.6.4 has no /setblock.

    python -I tools/screens/build_world.py NAME DEST_DIR

NAME picks one of the WORLDS below; DEST_DIR gets level.dat + region/r.0.0.mca (the chunks with placed blocks). The original
server loads the save (a scene with `world=NAME`), the Rust client reads the same files.
"""
import gzip
import struct
import sys
import os
import time
import zlib
from pathlib import Path

# ---- NBT writer: values are (tag id, payload)

END, BYTE, SHORT, INT, LONG, FLOAT, DOUBLE, BYTES, STRING, LIST, COMPOUND, INTS = range(12)


def b_(v):
    return (BYTE, v)


def sh(v):
    return (SHORT, v)


def i(v):
    return (INT, v)


def lo(v):
    return (LONG, v)


def f(v):
    return (FLOAT, v)


def d(v):
    return (DOUBLE, v)


def s(v):
    return (STRING, v)


def comp(**kw):
    return (COMPOUND, kw)


def lst(tag, items):
    return (LIST, (tag, [it[1] for it in items]))


def payload(out, tag, v):
    if tag == BYTE:
        out += struct.pack(">b", v)
    elif tag == SHORT:
        out += struct.pack(">h", v)
    elif tag == INT:
        out += struct.pack(">i", v)
    elif tag == LONG:
        out += struct.pack(">q", v)
    elif tag == FLOAT:
        out += struct.pack(">f", v)
    elif tag == DOUBLE:
        out += struct.pack(">d", v)
    elif tag == BYTES:
        out += struct.pack(">i", len(v)) + bytes(v)
    elif tag == STRING:
        e = v.encode("utf-8")
        out += struct.pack(">H", len(e)) + e
    elif tag == LIST:
        t, items = v
        out += struct.pack(">bi", t, len(items))
        for it in items:
            payload(out, t, it)
    elif tag == COMPOUND:
        for name, (t, pv) in v.items():
            out += struct.pack(">b", t)
            payload(out, STRING, name)
            payload(out, t, pv)
        out += b"\0"
    elif tag == INTS:
        out += struct.pack(">i", len(v)) + b"".join(struct.pack(">i", x) for x in v)
    else:
        raise ValueError(tag)


def nbt_bytes(name, root):
    out = bytearray(struct.pack(">b", COMPOUND))
    payload(out, STRING, name)
    payload(out, COMPOUND, root)
    return bytes(out)


# ---- the world

SOLID_FOR_HEIGHT = set(range(1, 5)) | {7, 12, 13, 17, 18, 20, 24, 35, 41, 42, 43, 45, 46, 47, 48, 49, 54, 57, 58, 61, 87, 88, 98, 112, 133, 138, 145, 152, 155, 159}


def block_props():
    """id -> (opacity, light emission) from the port's block table (generated from the original's Block class)."""
    src = (Path(__file__).resolve().parents[2] / "crates" / "mc-core" / "src" / "block_table.rs").read_text(encoding="utf-8")
    import re
    out = {}
    for m in re.finditer(r"id: (\d+), key:.*?opacity: (\d+), translucent: \w+, light: (\d+),", src, re.S):
        out[int(m.group(1))] = (int(m.group(2)), int(m.group(3)))
    return out


PROPS = block_props()
NEIGH = ((1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1))


class World:
    def __init__(self, ground_top=3):
        self.blocks = {}
        self.tiles = {}
        self.entities = []  # (x, z, compound): entities saved in the chunk that holds them
        self.ground_top = ground_top  # the y of the grass layer (superflat default: 0 bedrock, 1-2 dirt, 3 grass)
        # how many chunks around the touched ones are written too, the game mode and the generator named in level.dat
        self.ring = 2
        self.game_type = 1
        self.generator = "flat"
        # the time of day of level.dat (a Rust-only scene reads it from the save)
        self.day_time = 6000
        # the world's total time (level.dat `Time`), None: 0 (or the time of day when that is set); `BLOOK_TIME` is the old-world beam check's
        self.total_time = None

    def set(self, x, y, z, bid, meta=0):
        self.blocks[(x, y, z)] = (bid, meta)

    def fill(self, x0, y0, z0, x1, y1, z1, bid, meta=0):
        for x in range(min(x0, x1), max(x0, x1) + 1):
            for y in range(min(y0, y1), max(y0, y1) + 1):
                for z in range(min(z0, z1), max(z0, z1) + 1):
                    self.set(x, y, z, bid, meta)

    def tile(self, x, y, z, tid, **kw):
        self.tiles[(x, y, z)] = comp(id=s(tid), x=i(x), y=i(y), z=i(z), **kw)

    def entity(self, eid, x, y, z, **kw):
        """An entity of the saved chunk: its id, position, no motion, facing 0, and the extra fields."""
        fields = dict(id=s(eid), Pos=lst(DOUBLE, [d(x), d(y), d(z)]), Motion=lst(DOUBLE, [d(0.0), d(0.0), d(0.0)]),
                      Rotation=lst(FLOAT, [f(0.0), f(0.0)]), FallDistance=f(0.0), Fire=sh(-1), Air=sh(300), OnGround=b_(1),
                      Dimension=i(0), Invulnerable=b_(0), PortalCooldown=i(0), UUIDMost=lo(0x1234 + len(self.entities)),
                      UUIDLeast=lo(0x5678 + len(self.entities)))
        fields.update(kw)
        self.entities.append((x, z, comp(**fields)))

    def block_at(self, x, y, z):
        if (x, y, z) in self.blocks:
            return self.blocks[(x, y, z)]
        if y == 0:
            return (7, 0)
        if 1 <= y <= self.ground_top - 1:
            return (3, 0)
        if y == self.ground_top:
            return (2, 0)
        return (0, 0)

    def prepare_light(self, ring=2):
        """Heightmaps and the sky / block light of every cell, as the server's light engine would settle them
        (World.computeLightValue to a fixed point), so that its random light checks never change a saved chunk."""
        touched = {(x >> 4, z >> 4) for (x, y, z) in list(self.blocks) + list(self.tiles)} | {(int(x) >> 4, int(z) >> 4) for (x, z, _) in self.entities}
        xs = [c[0] for c in touched]
        zs = [c[1] for c in touched]
        self.chunks = {(cx, cz) for cx in range(min(xs) - ring, max(xs) + ring + 1) for cz in range(min(zs) - ring, max(zs) + ring + 1) if 0 <= cx < 32 and 0 <= cz < 32}
        self.ymax = max(y for (x, y, z) in self.blocks) + 2
        self.height = {}
        self._blk = {}
        for (cx, cz) in self.chunks:
            for lx in range(16):
                for lz in range(16):
                    x, z = cx * 16 + lx, cz * 16 + lz
                    h = 0
                    for y in range(self.ymax, -1, -1):
                        if PROPS.get(self.block_at(x, y, z)[0], (0, 0))[0] > 0 and self.block_at(x, y, z)[0] != 0:
                            h = y + 1
                            break
                    self.height[(x, z)] = h
        self.sky_l = {}
        self.blk_l = {}

        def opac(x, y, z):
            return PROPS.get(self.block_at(x, y, z)[0], (0, 0))[0] if self.block_at(x, y, z)[0] else 0

        def emit(x, y, z):
            b = self.block_at(x, y, z)[0]
            return PROPS.get(b, (0, 0))[1] if b else 0

        def inside(x, y, z):
            return (x >> 4, z >> 4) in self.chunks and 0 <= y <= self.ymax

        def sky_at(x, y, z):
            if (x >> 4, z >> 4) not in self.chunks:
                return 15 if y >= 4 else 0
            if y > self.ymax or y >= self.height[(x, z)]:
                return 15
            return self.sky_l.get((x, y, z), 0)

        def blk_at(x, y, z):
            return self.blk_l.get((x, y, z), 0)

        def compute(kind, x, y, z):
            if kind == "sky" and y >= self.height[(x, z)]:
                return 15
            e = 0 if kind == "sky" else emit(x, y, z)
            o = opac(x, y, z)
            if o >= 15 and e > 0:
                o = 1
            if o < 1:
                o = 1
            if o >= 15:
                return 0
            if e >= 14:
                return e
            for dx, dy, dz in NEIGH:
                n = (sky_at if kind == "sky" else blk_at)(x + dx, y + dy, z + dz) - o
                if n > e:
                    e = n
            return e

        # cells that can differ from the baseline: sky - below the heightmap and not solid; block - near emitters
        work = []
        for (x, z), h in self.height.items():
            for y in range(0, h):
                if opac(x, y, z) < 15:
                    work.append(("sky", x, y, z))
        for (x, y, z), (bid, meta) in self.blocks.items():
            if emit(x, y, z) > 0:
                work.append(("blk", x, y, z))
        queue = list(work)
        seen = set(queue)
        while queue:
            kind, x, y, z = queue.pop()
            seen.discard((kind, x, y, z))
            if not inside(x, y, z):
                continue
            v = compute("sky" if kind == "sky" else "blk", x, y, z)
            store = self.sky_l if kind == "sky" else self.blk_l
            if store.get((x, y, z), 0) != v:
                store[(x, y, z)] = v
                for dx, dy, dz in NEIGH:
                    k = (kind, x + dx, y + dy, z + dz)
                    if k not in seen and inside(k[1], k[2], k[3]):
                        seen.add(k)
                        queue.append(k)

    def sky_value(self, x, y, z):
        if y > self.ymax or y >= self.height[(x, z)]:
            return 15
        return self.sky_l.get((x, y, z), 0)

    def chunk(self, cx, cz):
        heights = [self.height[(cx * 16 + lx, cz * 16 + lz)] for lz in range(16) for lx in range(16)]
        sections = []
        for sy in range(0, (self.ymax + 16) // 16):
            ids, data, sky, blk = bytearray(4096), bytearray(2048), bytearray(2048), bytearray(2048)
            any_block = False
            for y in range(16):
                for lz in range(16):
                    for lx in range(16):
                        wx, wy, wz = cx * 16 + lx, sy * 16 + y, cz * 16 + lz
                        bid, meta = self.block_at(wx, wy, wz)
                        idx = y * 256 + lz * 16 + lx
                        ids[idx] = bid & 255
                        bl = self.blk_l.get((wx, wy, wz), 0)
                        any_block |= bid != 0 or bl != 0
                        light = self.sky_value(wx, wy, wz)
                        if idx & 1:
                            data[idx >> 1] |= (meta & 15) << 4
                            sky[idx >> 1] |= light << 4
                            blk[idx >> 1] |= bl << 4
                        else:
                            data[idx >> 1] |= meta & 15
                            sky[idx >> 1] |= light
                            blk[idx >> 1] |= bl
            if any_block:
                sections.append(comp(Y=b_(sy), Blocks=(BYTES, ids), Data=(BYTES, data), SkyLight=(BYTES, sky),
                                     BlockLight=(BYTES, blk)))
        tiles = [t for (x, y, z), t in self.tiles.items() if x >> 4 == cx and z >> 4 == cz]
        level = comp(xPos=i(cx), zPos=i(cz), LastUpdate=lo(0), LightPopulated=b_(1), TerrainPopulated=b_(1), V=b_(1),
                     InhabitedTime=lo(0), Biomes=(BYTES, bytes([1] * 256)), HeightMap=(INTS, heights),
                     Sections=lst(COMPOUND, sections), Entities=lst(COMPOUND, [(COMPOUND, e[2][1]) for e in self.entities if int(e[0]) >> 4 == cx and int(e[1]) >> 4 == cz]), TileEntities=lst(COMPOUND, tiles))
        return nbt_bytes("", {"Level": level})

    def write(self, dest, spawn):
        dest = Path(dest)
        (dest / "region").mkdir(parents=True, exist_ok=True)
        header = bytearray(8192)
        body = bytearray()
        sector = 2
        # the chunks with placed blocks and a ring around them (region r.0.0); the rest is generated flat by the server
        self.prepare_light(self.ring)
        for cx, cz in sorted(self.chunks):
            raw = zlib.compress(self.chunk(cx, cz))
            rec = struct.pack(">IB", len(raw) + 1, 2) + raw
            n = (len(rec) + 4095) // 4096
            idx = ((cx & 31) + (cz & 31) * 32) * 4
            header[idx:idx + 4] = struct.pack(">I", sector << 8 | n)
            header[4096 + idx:4096 + idx + 4] = struct.pack(">I", int(time.time()))
            body += rec + bytes(n * 4096 - len(rec))
            sector += n
        (dest / "region" / "r.0.0.mca").write_bytes(bytes(header) + bytes(body))
        data = comp(
            RandomSeed=lo(0), generatorName=s(self.generator), generatorVersion=i(0), generatorOptions=s(""), MapFeatures=b_(0),
            version=i(19133), initialized=b_(1), LevelName=s("scene"), SpawnX=i(spawn[0]), SpawnY=i(spawn[1]),
            SpawnZ=i(spawn[2]), Time=lo(self.total_time if self.total_time is not None else (self.day_time if self.day_time != 6000 else 0)), DayTime=lo(self.day_time), LastPlayed=lo(0), SizeOnDisk=lo(0), GameType=i(self.game_type),
            hardcore=b_(0), allowCommands=b_(1), raining=b_(0), rainTime=i(1000000), thundering=b_(0), thunderTime=i(1000000),
        )
        (dest / "level.dat").write_bytes(gzip.compress(nbt_bytes("", {"Data": data})))


# ---- the scene worlds

def row(w, z, items, x0=8, step=2, y=4):
    """items: (block id, metadata) pairs laid out along x."""
    for n, (bid, meta) in enumerate(items):
        w.set(x0 + n * step, y, z, bid, meta)


def stone(w, x, z, y=4):
    w.set(x, y, z, 1)


def zone_doors_beds(w, z0):
    # doors: lower meta = facing | open << 2, upper = 8 | hinge flag
    doors = [(64, 0, 8), (64, 5, 9), (71, 2, 8), (71, 7, 9), (64, 6, 9), (64, 3, 8), (71, 1, 9), (71, 4, 8)]
    for n, (bid, lo_meta, up_meta) in enumerate(doors):
        x = 8 + n * 2
        w.set(x, 4, z0, bid, lo_meta)
        w.set(x, 5, z0, bid, up_meta)
    # beds: foot = facing, head = facing | 8, the head lies one cell along the facing
    offs = [(0, 1), (-1, 0), (0, -1), (1, 0)]
    for f in range(4):
        fx, fz = 10 + f * 4, z0 + 6
        w.set(fx, 4, fz, 26, f)
        w.set(fx + offs[f][0], 4, fz + offs[f][1], 26, f | 8)
    # cauldrons, brewing stands
    row(w, z0 + 3, [(118, m) for m in range(4)] + [(117, 0), (117, 1), (117, 3), (117, 7)])


def zone_misc(w, z0):
    row(w, z0, [(120, m) for m in range(8)])
    row(w, z0 + 3, [(140, m) for m in (0, 1, 2, 3, 4, 5, 6, 7)])
    row(w, z0 + 6, [(140, m) for m in (8, 9, 10, 11, 12)] + [(145, 0), (145, 1), (145, 2)])
    row(w, z0 + 9, [(145, m) for m in (3, 4, 5, 6, 7, 8, 9, 10)])


def zone_wire(w, z0):
    """Redstone wire (power levels, junctions, steps), repeaters (delays, a locked one), comparators."""
    W = 55
    for dx, dz, m in [(0, 1, 15), (-1, 1, 8), (1, 1, 12), (0, 0, 3), (0, 2, 0)]:
        w.set(10 + dx, 4, z0 + dz, W, m)
    for n, m in enumerate([0, 4, 9, 15]):
        w.set(14 + n, 4, z0 + 1, W, m)
    for n, m in enumerate([15, 15, 7, 2]):
        w.set(20, 4, z0 + n, W, m)
    for dx, dz in [(0, 0), (1, 0), (0, 1)]:
        w.set(23 + dx, 4, z0 + 1 + dz, W, 6)
    w.set(27, 4, z0 + 1, 1)
    w.set(27, 5, z0 + 1, W, 15)
    w.set(26, 4, z0 + 1, W, 15)
    w.set(28, 4, z0 + 1, W, 9)
    w.set(31, 4, z0 + 1, 1)
    w.set(31, 5, z0 + 1, W, 4)
    w.set(32, 4, z0 + 1, W, 4)
    w.set(33, 4, z0 + 1, 76, 5)  # a redstone torch next to the wire
    w.set(34, 4, z0 + 1, W, 11)
    w.set(34, 4, z0 + 2, 93, 0)  # a repeater below the wire
    row(w, z0 + 5, [(93, 0), (93, 5), (93, 10), (93, 15), (94, 1), (94, 6), (94, 11), (94, 12)])
    # a repeater locked from both sides by powered repeaters pointing at it
    w.set(10, 4, z0 + 8, 94, 1)
    w.set(11, 4, z0 + 8, 93, 0)
    w.set(12, 4, z0 + 8, 94, 3)
    w.set(15, 4, z0 + 8, 94, 3)
    w.set(16, 4, z0 + 8, 93, 6)  # facing 2: its sides are z - 1 and z + 1
    w.set(16, 4, z0 + 7, 94, 2)
    w.set(16, 4, z0 + 9, 94, 0)
    row(w, z0 + 11, [(149, 0), (149, 1), (149, 6), (150, 3), (150, 9), (149, 10), (150, 12), (149, 15)], step=2)


def zone_levers(w, z0):
    row(w, z0, [(69, m) for m in range(8)])
    row(w, z0 + 3, [(69, m) for m in range(8, 16)])
    row(w, z0 + 6, [(131, m) for m in (0, 1, 2, 3, 4, 5, 6, 7)])
    row(w, z0 + 9, [(131, m) for m in (8, 9, 10, 11, 12, 13, 14, 15)])
    # tripwires between two hooks, suspended and not
    w.set(8, 4, z0 + 12, 131, 7)
    for n, m in enumerate([6, 2, 6]):
        w.set(9 + n, 4, z0 + 12, 132, m)
    w.set(12, 4, z0 + 12, 131, 5)
    w.set(15, 4, z0 + 12, 131, 7)
    for n, m in enumerate([4, 0, 5]):
        w.set(16 + n, 4, z0 + 12, 132, m)
    w.set(19, 4, z0 + 12, 131, 5)
    w.set(22, 4, z0 + 12, 132, 0)  # alone
    w.set(24, 4, z0 + 12, 132, 6)
    w.set(24, 4, z0 + 13, 132, 6)
    w.set(24, 4, z0 + 14, 132, 6)
    w.set(26, 4, z0 + 12, 132, 4)


def zone_fire(w, z0, parts="abc", nmax=8, first=True, nmin=0):
    if "a" in parts:
        if first:
            w.set(8, 4, z0, 51, 0)
            w.set(10, 4, z0, 87)
            w.set(10, 5, z0, 51, 3)
        for n in range(nmin, nmax):
            x, y = 12 + n * 2, 6 + (n & 1)
            w.set(x - 1, y, z0, 5)
            w.set(x, y + 1, z0, 5)
            if n & 2:
                w.set(x + 1, y, z0, 5)
            if n & 4:
                w.set(x, y, z0 - 1, 5)
                w.set(x, y, z0 + 1, 5)
            w.set(x, y, z0, 51, n)
    if "b" in parts:
        for n in range(4):
            x = 12 + n * 2
            w.set(x, 7, z0 + 4, 51, 1)
            w.set(x, 7, z0 + 5, 5)
            w.set(x + 1, 7, z0 + 4, 5)
    if "c" in parts:
        w.set(8, 4, z0 + 4, 51, 0)
        w.set(8, 5, z0 + 4, 5)  # fire under a block
        w.set(9, 4, z0 + 7, 5)
        w.set(10, 4, z0 + 7, 51, 0)  # fire next to a flammable block on the ground


def zone_pistons(w, z0):
    sx = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)]
    for k, (bid, head) in enumerate([(29, 0), (33, 8)]):
        for f in range(6):
            x, z = 9 + f * 3, z0 + k * 6
            w.set(x, 5, z, bid, f)  # retracted
            ex, ez = 9 + f * 3, z0 + 12 + k * 6
            w.set(ex, 5, ez, bid, f | 8)
            w.set(ex + sx[f][0], 5 + sx[f][1], ez + sx[f][2], 34, f | head)


def zone_panes(w, z0):
    G, B = 102, 101
    # glass panes: plus, lines, corners, T, lone
    for dx, dz in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)]:
        w.set(10 + dx, 4, z0 + 1 + dz, G)
    for n in range(3):
        w.set(14 + n, 4, z0 + 1, G)
    for n in range(3):
        w.set(19, 4, z0 + n, G)
    for dx, dz in [(0, 0), (1, 0), (0, 1)]:
        w.set(22 + dx, 4, z0 + dz, G)
    w.set(26, 4, z0, G)
    for dx, dz in [(0, 0), (1, 0), (-1, 0), (0, 1)]:
        w.set(29 + dx, 4, z0 + 1 + dz, G)
    w.set(29, 5, z0 + 1, G)  # stacked
    w.set(26, 4, z0 + 3, 1)
    w.set(27, 4, z0 + 3, G)
    # iron bars
    for dx, dz in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)]:
        w.set(10 + dx, 4, z0 + 6 + dz, B)
    for n in range(3):
        w.set(14 + n, 4, z0 + 6, B)
    for dx, dz in [(0, 0), (1, 0), (0, 1)]:
        w.set(20 + dx, 4, z0 + 6 + dz, B)
    w.set(24, 4, z0 + 6, B)
    w.set(26, 4, z0 + 6, B)
    w.set(26, 5, z0 + 6, B)
    w.set(27, 4, z0 + 6, 1)
    # fence gates 0..7 and walls
    row(w, z0 + 10, [(107, m) for m in range(8)], step=3)
    w.set(8, 4, z0 + 10, 139, 0)
    w.set(10, 4, z0 + 10, 139, 0)
    w.set(10, 4, z0 + 12, 139, 0)
    w.set(10, 4, z0 + 14, 139, 0)
    w.set(13, 4, z0 + 9, 139, 0)
    w.set(13, 4, z0 + 11, 139, 0)
    for n in range(3):
        w.set(8 + n, 4, z0 + 16, 139, n & 1)
    w.set(9, 5, z0 + 16, 1)
    for dx, dz in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)]:
        w.set(16 + dx, 4, z0 + 16 + dz, 139, 0)
    for n in range(3):
        w.set(21, 4, z0 + 15 + n, 139, 1)
    w.set(21, 5, z0 + 17, 1)
    for dx, dz in [(0, 0), (1, 0), (0, 1)]:
        w.set(25 + dx, 4, z0 + 16 + dz, 139, 0)
    w.set(28, 4, z0 + 16, 139, 0)


def zone_misc2(w, z0):
    row(w, z0, [(127, m) for m in range(12)], step=2)
    row(w, z0 + 3, [(122, 0), (138, 0), (154, 0), (154, 2), (154, 3), (154, 4), (154, 5), (154, 8)])
    # fences and stairs (the shape bookkeeping of shouldRenderFace)
    for dx, dz in [(0, 0), (1, 0), (-1, 0), (0, 1)]:
        w.set(10 + dx, 4, z0 + 7 + dz, 85)
    for n in range(3):
        w.set(15 + n, 4, z0 + 7, 113)
    row(w, z0 + 11, [(53, m) for m in range(8)])
    row(w, z0 + 14, [(67, m) for m in range(0, 8)])
    w.set(8, 4, z0 + 17, 44, 0)
    w.set(10, 4, z0 + 17, 44, 8)
    w.set(12, 4, z0 + 17, 43, 0)
    w.set(14, 4, z0 + 17, 78, 3)
    w.set(16, 4, z0 + 17, 60, 7)


def chest(w, x, y, z, bid, meta):
    w.set(x, y, z, bid, meta)
    w.tile(x, y, z, "Chest", Items=lst(COMPOUND, []))


def zone_chests(w, z0):
    for n, m in enumerate((2, 3, 4, 5)):
        chest(w, 8 + n * 2, 4, z0, 54, m)
        chest(w, 16 + n * 2, 4, z0, 146, m)
    # double chests along x (the west one renders, facing 2 / 3), trapped and not
    for n, (x, m, bid) in enumerate([(8, 3, 54), (11, 2, 54), (14, 3, 54), (17, 2, 54), (20, 3, 146), (23, 2, 146)]):
        chest(w, x, 4, z0 + 3, bid, m)
        chest(w, x + 1, 4, z0 + 3, bid, m)
    # double chests along z (the north one renders, facing 4 / 5)
    for n, (x, m, bid) in enumerate([(8, 4, 54), (10, 5, 54), (12, 4, 146), (14, 5, 146)]):
        chest(w, x, 4, z0 + 6, bid, m)
        chest(w, x, 4, z0 + 7, bid, m)
    for n, m in enumerate((2, 3, 4, 5)):
        w.set(18 + n * 2, 4, z0 + 7, 130, m)
        w.tile(18 + n * 2, 4, z0 + 7, "EnderChest")


def sign(w, x, y, z, bid, meta, lines):
    w.set(x, y, z, bid, meta)
    w.tile(x, y, z, "Sign", **{f"Text{k + 1}": s(lines[k]) for k in range(4)})


def zone_signs(w, z0):
    texts = [["Hello", "World", "", "1.6.4"], ["\u00a7aGreen", "\u00a7lBold", "\u00a7nUnder", "\u00a7cRed"], ["", "", "centered", ""], ["MMMMMMMMMMMMMMM", "iiiiiiiiiiiiiii", "0123456789abcde", "wide text here!"]]
    for n in range(16):
        sign(w, 8 + (n % 8) * 2, 4, z0 + (n // 8) * 3, 63, n, texts[n % 4])
    for n, m in enumerate((2, 3, 4, 5)):
        sign(w, 8 + n * 2, 4, z0 + 7, 68, m, texts[n % 4])
    for k in range(6):
        w.set(18 + k, 4, z0 + 7, 0)


def skull(w, x, y, z, meta, typ, rot, extra=""):
    w.set(x, y, z, 144, meta)
    w.tile(x, y, z, "Skull", SkullType=b_(typ), Rot=b_(rot), ExtraType=s(extra))


def zone_skulls(w, z0):
    for n in range(16):
        skull(w, 8 + (n % 8) * 2, 4, z0 + (n // 8) * 3, 1, n % 5, n)
    for n, m in enumerate((2, 3, 4, 5)):
        for typ in range(5):
            skull(w, 8 + n * 2 + typ * 8 * (0), 4, z0 + 6 + typ * 2, m, typ, 0)


def zone_tables(w, z0):
    for n in range(4):
        w.set(10 + n * 3, 4, z0, 116)
        w.tile(10 + n * 3, 4, z0, "EnchantTable")
    w.set(10, 4, z0 + 3, 116)
    w.tile(10, 4, z0 + 3, "EnchantTable", CustomName=s("Named"))
    w.set(13, 4, z0 + 3, 1)


def world_blocks1():
    """The scene world of D155 step 6: every special render type in rows (see the scenes blocks1a ...)."""
    w = World()
    zone_doors_beds(w, 12)
    zone_misc(w, 36)
    zone_wire(w, 60)
    zone_levers(w, 84)
    zone_fire(w, 108)
    zone_pistons(w, 132)
    zone_panes(w, 156)
    zone_misc2(w, 180)
    zone_chests(w, 204)
    zone_signs(w, 220)
    zone_skulls(w, 320)
    zone_tables(w, 252)
    return w


def world_diode():
    """S3: repeaters with a (powered) comparator pointing at one of their sides (`RepeaterBlock.isLocked` reads the comparator's
    block entity, which the client never receives: output 0, so the repeater is not locked), and comparators that do not."""
    w = World()
    # (comparator id, metadata, dx of the comparator, repeater id, repeater metadata)
    groups = [(150, 1, -1, 93, 0), (149, 9, -1, 93, 0), (150, 3, 1, 94, 0), (150, 0, -1, 93, 0), (150, 1, -1, 94, 2), (149, 3, 1, 93, 0)]
    for n, (cid, cm, dx, rid, rm) in enumerate(groups):
        x = 10 + n * 3
        w.set(x, 4, 8, rid, rm)
        w.set(x + dx, 4, 8, cid, cm)
    w.set(28, 4, 28, 1)
    return w


def world_ents():
    """The scene world of D170 (entities): open flat grass with a stone block in the far corner (so the chunks exist)."""
    w = World()
    w.set(28, 4, 28, 1)
    return w


def world_ents_far():
    """Q20: the entity line-up of `ents_far`, 100+ blocks deep: a stone block every 32 blocks along z (so the chunks exist)."""
    w = World()
    for z in (28, 60, 92, 124):
        w.set(28, 4, z, 1)
    return w


def world_crack():
    """P25: blocks whose bounds are not the full cube, to be cracked: cakes (whole and bitten), a bottom slab, a top slab, a fence."""
    w = world_ents()
    w.set(15, 4, 4, 92, 0)
    w.set(17, 4, 4, 92, 3)
    w.set(19, 4, 4, 44, 0)
    w.set(21, 4, 4, 44, 8)
    w.set(23, 4, 4, 85, 0)
    return w


def world_ents_end():
    """D232: the entities world with the fire of two ender crystals (netherrack under fire: the crystal's `tick` puts fire where it stands,
    and the original client's copy of the world would show it at once) at (8, 6, 10) and (12, 6, 10)."""
    w = world_ents()
    for x in (8, 12):
        w.set(x, 5, 10, 87)
        w.set(x, 6, 10, 51)
    return w


def world_ents_lead():
    """D232: the entities world with a fence post at (12, 4, 8) (a lead's knot is hung on it)."""
    w = world_ents()
    w.set(12, 4, 8, 85)
    return w


def world_chest0():
    """Chests the world generator made (metadata 0, no facing yet): the renderer's `ChestBlock.updateState` gives each a facing from its
    neighbours (play-test 2: the Rust client panicked on them). Singles with a stone beside them (south, west, east, north), doubles along
    x and z (a stone row behind them), trapped chests."""
    w = World()
    w.set(28, 4, 28, 1)
    chest(w, 8, 4, 8, 54, 0)
    chest(w, 11, 4, 8, 54, 0)
    w.set(11, 4, 9, 1)
    chest(w, 14, 4, 8, 54, 0)
    w.set(13, 4, 8, 1)
    chest(w, 17, 4, 8, 54, 0)
    w.set(18, 4, 8, 1)
    chest(w, 20, 4, 8, 54, 0)
    w.set(20, 4, 7, 1)
    chest(w, 8, 4, 12, 54, 0)
    chest(w, 9, 4, 12, 54, 0)
    chest(w, 12, 4, 12, 54, 0)
    chest(w, 13, 4, 12, 54, 0)
    w.set(12, 4, 13, 1)
    w.set(13, 4, 13, 1)
    chest(w, 16, 4, 12, 54, 0)
    chest(w, 16, 4, 13, 54, 0)
    w.set(15, 4, 12, 1)
    chest(w, 19, 4, 12, 54, 0)
    chest(w, 19, 4, 13, 54, 0)
    w.set(20, 4, 13, 1)
    chest(w, 8, 4, 16, 146, 0)
    chest(w, 11, 4, 16, 146, 0)
    chest(w, 12, 4, 16, 146, 0)
    return w


def world_chestgrid():
    """Q3: a 6 x 6 grid of chests and trapped chests (the kind changes along the rows, with gaps), all facing south or east, and two ender
    chests: each chest's `updateShape` pairs it with the neighbours of its own kind (a trapped chest and a chest never pair)."""
    w = World()
    w.set(28, 4, 28, 1)
    for gx in range(6):
        for gz in range(6):
            k = (gx // 2 + gz) % 3
            if k == 2:
                continue
            chest(w, 8 + gx, 4, 8 + gz, 54 if k == 0 else 146, 3 if gz % 2 == 0 else 2)
    # pairs along z (facing 4 / 5), one of each kind
    for x, m, bid in [(20, 4, 54), (22, 5, 146)]:
        chest(w, x, 4, 8, bid, m)
        chest(w, x, 4, 9, bid, m)
    w.set(16, 4, 9, 130, 3)
    w.tile(16, 4, 9, "EnderChest")
    w.set(16, 4, 12, 130, 3)
    w.tile(16, 4, 12, "EnderChest")
    return w


def world_ents_shade():
    """P7-12: the entities world with a stone roof (y 7, x 10..26, z 4..14) over part of the line-up: the sky light under it falls off from the
    edges (a shaded entity), the rest of the grass is in full daylight."""
    w = World()
    w.set(28, 4, 28, 1)
    w.fill(10, 7, 4, 26, 7, 14, 1)
    return w


def world_ents_torch():
    """D170 entities under torch light: torches (placed standing on grass) in a row beside the line-up, a stone wall behind."""
    w = World()
    w.set(28, 4, 28, 1)
    for x in (9, 13, 17, 21, 25):
        w.set(x, 4, 7, 50, 5)
    w.fill(6, 4, 14, 27, 7, 14, 1)
    return w


def world_shine():
    """SHINE (emissive glow): a dark stone hall x 9..61, z 8..14 (interior y 4..6, sealed: no sky light), at night, seen along x from its west end. Powered
    redstone wire (power 15 down to 1) and powered rails where nothing gives light (the XP orbs of the scene hover there too), then powered repeaters and
    comparators (light 9), redstone ore, a redstone torch, and at the far end lava, a lit furnace, a jack o'lantern and glowstone."""
    w = World()
    w.day_time = 18000
    ox, oz = 8, 8  # (the saves hold region r.0.0 only: no negative chunk)
    w.fill(ox, 4, oz - 1, ox + 54, 8, oz + 7, 1)
    w.fill(ox + 1, 4, oz, ox + 53, 7, oz + 6, 0)
    for n in range(14):
        w.set(ox + 2 + n, 4, oz + 1, 55, 15 - n)
    for n in range(8):
        w.set(ox + 2 + n, 4, oz + 5, 27, 8)
    for n in range(6):
        w.set(ox + 18 + n * 2, 4, oz + 3, 94, n % 4 | (n % 4) << 2)
    w.set(ox + 30, 4, oz + 3, 150, 1)
    w.set(ox + 32, 4, oz + 3, 150, 1)
    w.set(ox + 36, 4, oz + 5, 73)
    w.set(ox + 38, 4, oz + 5, 73)
    w.set(ox + 40, 4, oz + 3, 76, 5)
    # the far end: light of its own
    w.fill(ox + 48, 3, oz + 1, ox + 50, 3, oz + 3, 11)
    w.set(ox + 52, 4, oz + 1, 62, 5)
    w.set(ox + 52, 4, oz + 3, 91, 4)
    w.set(ox + 52, 4, oz + 5, 89)
    return w


def world_slabs():
    """VK-S (slab_shading_fix): half blocks in corners. (1) a closed room x 10..16, z 10..16 (interior y 4..6) whose ceiling is a layer of
    top half wooden slabs (y 7) under stone, walls cobblestone, one torch; (2) a floor of bottom half slabs in the open (x 24..29,
    z 10..15, y 4) against a cobblestone wall (z 9); (3) a closed room x 40..46, z 10..16 whose floor is a layer of bottom half slabs (y 4),
    one torch; (4) a ceiling of upside-down wooden stairs in a closed room (x 52..58, z 10..16), one torch."""
    w = World()
    # (1) ceiling of top slabs
    w.fill(9, 4, 9, 17, 8, 17, 4)
    w.fill(10, 4, 10, 16, 7, 16, 0)
    w.fill(9, 8, 9, 17, 8, 17, 1)
    w.fill(10, 7, 10, 16, 7, 16, 126, 8)
    w.set(12, 4, 12, 50, 5)
    # (2) a floor of bottom slabs in the open
    w.fill(24, 4, 10, 29, 4, 15, 126, 0)
    w.fill(23, 4, 9, 30, 6, 9, 4)
    w.fill(26, 4, 12, 27, 4, 13, 44, 0)
    # (3) floor of bottom slabs in a closed room
    w.fill(39, 4, 9, 47, 8, 17, 4)
    w.fill(40, 4, 10, 46, 7, 16, 0)
    w.fill(39, 8, 9, 47, 8, 17, 1)
    w.fill(40, 4, 10, 46, 4, 16, 126, 0)
    w.set(44, 5, 14, 50, 5)
    # (4) a ceiling of upside-down stairs in a closed room (x 52..58, z 10..16), one torch
    w.fill(51, 4, 9, 59, 8, 17, 4)
    w.fill(52, 4, 10, 58, 7, 16, 0)
    w.fill(51, 8, 9, 59, 8, 17, 1)
    w.fill(52, 7, 10, 58, 7, 16, 53, 4)
    w.set(54, 4, 12, 50, 5)
    return w


def world_stairs():
    """PT9-STAIRS (slab_shading_fix on stairs): (1) in the open, a stone brick wall (x 10..24, z 12..14, y 4..10) with an eave of upside-down stone
    brick stairs in front of it (z 11, y 8; facings east, west, south, north in blocks of four), a cobblestone pillar under the eave (x 12), an
    alcove cut into the wall under the eave (x 16..17, y 4..7) and a ledge of upside-down stairs over it, the user's playtest picture;
    (2) a closed room x 30..42, z 10..22 (interior y 4..9) with a cornice of upside-down stone brick stairs under the stone ceiling (y 8, all four
    walls and the corners), normal stairs of all four facings and a few slabs on the floor, one torch; (3) in the open, a small stair garden
    (x 50..60, z 10..20): normal and upside-down stairs of every facing side by side, an L of stairs (a corner stair), a stair next to a bottom
    and a top slab, against a stone brick wall; (4) a closed torch-lit room (x 68..78, z 10..22) with stacks of stairs and slabs."""
    w = World()
    SB, SBS = 98, 109
    # (1) the wall with an eave
    w.fill(10, 4, 12, 24, 10, 14, SB)
    for k, x in enumerate(range(10, 25)):
        w.set(x, 8, 11, SBS, 4 | (k // 4) % 4)
    w.fill(12, 4, 11, 12, 7, 11, 4)
    w.fill(16, 4, 12, 17, 7, 13, 0)
    w.fill(16, 8, 12, 17, 8, 13, SBS, 4 | 3)
    w.fill(20, 4, 11, 20, 7, 11, SB)
    # (2) a closed room with a cornice
    w.fill(29, 3, 9, 43, 10, 23, SB)
    w.fill(30, 4, 10, 42, 9, 22, 0)
    w.fill(29, 9, 9, 43, 10, 23, 1)
    for x in range(30, 43):
        w.set(x, 8, 10, SBS, 4 | 2)
        w.set(x, 8, 22, SBS, 4 | 3)
    for z in range(11, 22):
        w.set(30, 8, z, SBS, 4 | 0)
        w.set(42, 8, z, SBS, 4 | 1)
    w.fill(30, 3, 10, 42, 3, 22, 98)  # a brick floor (the grass layer replaced)
    for k in range(4):
        w.set(33 + 2 * k, 4, 13, SBS, k)  # normal stairs, the four facings
        w.set(33 + 2 * k, 4, 15, SBS, 4 | k)  # the same upside down
    w.set(34, 4, 18, 44, 5)
    w.set(35, 4, 18, 44, 13)
    w.set(37, 4, 18, 44, 0)
    w.set(38, 4, 18, 53, 1)
    w.set(38, 4, 19, SBS, 0)
    w.set(38, 4, 20, SBS, 1)
    w.set(36, 4, 20, SBS, 2)
    w.set(36, 4, 21, SBS, 3)
    w.set(40, 4, 18, SBS, 0)
    w.set(41, 4, 18, SBS, 2)
    w.set(41, 4, 19, SBS, 2)
    for tx, tz in ((36, 16), (32, 12), (40, 12), (32, 21), (40, 21)):
        w.set(tx, 4, tz, 50, 5)
    # (3) a stair garden against a stone brick wall
    w.fill(49, 4, 20, 61, 8, 21, SB)
    for k in range(4):
        w.set(51 + 2 * k, 4, 18, SBS, k)
        w.set(51 + 2 * k, 3, 16, SB)
        w.set(51 + 2 * k, 4, 16, SBS, 4 | k)
    w.set(51, 4, 13, SBS, 0)
    w.set(52, 4, 13, SBS, 2)
    w.set(52, 4, 12, SBS, 0)
    w.set(55, 4, 13, 44, 5)
    w.set(56, 4, 13, SBS, 0)
    w.set(57, 4, 13, 44, 13)
    w.set(58, 5, 13, SBS, 4 | 0)
    w.set(58, 4, 13, SB)
    w.set(59, 5, 13, 44, 13)
    # stairs in niches of the wall (z 20) whose front cell is a slab or a stair: all their neighbours are solid or half blocks, vanilla reads them black
    w.set(53, 5, 20, SBS, 2)  # a stair, its step against the wall, a bottom slab in front
    w.set(53, 5, 19, 44, 5)
    w.set(57, 6, 20, SBS, 4 | 2)  # an upside-down stair, a top slab in front
    w.set(57, 6, 19, 44, 13)
    w.set(60, 5, 20, SBS, 2)  # a stair with a stair in front, facing along the wall
    w.set(60, 5, 19, SBS, 0)
    # (4) a closed room x 68..78 (interior y 4..8, torches in the corners) with a stack of stair bowls: normal stairs facing outwards round a bottom
    # slab centre, a ring of upside-down stairs on it and a ring of normal stairs on that, in the middle (x 72..74, z 17..19); a stair above a slab
    # and a slab above a stair at x 70
    w.fill(67, 3, 9, 79, 10, 23, SB)
    w.fill(68, 4, 10, 78, 9, 22, 0)
    w.fill(67, 9, 9, 79, 10, 23, 1)
    w.fill(68, 3, 10, 78, 3, 22, 98)
    for tx, tz in ((68, 10), (78, 10), (68, 22), (78, 22), (71, 15), (75, 15), (73, 21)):
        w.set(tx, 4, tz, 50, 5)
    for k, y in enumerate((4, 5, 6)):
        ud = 4 if k == 1 else 0
        w.set(73, y, 17, SBS, ud | 3)
        w.set(73, y, 19, SBS, ud | 2)
        w.set(72, y, 18, SBS, ud | 1)
        w.set(74, y, 18, SBS, ud | 0)
        for cx, cz in ((72, 17), (74, 17), (72, 19), (74, 19)):
            w.set(cx, y, cz, 44, 5 | (8 if k == 1 else 0))
    w.set(73, 4, 18, 44, 5)
    w.set(70, 4, 14, 44, 5)
    w.set(70, 5, 14, SBS, 4 | 0)
    w.set(70, 4, 16, SBS, 0)
    w.set(70, 5, 16, 44, 13)
    w.set(76, 4, 14, SBS, 1)
    w.set(76, 5, 14, SBS, 4 | 1)
    w.set(76, 6, 14, SBS, 1)
    return w


def world_tnt_cave():
    """Q26 leftover: a stone room (x 10..20, z 10..20, floor y 4, roof y 8: no sky light) whose only light is a standing torch
    at (19, 4, 15). Primed TNT in it: the block takes the entity's getBrightness (the torch's light at its cell)."""
    w = World()
    w.fill(9, 4, 9, 21, 8, 21, 1)
    w.fill(10, 4, 10, 20, 7, 20, 0)
    w.set(19, 4, 15, 50, 5)
    return w


def world_anim():
    """D202: the animated sprites (still and flowing water, lava, fire, a nether portal) in a row at z 8-10, and enchanting tables
    (z 24, one near the player's spot, one far)."""
    w = World()
    w.set(28, 4, 28, 1)
    w.fill(8, 3, 8, 10, 3, 10, 9)  # a still water pool (the grass layer replaced)
    w.set(12, 4, 9, 9)  # a lone water block: its sides show the flowing sprite
    w.fill(14, 3, 8, 16, 3, 10, 11)  # lava
    w.set(18, 4, 9, 11)
    for x in (20, 22):  # fire on netherrack
        w.set(x, 4, 9, 87)
        w.set(x, 5, 9, 51, 0)
    for x in range(24, 28):  # a nether portal in the x plane (seen from the south)
        for y in range(4, 9):
            edge = x in (24, 27) or y in (4, 8)
            w.set(x, y, 9, 49 if edge else 90, 0 if edge else 1)
    for pos in ((16, 4, 24), (30, 4, 24)):
        w.set(*pos, 116)
        w.tile(*pos, "EnchantTable")
    return w


def world_anim_mp():
    """D202: the multiplayer world (world_mp) with one more enchanting table at (273, 4, 264), 2.4 blocks from the standing spot
    (272.5, 262.5): the table of check_table_remote.py. The server sends no block entity for a table."""
    w = world_mp()
    w.set(273, 4, 264, 116)
    w.tile(273, 4, 264, "EnchantTable")
    return w


def world_water():
    """D176: a pool of still water, 3 blocks deep (the view from under it: the underwater overlay, fog and field of view)."""
    w = World()
    w.set(28, 4, 28, 1)
    w.fill(6, 4, 2, 26, 6, 22, 9)
    return w


def world_water_shore():
    """GLORDER: the pool of `water_pool` with a block of stone standing over its surface (x 15..17, y 7..8, z 10..11): the block outline seen
    from under the water (vanilla draws it before the water pass then)."""
    w = world_water()
    w.fill(15, 7, 10, 17, 8, 11, 1)
    return w


def world_water_survival():
    """GUI-AUDIT: the pool of `water_pool` in survival mode (the air bubbles of the status bars)."""
    w = world_water()
    w.game_type = 0
    return w


def world_pond():
    """D233: the entities world with a pond (still water, x 8..24, z 4..14, three blocks deep: the grass layer and the dirt under it
    replaced; the surface is at y 3.89): the fishing bobbers float in it."""
    w = world_ents()
    w.fill(8, 1, 4, 24, 3, 14, 9)
    return w


def world_ents_survival():
    """D214: the entities world in survival mode (the player's inventory screen is the survival one only there)."""
    w = world_ents()
    w.game_type = 0
    return w


def world_pistons():
    """D214: the moving piston blocks (scenes add them client-side with mb<N>): the extended bases that push stand here; the cells the
    moving blocks occupy are air in the save."""
    w = World()
    w.set(28, 4, 28, 1)
    w.set(12, 4, 8, 29, 13)  # a piston facing east, extended
    w.set(18, 4, 8, 29, 9)  # a piston facing up, extended
    return w


def world_bed():
    """D176: a bed (foot at z 8, head at z 9: facing 0) with a wall behind it, for the view from the pillow."""
    w = World()
    w.set(28, 4, 28, 1)
    w.set(16, 4, 8, 26, 0)
    w.set(16, 4, 9, 26, 8)
    w.fill(12, 4, 14, 20, 7, 14, 1)
    return w


def world_bed4():
    """P7-9: four beds, one of each facing, on open flat grass (foot, head): facing 0 (10,8)-(10,9), 1 (17,8)-(16,8), 2 (22,8)-(22,7),
    3 (28,8)-(29,8); a stone block in the far corner so the chunks exist."""
    w = World()
    w.set(28, 4, 28, 1)
    for foot, head, facing in (((10, 8), (10, 9), 0), ((17, 8), (16, 8), 1), ((22, 8), (22, 7), 2), ((28, 8), (29, 8), 3)):
        w.set(foot[0], 4, foot[1], 26, facing)
        w.set(head[0], 4, head[1], 26, 8 | facing)
    return w


def world_particles():
    """D178 particles: open flat grass; a row of blocks to hit (stone, dirt, grass, sand, planks, log, leaves, wool) at z 6."""
    w = World()
    w.set(28, 4, 28, 1)
    for n, bid in enumerate((1, 3, 2, 12, 5, 17, 18, 35)):
        w.set(10 + 2 * n, 4, 6, bid, 0)
    return w


def world_mp():
    """D179 part 3: the world of the multiplayer checks (tools/scripts/check_multiplayer_net.py). A stone floor (y 3) under open air,
    the world spawn at (264, 4, 250), and a ring of the blocks that open windows around the standing spot (272, 262) three
    blocks away in the eight directions, each with its block entity. Survival. All 32 x 32 chunks of the region file are written
    (plain grass over dirt, no liquid, no cave, no structure): the servers prepare a spawn area of 25 x 25 chunks and send 9 x 9, so
    no chunk is ever generated (the Rust server has no flat generator, so level.dat names the default one, which never runs)."""
    w = World()
    w.game_type = 0
    w.generator = "default"
    w.ring = 40
    w.fill(240, 3, 230, 300, 3, 300, 1)
    cx, cz = 272, 262
    empty = lst(COMPOUND, [])
    w.set(cx, 4, cz + 3, 58)  # crafting table, south
    w.set(cx - 3, 4, cz, 54, 5)  # chest, west
    w.tile(cx - 3, 4, cz, "Chest", Items=empty)
    w.set(cx + 3, 4, cz, 61, 4)  # furnace, east
    w.tile(cx + 3, 4, cz, "Furnace", BurnTime=sh(0), CookTime=sh(0), Items=empty)
    w.set(cx, 4, cz - 3, 23, 3)  # dispenser, north
    w.tile(cx, 4, cz - 3, "Trap", Items=empty)
    w.set(cx + 2, 4, cz + 2, 116)  # enchanting table
    w.tile(cx + 2, 4, cz + 2, "EnchantTable")
    w.set(cx - 2, 4, cz + 2, 117)  # brewing stand
    w.tile(cx - 2, 4, cz + 2, "Cauldron", BrewTime=sh(0), Items=empty)
    w.set(cx - 2, 4, cz - 2, 145, 0)  # anvil
    w.set(cx + 2, 4, cz - 2, 154, 0)  # hopper
    w.tile(cx + 2, 4, cz - 2, "Hopper", TransferCooldown=i(-1), Items=empty)
    # a cow standing still on the floor north of the spawn area (the entity checks hit it)
    w.entity("Cow", 262.5, 4.0, 256.5, Health=sh(10), HealF=f(10.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0), PersistenceRequired=b_(1),
             CustomNameVisible=b_(0), Leashed=b_(0),
             Age=i(0), InLove=i(0), ForcedAge=i(0))
    return w


def world_mp_render():
    """D227: the multiplayer world with a pool of still water (x 280 .. 290, z 262 .. 272, the floor's level) for the boats of the remote
    rendering checks (tools/scripts/check_multiplayer_net.py `remote_*`)."""
    w = world_mp()
    w.fill(280, 3, 262, 290, 3, 272, 9)
    return w


def world_mp_remote():
    """D232: the multiplayer world for the remote rendering checks of the entities a server tells the client about: a deep pool (water
    y 1 .. 3, x 280 .. 290, z 262 .. 272) with a squid and a slime in it, a chicken high up (it glides down slowly: its wings flap) and
    one on the ground, a slime on the floor, an ender crystal, an ender dragon, a wither, a pig on a lead tied to a fence post, a
    dispenser full of fire charges (facing north), a piston with a block over it, and a floating block with a platform (the anvil
    check: an anvil placed at its side falls). The checks put a redstone block next to the dispenser and the piston."""
    w = world_mp()
    # the pool: bedrock under it, three deep (the floor's stone is replaced)
    w.fill(280, 1, 262, 290, 3, 272, 9)
    w.fill(280, 0, 262, 290, 0, 272, 7)
    mob = dict(Health=sh(20), HealF=f(20.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
               PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0))
    baby = dict(Age=i(0), InLove=i(0), ForcedAge=i(0))
    w.entity("Chicken", 268.5, 200.0, 262.5, OnGround=b_(0), IsChickenJockey=b_(0), EggLayTime=i(6000), **mob, **baby)
    w.entity("Chicken", 266.5, 4.0, 266.5, EggLayTime=i(6000), **mob, **baby)
    w.entity("Squid", 285.5, 2.0, 267.5, **mob)
    w.entity("Slime", 288.5, 2.0, 265.5, Size=i(1), wasOnGround=b_(0), **mob)
    w.entity("Slime", 276.5, 4.0, 270.5, Size=i(2), wasOnGround=b_(1), **mob)
    w.entity("WitherBoss", 242.5, 10.0, 232.5, Invul=i(0), **mob)
    # a cow for it to shoot at (far from everything else the checks watch)
    w.entity("Cow", 250.5, 4.0, 238.5, **mob, **baby)
    # a pig on a lead tied to a fence post (the knot is made when the chunk loads)
    w.set(262, 4, 258, 85)
    w.entity("Pig", 263.5, 4.0, 259.5, Saddle=b_(0), Leashed=b_(1), Leash=comp(X=i(262), Y=i(4), Z=i(258)),
             **{k: v for k, v in mob.items() if k != "Leashed"}, **baby)
    # the dispenser faces north and holds fire charges
    w.set(272, 4, 259, 23, 2)
    w.tile(272, 4, 259, "Trap", Items=lst(COMPOUND, [comp(Slot=b_(0), id=sh(385), Count=b_(64), Damage=sh(0))]))
    # a piston facing up with a stone block over it
    w.set(275, 4, 265, 33, 1)
    w.set(275, 5, 265, 1)
    # a floating block with a platform beside it, for the falling anvil
    w.fill(274, 39, 253, 278, 39, 256, 1)
    w.set(276, 40, 258, 1)
    return w


def world_mp_mobs():
    """D237: the multiplayer world for the checks of the mobs' own client tick (tools/scripts/check_multiplayer_net.py `remote_mobs`): near
    the standing spot (273.5, 254.5) two sheep, a blaze hovering over the floor, a bat hanging under a stone block, and a wild wolf in a
    fenced pen with a one-deep pool (it gets wet in the water and shakes on the ground)."""
    w = world_mp()
    mob = dict(Health=sh(20), HealF=f(20.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
               PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0))
    baby = dict(Age=i(0), InLove=i(0), ForcedAge=i(0))
    w.entity("Sheep", 268.5, 4.0, 251.5, Sheared=b_(0), Color=b_(0), **mob, **baby)
    w.entity("Sheep", 270.5, 4.0, 249.5, Sheared=b_(0), Color=b_(0), **mob, **baby)
    w.entity("Blaze", 276.5, 5.0, 249.5, **mob)
    # the bat: a stone block over its cell
    w.set(278, 7, 252, 1)
    w.entity("Bat", 278.5, 6.1, 252.5, BatFlags=b_(1), **mob)
    # the pen: fence round a 5 x 5 floor with the pool (water over the stone, 3 x 3) in the middle
    for x in range(284, 291):
        for z in range(249, 256):
            if x in (284, 290) or z in (249, 255):
                w.set(x, 4, z, 85)
    w.fill(286, 3, 251, 288, 3, 253, 9)
    w.entity("Wolf", 287.5, 4.0, 252.5, Angry=b_(0), Sitting=b_(0), Owner=s(""), **mob, **baby)
    return w


def world_mp_dragon():
    """D232: the multiplayer world with an ender dragon flying over a crystal that heals it (a wither skull meeting a dragon's part is
    not ported on the server, so the wither has a world of its own: `mp_remote`)."""
    w = world_mp()
    mob = dict(Health=sh(200), HealF=f(200.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
               PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0))
    w.entity("EnderCrystal", 270.5, 8.0, 246.5)
    w.entity("EnderDragon", 266.5, 30.0, 238.5, **mob)
    return w


def world_mp_end():
    """D232: the multiplayer world with a completed end portal (frames with their eyes, the portal blocks in the 3 x 3 hole) at
    x 258 .. 260, z 262 .. 264 and a gap in the ring at (257, 4, 263) to walk in by: the way into the End, for the check that what the
    player breaks and places in the End is shown."""
    w = world_mp()
    for x in (258, 259, 260):
        w.set(x, 4, 261, 120, 4)
        w.set(x, 4, 265, 120, 4)
    for z in (262, 263, 264):
        if z != 263:
            w.set(257, 4, z, 120, 4)
        w.set(261, 4, z, 120, 4)
        for x in (258, 259, 260):
            w.set(x, 4, z, 119, 0)
    return w


def world_mp_ents():
    """D195 part 3: the multiplayer world with a tame, saddled horse and a villager whose offers are known (cobblestone x8 for an
    emerald; two sticks and a coal for a diamond): the horse and trade windows of check_multiplayer_net.py."""
    w = world_mp()
    mob = dict(Health=sh(20), HealF=f(20.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
               PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0), Age=i(0), InLove=i(0), ForcedAge=i(0))

    def stack(item, n):
        return comp(id=sh(item), Count=b_(n), Damage=sh(0))

    w.entity("EntityHorse", 276.5, 4.0, 252.5, EatingHaystack=b_(0), Bred=b_(0), ChestedHorse=b_(0), HasReproduced=b_(0), Type=i(0), Variant=i(0),
             Temper=i(0), Tame=b_(1), OwnerName=s("McHorser"), SaddleItem=stack(329, 1), **mob)
    offers = comp(Recipes=lst(COMPOUND, [comp(buy=stack(4, 8), sell=stack(388, 1), uses=i(0), maxUses=i(7)),
                                         comp(buy=stack(280, 2), buyB=stack(263, 1), sell=stack(264, 1), uses=i(0), maxUses=i(7))]))
    w.entity("Villager", 270.5, 4.0, 256.5, Profession=i(0), Riches=i(0), Offers=offers, **mob)
    return w


# D204: the stations of the TNT crater checks (tools/scripts/check_tnt_crater.py): (x, z of the TNT block, kind). The TNT block is at
# (x, 4, z), the wall (x - 7 .. x + 7, 4 .. 10, z + 2 .. z + 6), the player stands at (x + 0.5, z - 3.5). The stations are near the
# origin on purpose: a client that read the explosion packet's cells wrongly (the blast's own cell added twice) removes a copy of the crater
# displaced by (x, 4, z) from where it belongs, and that copy is inside its view only here. The witnesses are stone boxes where those
# copies would fall (`TNT_WITNESS`: x0, z0, x1, z1 at y 4 .. 18).
TNT_STATIONS = [(24, 24, "layers"), (56, 24, "mix"), (24, 56, "water"), (88, 24, "chain")]
TNT_WITNESS = [(38, 40, 58, 60), (102, 40, 122, 60), (38, 105, 58, 125)]


def world_d210(portal=False):
    """D210 on the integrated server (tools/scripts/check_d210.py, check_remesh.py): the stone floor of `mp_net` (y 3, 240..300 x 230..300)
    under open air, the world spawn at (264, 4, 250) (a new player appears within 10 blocks of it). Survival, commands allowed. `portal`: the
    floor is at y 69 instead (no slime spawns below y 40 when nothing is there to stand on; slimes killed the player on the y 3 floor in a
    slime chunk) with an obsidian frame for a nether portal in the x-y plane at z 236, north of every place a player can appear: columns
    x 262 / 265, rows y 69 / 73 (the bottom row is flush with the floor; the portal is 2 wide, 3 high; flint and steel on the top of the bottom row lights it); spawn (264, 70, 250)."""
    w = World()
    w.game_type = 0
    w.generator = "default"
    w.ring = 40
    if portal:
        w.fill(240, 69, 230, 300, 69, 300, 1)
        w.fill(262, 69, 236, 265, 69, 236, 49)
        w.fill(262, 73, 236, 265, 73, 236, 49)
        w.fill(262, 70, 236, 262, 72, 236, 49)
        w.fill(265, 70, 236, 265, 72, 236, 49)
    else:
        w.fill(240, 3, 230, 300, 3, 300, 1)
    return w


def world_d210_portal():
    return world_d210(portal=True)


def world_p7portal():
    """P7-1 (tools/scripts/measure_p7_portal.py): `d210portal` with the portal already lit (blocks 90, metadata 1 = the x-y plane: x 263..264,
    y 70..72, z 236) and a creative level (game type 1, commands allowed), so the original and the Rust client start from the same save."""
    w = world_d210(portal=True)
    w.game_type = 1
    w.fill(263, 70, 236, 264, 72, 236, 90, 1)
    return w


def world_occl():
    """C1 (occlusion culling that changes no pixel): walls with windows and things behind them. Wall A (stone, x 4..43, z 10..13, 5 high) has a
    1 x 2 window at x 20 and a 1 x 1 window at x 30; behind it (z 15) chests, a standing sign and skulls; a barrier row at z 32 of
    glass / leaves / fences / a slab / stairs / iron bars / a pane (three cells each, x 9..29, two high); a low wall at z 40."""
    w = World()
    w.fill(4, 4, 10, 43, 8, 13, 1)
    w.fill(20, 4, 10, 20, 5, 13, 0)
    w.fill(30, 5, 10, 30, 5, 13, 0)
    chest(w, 22, 4, 15, 54, 3)
    chest(w, 14, 4, 15, 54, 3)
    chest(w, 20, 4, 15, 54, 3)
    sign(w, 18, 4, 15, 63, 0, ["Behind", "the wall", "", "1.6.4"])
    skull(w, 26, 4, 15, 1, 0, 4)
    skull(w, 28, 4, 15, 1, 2, 8)
    # the barrier row (z 32): the block id and metadata of each three-cell segment, two high (the slab one high)
    for n, (bid, meta) in enumerate([(20, 0), (18, 0), (85, 0), (44, 0), (67, 2), (101, 0), (102, 0)]):
        for x in range(9 + n * 3, 12 + n * 3):
            for y in (4, 5):
                if bid == 44 and y == 5:
                    continue
                w.set(x, y, 32, bid, meta)
    # a free-standing wall to hide behind and a low one for the shadows
    w.fill(4, 4, 40, 40, 5, 40, 1)
    w.set(28, 4, 28, 1)
    return w


CAVE_KINDS = ["pig", "cow", "zombie", "skeleton", "creeper", "spider", "sheep", "villager", "chicken", "wolf"]


def cave_rooms():
    """The rooms of `occl_caves`: a 4 x 4 grid, each 10 x 4 x 10 (y 6 .. 9) inside a stone slab (y 4 .. 30)."""
    return [(4 + i * 15, 4 + j * 15) for i in range(4) for j in range(4)]


def world_occl_caves():
    """C1 benchmark: a stone slab 64 x 64 and 27 deep (y 4 .. 30) with sixteen rooms in it (y 6 .. 9), six chests along the north wall of
    each; the scene `occl_caves` puts about 500 mobs in the rooms and the camera above the slab. Creative."""
    w = World()
    w.ring = 1
    w.fill(0, 4, 0, 63, 30, 63, 1)
    for x0, z0 in cave_rooms():
        w.fill(x0, 6, z0, x0 + 9, 9, z0 + 9, 0)
        for k in range(6):
            chest(w, x0 + 1 + k, 6, z0, 54, 3)
        # light: glowstone in the room (as blocks, so the light is baked into the saved chunks)
        for dx, dz in ((2, 3), (7, 3), (2, 7), (7, 7)):
            w.set(x0 + dx, 9, z0 + dz, 89)
    return w


def world_tnt():
    """D204: four stations on a stone floor (y 3) under open air, each a TNT block in front of a wall five thick and seven high:
    layers (stone, dirt, sand, gravel, cobblestone, planks, glass from the floor up) with an obsidian shield in its middle and
    glass / planks behind it; mix (a seeded random mix of the blocks that differ most in blast resistance: tough ones too);
    water (the layered wall, a curtain of water in front of it); chain (a cluster of TNT blocks, the first is lit). Creative."""
    import random
    w = World()
    w.game_type = 1
    w.generator = "default"
    w.ring = 40
    w.fill(0, 3, 0, 140, 3, 140, 1)
    for x0, z0, x1, z1 in TNT_WITNESS:
        w.fill(x0, 4, z0, x1, 18, z1, 1)
    rnd = random.Random(204)
    palette = [1, 1, 1, 3, 12, 13, 4, 5, 20, 17, 18, 24, 45, 82, 98, 35, 42, 47, 7, 49, 85, 102]
    for x, z, kind in TNT_STATIONS:
        for xx in range(x - 7, x + 8):
            for y in range(4, 11):
                for zz in range(z + 2, z + 7):
                    if kind == "mix":
                        w.set(xx, y, zz, rnd.choice(palette))
                    else:
                        w.set(xx, y, zz, [1, 3, 12, 13, 4, 5, 20][y - 4])
            if kind != "mix":
                for y in range(4, 7):
                    w.set(xx, y, z + 7, 20 if xx % 2 else 5)
        if kind in ("layers", "chain"):
            w.fill(x - 3, 4, z + 5, x + 3, 8, z + 5, 49)  # the obsidian shield
        if kind == "water":
            w.fill(x - 3, 4, z + 1, x + 3, 5, z + 1, 9)  # a curtain of water two high between the TNT and the wall
        if kind == "chain":
            for dx in (-1, 0, 1):
                for dy in (0, 1):
                    w.set(x + dx, 4 + dy, z, 46)
                    w.set(x + dx, 4 + dy, z - 1, 46)
        else:
            w.set(x, 4, z, 46)
    return w


def world_outline():
    """D209 (block outlines): a stage at z 11-13 (one block of each outline scene, with the wall it needs) and, from z 40 on,
    every block id (the whole 16 metadata values for each) two apart in a grid: x = 2 + 2 * meta, z = 40 + 2 * row, for
    the `outlinedump` scenes (the shape of each block against the original's)."""
    w = World()
    w.set(28, 4, 28, 1)
    # vine on a stone wall (bit 4: against the block to the north)
    w.set(8, 4, 11, 1)
    w.set(8, 4, 12, 106, 4)
    w.set(12, 4, 12, 120, 0)
    w.set(14, 4, 12, 50, 5)
    w.set(16, 4, 11, 1)
    w.set(16, 4, 12, 50, 3)
    for x in (18, 19, 20):
        w.set(x, 4, 12, 102)
    for x, z in ((22, 12), (23, 12), (23, 13)):
        w.set(x, 4, z, 101)
    w.set(26, 4, 12, 92, 2)
    w.set(28, 4, 11, 1)
    w.set(28, 4, 12, 131, 0)
    w.set(30, 4, 12, 53, 0)
    w.set(32, 3, 12, 12)
    w.set(32, 4, 12, 81)
    for x, z in ((34, 12), (35, 12), (34, 13)):
        w.set(x, 4, z, 85)
    w.set(36, 4, 11, 1)
    w.set(36, 4, 12, 65, 3)
    w.set(38, 4, 12, 44, 8)
    # the grid
    skip = {8, 9, 10, 11, 36, 51, 90, 95, 119}
    ids = [b for b in sorted(PROPS) if b not in skip]
    for row_n, bid in enumerate(ids):
        z = 40 + 2 * row_n
        for meta in range(16):
            w.set(2 + 2 * meta, 4, z, bid, meta)
    return w


def world_packs():
    """RP1: blocks the test packs change, in two rows: stone, dirt, cobblestone, glass, leaves and grass at z 9 (y 4), a lava pool and a
    water pool at z 13."""
    w = World()
    w.set(28, 4, 28, 1)
    for n, (bid, meta) in enumerate(((1, 0), (3, 0), (4, 0), (20, 0), (18, 0), (2, 0))):
        w.set(14 + 2 * n, 4, 9, bid, meta)
    w.fill(14, 3, 13, 16, 3, 13, 11)
    w.fill(20, 3, 13, 22, 3, 13, 9)
    return w


WORLDS = {"d210": (world_d210, (264, 4, 250)), "d210portal": (world_d210_portal, (264, 70, 250)), "anim": (world_anim, (16, 4, 4)), "anim_mp": (world_anim_mp, (264, 4, 250)), "mp_net_ents": (world_mp_ents, (264, 4, 250)), "bed": (world_bed, (16, 4, 8)), "bed4": (world_bed4, (16, 4, 8)), "blocks1": (world_blocks1, (20, 4, 8)), "chest0": (world_chest0, (16, 4, 8)), "chestgrid": (world_chestgrid, (16, 4, 8)), "ents": (world_ents, (16, 4, 8)), "crack": (world_crack, (16, 4, 8)), "ents_survival": (world_ents_survival, (16, 4, 8)), "pond": (world_pond, (16, 4, 8)), "ents_end": (world_ents_end, (16, 4, 8)), "ents_lead": (world_ents_lead, (16, 4, 8)), "ents_torch": (world_ents_torch, (16, 4, 8)), "mp_net": (world_mp, (264, 4, 250)), "outline": (world_outline, (16, 4, 8)), "particles": (world_particles, (16, 4, 8)), "pistons": (world_pistons, (16, 4, 8)), "water_pool": (world_water, (16, 4, 8)), "water_survival": (world_water_survival, (16, 4, 8)), "tnt": (world_tnt, (24, 4, 18)), "mp_render": (world_mp_render, (264, 4, 250)), "mp_remote": (world_mp_remote, (264, 4, 250)), "mp_mobs": (world_mp_mobs, (264, 4, 250)), "mp_dragon": (world_mp_dragon, (264, 4, 250)), "mp_end": (world_mp_end, (264, 4, 250))}


WORLDS["packs"] = (world_packs, (16, 4, 4))
WORLDS["water_shore"] = (world_water_shore, (16, 4, 8))
WORLDS["ents_far"] = (world_ents_far, (8, 4, 8))
WORLDS["occl"] = (world_occl, (20, 4, 3))
WORLDS["occl_caves"] = (world_occl_caves, (32, 31, 40))
WORLDS["ents_shade"] = (world_ents_shade, (16, 4, 8))
WORLDS["tnt_cave"] = (world_tnt_cave, (16, 4, 11))
WORLDS["slabs"] = (world_slabs, (13, 4, 13))
WORLDS["shine"] = (world_shine, (9, 4, 11))
WORLDS["stairs"] = (world_stairs, (16, 4, 6))
WORLDS["diode"] = (world_diode, (16, 4, 4))
WORLDS["p7portal"] = (world_p7portal, (264, 70, 250))


def world_be_grid():
    """GP-2 BE-1 bench and picture gate: a 24 x 24 field of block entities, three blocks apart (x 8 .. 77, z 8 .. 77): single and trapped chests in all four
    facings, doubles along x, ender chests, standing and wall signs, skulls; every sixth row has a stone wall (two high) in front of it so that part of the
    field is hidden from a camera at the north edge. About 520 block entities; all of them within 64 blocks of a camera at (43, 12, 4)."""
    w = World()
    w.ring = 3
    texts = [["Hello", "World", "", "1.6.4"], ["§aGreen", "§lBold", "§nUnder", "§cRed"], ["", "", "centered", ""], ["MMMMMMMMMMMMMMM", "iiiiiiiiiiiiiii", "0123456789abcde", "wide text here!"]]
    for gx in range(24):
        for gz in range(24):
            x, z = 8 + gx * 3, 8 + gz * 3
            k = (gx * 5 + gz * 3) % 9
            m = (2, 3, 4, 5)[(gx + gz * 2) % 4]
            if k == 0 or k == 7:
                chest(w, x, 4, z, 54, m)
            elif k == 1:
                chest(w, x, 4, z, 146, m)
            elif k == 2:
                chest(w, x, 4, z, 54, 3)
                chest(w, x + 1, 4, z, 54, 3)
            elif k == 3:
                w.set(x, 4, z, 130, m)
                w.tile(x, 4, z, "EnderChest")
            elif k == 4:
                sign(w, x, 4, z, 63, (gx + gz) % 16, texts[(gx + gz) % 4])
            elif k == 5:
                w.set(x, 4, z - 1, 1)
                sign(w, x, 4, z, 68, 3, texts[(gx * 2 + gz) % 4])
            elif k == 6:
                skull(w, x, 4, z, 1, (gx + gz) % 5, (gx * 3 + gz) % 16)
    for gz in range(5, 24, 6):
        w.fill(8, 4, 8 + gz * 3 - 1, 78, 5, 8 + gz * 3 - 1, 1)
    return w


WORLDS["be_grid"] = (world_be_grid, (43, 4, 4))


def world_mp_bonemeal():
    """P8-1: the multiplayer world (world_mp, survival) with four bone meal targets in a column at x 250 (y 4) over the stone floor, a
    player standing two blocks east of each (x 252.5, z + 0.5) and looking west at it: grass (over dirt), a sapling (over dirt), wheat and
    a carrot (over farmland, wet). tools/scripts/check_p8_1_bonemeal.py."""
    w = world_mp()
    w.set(250, 4, 250, 2)
    w.set(250, 3, 250, 3)
    w.set(250, 4, 252, 6, 0)
    w.set(250, 3, 252, 3)
    w.set(250, 4, 254, 59, 0)
    w.set(250, 3, 254, 60, 7)
    w.set(250, 4, 256, 141, 0)
    w.set(250, 3, 256, 60, 7)
    return w


WORLDS["mp_bonemeal"] = (world_mp_bonemeal, (264, 4, 250))


def world_mp_bonemeal_creative():
    """P8-1: world_mp_bonemeal in creative (game type 1)."""
    w = world_mp_bonemeal()
    w.game_type = 1
    return w


WORLDS["mp_bonemeal_creative"] = (world_mp_bonemeal_creative, (264, 4, 250))


def world_beacon():
    """VK-D (the `beacon_beam` look scene): a one-layer iron pyramid (the grass layer replaced) with a beacon on it, the sky open. The
    server's beacon tick finds the pyramid (level 1) in the captured 200 ticks, so the saved block entity is active."""
    w = World()
    w.set(28, 4, 28, 1)
    w.fill(15, 3, 15, 17, 3, 17, 42)
    w.set(16, 4, 16, 138)
    w.tile(16, 4, 16, "Beacon", Levels=i(0), Primary=i(0), Secondary=i(0))
    return w


WORLDS["beacon"] = (world_beacon, (16, 4, 8))


def world_blook():
    """BEACON-LOOK (`tools/scripts/beacon_look_shots.py`): three active beacons on one-layer iron pyramids (x 8, 16, 24 at z 16, the saved level 1 makes
    them active): a plain one (x 8), one with a red stained glass block at y 10 and a blue stained pane at y 14 in its column (x 16: the beam is
    white, red, then the average of red and blue), and one with a block of vanilla glass and a stone block in its column (x 24: no tint)."""
    w = World()
    if os.environ.get("BLOOK_TIME"):
        w.total_time = int(os.environ["BLOOK_TIME"])
    for x in (8, 16, 24):
        w.fill(x - 1, 3, 15, x + 1, 3, 17, 42)
        w.set(x, 4, 16, 138)
        w.tile(x, 4, 16, "Beacon", Levels=i(1), Primary=i(0), Secondary=i(0))
    w.set(16, 10, 16, 201, 14)
    w.set(16, 14, 16, 202, 11)
    w.set(24, 10, 16, 20)
    w.set(24, 14, 16, 1)
    return w


WORLDS["blook"] = (world_blook, (16, 4, 8))


def world_inblock(game_type=1):
    """P8-6 (check_p8_6_inside.py): blocks around the player's cell, in a row at z 248 (every x / z is the layout below plus 240 - the region
    file has no negative chunks and the Rust server has no flat generator, so the default one is named and all chunks near the spawn
    are written): a stone column two high at x 264, a stone at the head height only at 268, glass two high at 272, a bottom slab at 276,
    a 1x1 hole two deep at 284, a stone platform (x 288..290, z 248..250, top y 5) and a stone at y 6 at 292 (above a standing player's head)."""
    w = World()
    w.generator = "default"
    w.ring = 14
    w.game_type = game_type
    ox, oz = 240, 240
    w.fill(ox + 24, 4, oz + 8, ox + 24, 5, oz + 8, 1)
    w.set(ox + 28, 5, oz + 8, 1)
    w.fill(ox + 32, 4, oz + 8, ox + 32, 5, oz + 8, 20)
    w.set(ox + 36, 4, oz + 8, 44, 0)
    w.fill(ox + 44, 2, oz + 8, ox + 44, 3, oz + 8, 0)
    w.fill(ox + 48, 4, oz + 8, ox + 50, 4, oz + 10, 1)
    w.set(ox + 52, 6, oz + 8, 1)
    return w


WORLDS["inblock"] = (world_inblock, (256, 4, 248))
WORLDS["inblock_survival"] = (lambda: world_inblock(0), (256, 4, 248))


def world_dighold(game_type=0):
    """DIGHOLD (check_dig_hold.py, playtest 2026-10-21): rows of blocks with an instant break time on a one-block ledge of grass (top y 5, the
    player's eye 5.62 is level with them), every x / z shifted by 240 like `inblock`'s: tall grass at z 248, dandelions at z 252, torches at
    z 256, x 264 .. 277, and the same rows one block either side (not in the ray)."""
    w = World()
    w.generator = "default"
    w.ring = 14
    w.game_type = game_type
    ox, oz = 240, 240
    for z, (bid, meta) in ((oz + 8, (31, 1)), (oz + 12, (37, 0)), (oz + 16, (50, 5))):
        for dz in (-1, 0, 1):
            w.fill(ox + 24, 4, z + dz, ox + 37, 4, z + dz, 2)
            for x in range(ox + 24, ox + 38):
                w.set(x, 5, z + dz, bid, meta)
    return w


WORLDS["dighold"] = (world_dighold, (256, 4, 248))
WORLDS["dighold_creative"] = (lambda: world_dighold(1), (256, 4, 248))


def world_useon(game_type=0):
    """P8-6b (check_p8_6b_useon.py): one spot per held item (tools/screens/useon_cases.py), each a floor block with what the case needs
    around it, over the superflat grass at y 3; every x / z is shifted like `inblock`'s."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import useon_cases
    w = World()
    w.generator = "default"
    w.ring = 14
    w.game_type = game_type
    for name in useon_cases.NAMES:
        for x, y, z, bid, meta in useon_cases.blocks(name):
            w.set(x, y, z, bid, meta)
    return w


WORLDS["useon"] = (world_useon, (256, 4, 248))
WORLDS["useon_creative"] = (lambda: world_useon(1), (256, 4, 248))


def world_movecourse(game_type=1):
    """MVAUDIT (check_move_audit.py): eight arenas of movement terrain (tools/screens/move_course.py), every x / z shifted like `inblock`'s."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import move_course
    w = World()
    w.generator = "default"
    w.ring = 14
    w.game_type = game_type
    move_course.apply(w)
    return w


def world_soundcourse(game_type=1):
    """SNDAUDIT (check_sound_audit.py): four arenas of floors, pillars and blocks (tools/screens/sound_course.py), every x / z shifted like `inblock`'s."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import sound_course
    w = World()
    w.generator = "default"
    w.ring = 14
    w.game_type = game_type
    sound_course.apply(w)
    return w


WORLDS["soundcourse"] = (world_soundcourse, (270, 4, 270))
WORLDS["soundcourse_survival"] = (lambda: world_soundcourse(0), (270, 4, 270))
WORLDS["movecourse"] = (world_movecourse, (270, 4, 270))
WORLDS["movecourse_survival"] = (lambda: world_movecourse(0), (270, 4, 270))


def world_spawners():
    """P7-6: a row of mob spawners (block 52) of different mobs, each with `RequiredPlayerRange` 0 (nobody is ever near: the server spawns
    nothing, the client makes no particles and the display mob stands at rotation 0) and the packet-132 data a client gets."""
    w = World()
    w.set(28, 4, 28, 1)
    rows = [(8, ["Pig", "Zombie", "Skeleton", "Creeper", "Spider", "Blaze", "Enderman", "Villager", "Sheep"]),
            (11, ["LavaSlime", "Slime", "Cow", "Wolf", "Ghast", "Witch", "Squid"])]
    for z, mobs in rows:
        for n, mob in enumerate(mobs):
            x = 8 + 2 * n
            w.set(x, 4, z, 52)
            w.tile(x, 4, z, "MobSpawner", EntityId=s(mob), Delay=sh(20), MinSpawnDelay=sh(200), MaxSpawnDelay=sh(800), SpawnCount=sh(4),
                   MaxNearbyEntities=sh(6), RequiredPlayerRange=sh(0), SpawnRange=sh(4))
    return w


WORLDS["spawners"] = (world_spawners, (16, 4, 4))


def world_mp_containers():
    """Container audit (tools/scripts/check_containers.py): `mp_net_ents` (a villager with two known offers) plus a double chest, an ender chest,
    a beacon on a one-layer iron pyramid, a dropper, a chested tame donkey (instead of the plain horse), a chest minecart and a hopper minecart,
    all within reach of the standing spot (272.5, 262.5)."""
    w = world_mp()
    cx, cz = 272, 262
    mob = dict(Health=sh(20), HealF=f(20.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
               PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0), Age=i(0), InLove=i(0), ForcedAge=i(0))

    def stack(item, n):
        return comp(id=sh(item), Count=b_(n), Damage=sh(0))

    chest(w, cx + 3, 4, cz + 1, 54, 5)
    chest(w, cx + 3, 4, cz + 2, 54, 5)
    w.set(cx - 3, 4, cz - 1, 130, 5)
    w.tile(cx - 3, 4, cz - 1, "EnderChest")
    w.fill(cx - 4, 3, cz + 1, cx - 2, 3, cz + 3, 42)
    w.set(cx - 3, 4, cz + 2, 138)
    w.tile(cx - 3, 4, cz + 2, "Beacon", Levels=i(0), Primary=i(0), Secondary=i(0))
    w.set(cx + 1, 4, cz + 3, 158, 3)
    w.tile(cx + 1, 4, cz + 3, "Dropper", Items=lst(COMPOUND, []))
    w.entity("EntityHorse", 276.5, 4.0, 252.5, EatingHaystack=b_(0), Bred=b_(0), ChestedHorse=b_(1), HasReproduced=b_(0), Type=i(1), Variant=i(0),
             Temper=i(0), Tame=b_(1), OwnerName=s("McConts"), SaddleItem=stack(329, 1), Items=lst(COMPOUND, []), **mob)
    offers = comp(Recipes=lst(COMPOUND, [comp(buy=stack(4, 8), sell=stack(388, 1), uses=i(0), maxUses=i(7)),
                                         comp(buy=stack(280, 2), buyB=stack(263, 1), sell=stack(264, 1), uses=i(0), maxUses=i(7))]))
    w.entity("Villager", 270.5, 4.0, 256.5, Profession=i(0), Riches=i(0), Offers=offers, **mob)
    # the carts (Pos is the centre: 0.35 above the floor) stand on the ground within reach of the standing spot, no rails (a still cart; the harness looks at their centres).
    # The hopper cart is on a huge TransferCooldown: it must not suck up the items the harness gives next to it
    w.entity("MinecartChest", 272.5, 4.4, 264.2, Items=lst(COMPOUND, []))
    w.entity("MinecartHopper", 271.3, 4.4, 262.3, Items=lst(COMPOUND, []), TransferCooldown=i(2000000000))
    return w


WORLDS["mp_containers"] = (world_mp_containers, (264, 4, 250))


def world_mp_sort():
    """Sorting live check (tools/scripts/check_sorting.py, EXT-SORT-4): `mp_containers` plus a hopper tower at x 273, z 251, within reach of a second
    standing spot (273.5, 254.5), the first waypoint of the walk to the usual one. From the bottom: a hopper (y 4, down, nothing below) that PULLS out of
    the chest above it (y 5, the one the harness sorts), a hopper (y 6, down) that PUSHES into the chest, and a feed chest (y 7) holding 6 dirt.
    The chest is full (27 stacks, two of them partial cobblestone that a sort merges, so a sort frees a cell), so nothing is pushed until a sort frees
    a cell. The puller holds four stacks of bedrock and 61 dirt: it takes dirt only, at most 3, and only once the chest holds dirt (what the pusher
    puts in). Every item stays in the tower's five containers, so the harness can count them all once the hoppers have run dry."""
    w = world_mp_containers()
    # (no villager: it wanders into the line of sight of the tower's windows when a run takes a while)
    w.entities = [e for e in w.entities if (e[0], e[1]) != (270.5, 256.5)]
    x, z = 273, 251

    def item(slot, item_id, n, damage=0):
        return comp(Slot=b_(slot), id=sh(item_id), Count=b_(n), Damage=sh(damage))

    # (id, count, damage) of the chest's 27 cells, scrambled on purpose
    cells = [(4, 30, 0), (265, 12, 0), (5, 64, 0), (276, 1, 0), (35, 20, 14), (260, 5, 0), (24, 64, 0), (264, 3, 0), (4, 20, 0), (280, 16, 0), (35, 7, 0), (297, 9, 0),
             (17, 40, 0), (257, 1, 120), (12, 64, 0), (351, 12, 4), (262, 50, 0), (332, 16, 0), (1, 33, 0), (320, 3, 0), (5, 9, 2), (46, 6, 0), (256, 1, 0), (50, 64, 0),
             (45, 3, 0), (13, 22, 0), (388, 2, 0)]
    chest(w, x, 7, z, 54, 2)
    w.tile(x, 7, z, "Chest", Items=lst(COMPOUND, [item(0, 3, 6)]))
    w.set(x, 6, z, 154, 0)
    w.tile(x, 6, z, "Hopper", TransferCooldown=i(-1), Items=lst(COMPOUND, []))
    chest(w, x, 5, z, 54, 2)
    w.tile(x, 5, z, "Chest", Items=lst(COMPOUND, [item(n, *c) for n, c in enumerate(cells)]))
    w.set(x, 4, z, 154, 0)
    w.tile(x, 4, z, "Hopper", TransferCooldown=i(-1), Items=lst(COMPOUND, [item(0, 7, 64), item(1, 7, 64), item(2, 7, 64), item(3, 7, 64), item(4, 3, 61)]))
    return w


WORLDS["mp_sort"] = (world_mp_sort, (264, 4, 250))


def world_afseams():
    """AF seams (tools/scripts/af_seam_shots.py): long strips along z at ground level, each of one sprite, for a grazing view: oak planks (x 4..11),
    still water (12..19), oak leaves (20..25), glass over dirt (26..31), the grass of the flat world (32..39), z 0..140."""
    w = World()
    w.fill(4, 3, 0, 11, 3, 140, 5, 0)
    w.fill(12, 3, 0, 19, 3, 140, 9, 0)
    w.fill(20, 3, 0, 25, 3, 140, 18, 0)
    w.fill(26, 3, 0, 31, 3, 140, 20, 0)
    w.set(40, 4, 140, 1)
    return w


WORLDS["afseams"] = (world_afseams, (22, 4, 0))


def world_afwalls():
    """AF seams, the walls (tools/scripts/af_seam_shots.py): a corridor along z (x 7..11 open, floor of the grass layer) between a wall of oak planks
    (x 6, y 4..8), a wall of still water (x 12, y 4..8: its sides show the water sprite), a wall of oak leaves (x 5, behind the planks' row: not
    seen) and, farther on, glass (x 12, z 70..140), seen at a grazing angle from inside, z 0..140."""
    w = World()
    w.fill(6, 4, 0, 6, 8, 140, 5, 0)
    w.fill(12, 4, 0, 12, 8, 69, 9, 0)
    w.fill(12, 4, 70, 12, 8, 140, 20, 0)
    w.set(40, 4, 140, 1)
    return w


WORLDS["afwalls"] = (world_afwalls, (9, 4, 0))


def world_afup():
    """AF-2, looking up (tools/scripts/af_seam_shots.py --scene af_up_*): three flat ceilings of 10 x 40 blocks one block thick at y 9, each seen from
    below at a steep angle: glass (x 4..13, also with connected textures), stone (x 30..39) and oak planks (x 56..65), z 0..39. The sky is
    seen past their edges; a seam between blocks shows black or sky colour."""
    w = World()
    w.fill(4, 9, 0, 13, 9, 39, 20, 0)
    w.fill(30, 9, 0, 39, 9, 39, 1, 0)
    w.fill(56, 9, 0, 65, 9, 39, 5, 0)
    w.set(100, 4, 140, 1)
    return w


WORLDS["afup"] = (world_afup, (14, 4, 0))


def world_afcut():
    """AF-2, cutout sprites at a grazing angle (tools/scripts/af_seam_shots.py --scene af_cut_*): a meadow (x 4..13, z 0..100) of dandelions, poppies,
    tall grass and saplings in a chequer, a field of standing torches every second block (x 20..29), rails (x 39), a stone wall with ladders
    (x 36 / 37, y 4..7) and one with vines (x 41 / 40), all on the flat grass layer."""
    w = World()
    for x in range(4, 14):
        for z in range(0, 101):
            k = (x + z) % 4
            if k == 0:
                w.set(x, 4, z, 37)
            elif k == 1:
                w.set(x, 4, z, 38)
            elif k == 2:
                w.set(x, 4, z, 31, 1)
            else:
                w.set(x, 4, z, 6)
    for x in range(20, 30, 2):
        for z in range(0, 101, 2):
            w.set(x, 4, z, 50, 5)
    w.fill(39, 4, 0, 39, 4, 100, 66, 0)
    w.fill(36, 3, 0, 36, 8, 100, 1, 0)
    w.fill(37, 4, 0, 37, 7, 100, 65, 5)
    w.fill(41, 3, 0, 41, 8, 100, 1, 0)
    w.fill(40, 4, 0, 40, 7, 100, 106, 8)
    w.set(100, 4, 140, 1)
    return w


WORLDS["afcut"] = (world_afcut, (24, 4, 0))


def world_edgelines():
    """Texture edge lines (tools/scripts/edge_line_shots.py): at night, a field and a wall of redstone ore (x 4..20 / x 3, z 20..90) with a wall of
    glowstone (x 21) beside it; a wall of dirt (x 30, y 4..9, z 0..100); a cactus field on sand (x 44..64, z 0..70, a cactus 3 high on every
    second block); a wall of white wool (x 70, y 4..9, z 0..100). Each is seen from its own standing spot."""
    w = World()
    w.fill(4, 3, 20, 20, 3, 90, 73, 0)
    w.fill(3, 4, 20, 3, 8, 90, 73, 0)
    w.fill(21, 4, 20, 21, 8, 90, 89, 0)
    w.fill(30, 4, 0, 30, 9, 100, 3, 0)
    w.fill(44, 3, 0, 64, 3, 70, 12, 0)
    for x in range(44, 65, 2):
        for z in range(0, 71, 2):
            for y in (4, 5, 6):
                w.set(x, y, z, 81, 0)
    w.fill(70, 4, 0, 70, 9, 100, 35, 0)  # a wall of white wool: one flat colour, so a neighbouring sprite shows at once
    w.set(100, 4, 140, 1)
    return w


WORLDS["edgelines"] = (world_edgelines, (10, 4, 0))


def world_edgelines_night():
    """`edgelines` at night (time of day 18000): the redstone ore seen in the dark with the emissive glow."""
    w = world_edgelines()
    w.day_time = 18000
    return w


WORLDS["edgelinesn"] = (world_edgelines_night, (10, 4, 0))


def world_ctm():
    """EXT-CTM (connected textures, the `ctm_*` scenes): in a row along x at z 10, each against a blue wool backdrop at z 6 (y 4..9): a glass
    wall (x 8..13, y 4..7, with a 2 x 1 hole at x 10..11, y 6) and a solid glass cube (x 16..18, y 4..6, z 9..11); a glass floor over a hollow
    (x 30..36, z 10..16, y 3, orange wool at the bottom); a wall of glass panes (x 42..47, y 4..7, a 2 x 1 hole) and a window of panes in a
    stone wall (stone x 52..62, y 4..8, panes x 54..60, y 5..7); the same two with iron bars (x 72..77, and stone x 82..92 with bars x 84..90);
    a ring of glass panes (x 100..106, z 12..18, three high, a gap at z 18) and one of iron bars (x 110..116); windows (see the end)."""
    w = World()
    # the backdrops
    for x0, x1 in ((6, 20), (40, 49), (50, 64), (70, 79), (80, 94)):
        w.fill(x0, 4, 6, x1, 9, 6, 35, 11)
    # glass wall with a hole, glass cube
    w.fill(8, 4, 10, 13, 7, 10, 20)
    w.fill(10, 6, 10, 11, 6, 10, 0)
    w.fill(16, 4, 9, 18, 6, 11, 20)
    # glass floor over a hollow of 2 blocks
    w.fill(29, 1, 9, 37, 2, 17, 0)
    w.fill(29, 0, 9, 37, 0, 17, 35, 1)
    w.fill(30, 3, 10, 36, 3, 16, 20)
    # walls of panes (102) and bars (101) with a hole, and windows in stone walls
    for bid, x0, x1, sx0, sx1, wx0, wx1 in ((102, 42, 47, 52, 62, 54, 60), (101, 72, 77, 82, 92, 84, 90)):
        w.fill(x0, 4, 10, x1, 7, 10, bid)
        w.fill(x0 + 2, 6, 10, x0 + 3, 6, 10, 0)
        w.fill(sx0, 4, 10, sx1, 8, 10, 1)
        w.fill(wx0, 5, 10, wx1, 7, 10, bid)
    # rings of panes and bars
    for bid, x0 in ((102, 100), (101, 110)):
        w.fill(x0, 4, 12, x0 + 6, 6, 18, bid)
        w.fill(x0 + 1, 4, 13, x0 + 5, 6, 17, 0)
        w.fill(x0 + 3, 4, 18, x0 + 3, 6, 18, 0)
    # windows in stone walls against a black wool backdrop (z 6): a 2 x 2 and a 5 x 4 of glass blocks (x 120..125 and 128..138), the same of panes
    # (x 140..145 and 148..158)
    w.fill(118, 4, 6, 160, 10, 6, 35, 15)
    for bid, x0 in ((20, 120), (102, 140)):
        w.fill(x0, 4, 10, x0 + 5, 7, 10, 1)
        w.fill(x0 + 2, 5, 10, x0 + 3, 6, 10, bid)
        w.fill(x0 + 8, 4, 10, x0 + 18, 9, 10, 1)
        w.fill(x0 + 11, 5, 10, x0 + 15, 8, 10, bid)
    return w


WORLDS["ctm"] = (world_ctm, (13, 4, 13))


def world_bpglass():
    """Backport stained glass (`tools/scripts/bp_glass_shots.py`): a blue 4 x 3 wall and a red 3 x 3 wall with a hole against a white wool backdrop
    (x 8..16, z 10, backdrop z 14); a water block (x 28..38, y 4..6, z 12..20) with a blue wall of stained glass right in front of it (z 11,
    x 30..35, y 4..7); a deep water block (x 50..60, y 4..9, z 8..20) with a 2 x 2 blue wall, a red cube and a single green block in it
    (z 12..13) and a gap at the south side (z 8) for the camera to start in."""
    w = World()
    w.fill(6, 4, 14, 18, 9, 14, 35, 0)
    w.fill(8, 4, 10, 11, 6, 10, 201, 11)
    w.fill(13, 4, 10, 15, 6, 10, 201, 14)
    w.set(14, 5, 10, 0)
    w.fill(28, 4, 12, 38, 6, 20, 9)
    w.fill(30, 4, 11, 35, 7, 11, 201, 11)
    w.fill(50, 4, 8, 60, 9, 20, 9)
    w.fill(54, 5, 12, 55, 6, 12, 201, 11)
    w.fill(57, 5, 12, 58, 6, 13, 201, 14)
    w.set(52, 5, 12, 201, 5)
    # the translucent sort's checks (2026-11-04): a lime wall behind the blue one (seen through it), a single light blue block in the open, and a
    # shallow pool with a row of blue stained panes standing in it and a stack of two colours
    w.fill(8, 4, 12, 11, 6, 12, 201, 5)
    w.set(21, 5, 10, 201, 3)
    w.fill(64, 4, 8, 74, 4, 16, 9)
    w.fill(66, 4, 12, 72, 5, 12, 202, 11)
    w.set(73, 4, 12, 202, 14)
    w.set(73, 5, 12, 202, 4)
    # white stained panes in the open on a stone floor against a wool backdrop (z 28): a lone pane, and a row of three with a pane
    # branching off its middle (a T joint); the double-layer check of the pane mesh (2026-11-04)
    w.fill(74, 3, 18, 82, 3, 28, 1)
    w.fill(74, 4, 28, 82, 6, 28, 35, 0)
    w.set(75, 4, 24, 202, 0)
    w.fill(77, 4, 24, 79, 4, 24, 202, 0)
    w.set(78, 4, 23, 202, 0)
    # ice and water (2026-11-04, bug "ice and water don't render together"): a frozen pond sunk into the grass (x 84..93, z 2..11, water y 2..3):
    # a checkerboard of ice cells in the surface (x 84..88), a solid sheet with a 2 x 2 hole (x 89..93, z 2..6), a block of ice above the water
    # (x 90..91, z 8..9, y 4); and a free-standing tank of water (x 84..93, y 4..8, z 18..27) with a 2 x 2 x 2 cube of ice inside, ice in its
    # top layer and a block of ice on top of it
    w.fill(84, 2, 2, 93, 3, 11, 9)
    for x in range(84, 89):
        for z in range(2, 12):
            if (x + z) % 2 == 0:
                w.set(x, 3, z, 79)
    w.fill(89, 3, 2, 93, 3, 6, 79)
    w.fill(91, 3, 4, 92, 3, 5, 9)
    w.fill(90, 4, 8, 91, 4, 9, 79)
    w.fill(84, 4, 18, 93, 8, 27, 9)
    w.fill(88, 6, 22, 89, 7, 23, 79)
    w.fill(84, 8, 18, 86, 8, 20, 79)
    w.fill(88, 9, 18, 89, 9, 19, 79)
    # water over air (2026-11-04, "you can see where there is no water underneath"): a pond sunk into the ground (x 40..49, z 20..29): a 1-deep
    # shelf (x 40..44, water y 3 only) with a 2 x 2 air pocket under it, next to the deep part (x 45..49, water y 1..3) with an air notch in its wall
    w.fill(40, 3, 20, 44, 3, 29, 9)
    w.fill(45, 1, 20, 49, 3, 29, 9)
    w.fill(42, 2, 24, 43, 2, 25, 0)
    w.fill(45, 2, 22, 45, 2, 23, 0)
    w.fill(45, 1, 26, 46, 1, 27, 0)
    return w


WORLDS["bpglass"] = (world_bpglass, (12, 4, 4))


def world_bptex():
    """The user's own textures (stained glass, panes, sponges; `tools/scripts/bp_tex_shots.py`): the 16 stained glass blocks (x 8..23, z 20) and the 16
    stained panes (z 22) in front of a white wool backdrop (z 26), a dry sponge (x 14) and a wet one (x 16) at z 17, and a clear glass block beside them."""
    w = World()
    w.fill(4, 3, 14, 28, 3, 26, 1)
    w.fill(6, 4, 26, 26, 8, 26, 35, 0)
    for k in range(16):
        w.set(8 + k, 5, 20, 201, k)
        w.set(8 + k, 5, 22, 202, k)
    # connected textures: walls of blue and lime glass blocks (x 36..39, 41..44) and of red and cyan panes (x 26..29, 31..34), 4 wide 3 high, at z 20
    w.fill(36, 5, 20, 39, 7, 20, 201, 11)
    w.fill(41, 5, 20, 44, 7, 20, 201, 5)
    w.fill(26, 5, 20, 29, 7, 20, 202, 14)
    w.fill(31, 5, 20, 34, 7, 20, 202, 9)
    w.set(14, 4, 17, 19, 0)
    w.set(16, 4, 17, 19, 1)
    w.set(18, 4, 17, 20)
    return w


WORLDS["bptex"] = (world_bptex, (16, 4, 4))


def world_voxblocks():
    """VOX WP-B (`tools/scripts/vox_block_shots.py`): the workstation blocks in a row along x at z 20 (every second cell from x 8), their fronts towards the
    viewer in the north (metadata 2): composter, barrels (facing north closed, open, up, east), kiln, butcher block, cartography table, fletching table, loom,
    grindstone, smithing table, guard post, ledger, and CUSTOM-ART's easel and disc lathe, on a stone floor in front of a white wool backdrop."""
    w = World()
    w.fill(4, 3, 14, 40, 3, 26, 1)
    w.fill(6, 4, 26, 38, 8, 26, 35, 0)
    row = [(206, 0), (207, 2), (207, 2 | 8), (207, 1), (207, 5), (208, 0), (209, 2), (210, 2), (211, 2), (212, 2), (214, 2), (215, 2), (217, 0), (218, 2), (232, 2), (233, 2)]
    for k, (block, meta) in enumerate(row):
        w.set(8 + 2 * k, 4, 20, block, meta)
    return w


WORLDS["voxblocks"] = (world_voxblocks, (16, 4, 4))


def world_voxbarrels():
    """The six facings of the VOX barrel (metadata 0..5: down, up, north, south, west, east) in a row along x at z 20 (x 8, 10 .. 18), closed, on a stone
    floor in front of a white wool backdrop (`vox_block_shots.py` view `barrels`)."""
    w = World()
    w.fill(4, 3, 14, 40, 3, 26, 1)
    w.fill(6, 4, 26, 38, 8, 26, 35, 0)
    for k in range(6):
        w.set(8 + 2 * k, 4, 20, 207, k)
    return w


WORLDS["voxbarrels"] = (world_voxbarrels, (16, 4, 4))


def world_voxbells():
    """The forms of the VOX bell (`tools/scripts/voxlook_shots.py`, 0.7.16 item 14) in a row along x at z 20, on a stone floor in front of a white wool backdrop:
    x 8 standing on the floor (metadata 6), x 10 hanging under a stone block (1), x 12 hanging under a fence arm on a post (1), x 14 a bell of the dropped wall
    form (metadata 4: its fence post on the east side, x 15, nothing above), x 17 the same in the other direction (metadata 5, post at x 16, nothing above)."""
    w = World()
    w.fill(4, 3, 14, 40, 3, 26, 1)
    w.fill(6, 4, 26, 38, 8, 26, 35, 0)
    w.set(8, 4, 20, 216, 6)
    w.set(10, 5, 20, 1)
    w.set(10, 4, 20, 216, 1)
    w.set(12, 4, 20, 85)
    w.set(13, 4, 20, 85)
    w.set(13, 5, 20, 85)
    w.set(12, 5, 20, 85)
    w.set(12, 4, 20, 216, 1)
    w.set(15, 4, 20, 85)
    w.set(14, 4, 20, 216, 4)
    w.set(16, 4, 20, 85)
    w.set(17, 4, 20, 216, 5)
    return w


WORLDS["voxbells"] = (world_voxbells, (16, 4, 4))


def world_ctmedge():
    """CTM-EDGE (2026-11-06, `tools/scripts/ctm_edge_shots.py`): rows of 4 joined stained glass blocks on a dark spruce floor: white (x 10..13, z 10),
    light blue (x 10..13, z 13) and a 4 x 2 wall of white glass (x 10..13, y 4..5, z 16)."""
    w = World()
    w.fill(6, 3, 6, 18, 3, 20, 5, 1)
    w.fill(10, 4, 10, 13, 4, 10, 201, 0)
    w.fill(10, 4, 13, 13, 4, 13, 201, 3)
    w.fill(10, 4, 16, 13, 5, 16, 201, 0)
    return w


WORLDS["ctmedge"] = (world_ctmedge, (8, 4, 6))


def world_ctmbars():
    """CTM-BARS (2026-11-06, `tools/scripts/ctm_bars_shots.py`): a stone brick backdrop (x 6..44, z 14, y 4..12) and in front of it, in a row along x at
    z 11: a column of 6 iron bars standing free (x 10: a post, nothing beside it), a column in a gap of a stone brick wall (x 16, wall x 14..18 at z 11,
    y 4..9), a column against the backdrop (x 22, z 13), a run of 6 x 2 bars with a corner (x 26..31, z 11, y 4..5, then z 11..13 at x 31), a column
    of glass panes (x 36), a column of iron bars next to a column of glass panes in a stone gap (x 40..42)."""
    w = World()
    w.fill(6, 4, 14, 44, 12, 14, 98)
    w.fill(10, 4, 11, 10, 9, 11, 101)
    w.fill(14, 4, 11, 18, 9, 11, 98)
    w.fill(16, 4, 11, 16, 9, 11, 101)
    w.fill(22, 4, 13, 22, 9, 13, 101)
    w.fill(26, 4, 11, 31, 5, 11, 101)
    w.fill(31, 4, 12, 31, 5, 13, 101)
    w.fill(36, 4, 11, 36, 9, 11, 102)
    w.fill(39, 4, 11, 43, 9, 11, 98)
    w.fill(40, 4, 11, 40, 9, 11, 101)
    w.fill(42, 4, 11, 42, 9, 11, 102)
    return w


WORLDS["ctmbars"] = (world_ctmbars, (12, 4, 6))


def _mob():
    return dict(Health=sh(20), HealF=f(20.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
                PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0))


def _baby():
    return dict(Age=i(0), InLove=i(0), ForcedAge=i(0))


def _stack(item, n=1, dmg=0):
    return comp(id=sh(item), Count=b_(n), Damage=sh(dmg))


def interact_entity(w, kind, x, z, cx, cz, owner):
    """INTERACT-AUDIT (tools/screens/interact_cases.py): the entity presets of a case. (x, z) is the entity's position, (cx, cz) the cell
    of the spot's target (carts sit in it; a frame or painting hangs on the wall block east of it)."""
    if kind == "cow":
        w.entity("Cow", x, 4.0, z, **_mob(), **_baby())
    elif kind == "mooshroom":
        w.entity("MushroomCow", x, 4.0, z, **_mob(), **_baby())
    elif kind in ("sheep", "sheep_sheared"):
        w.entity("Sheep", x, 4.0, z, Sheared=b_(1 if kind == "sheep_sheared" else 0), Color=b_(0), **_mob(), **_baby())
    elif kind in ("pig", "pig_saddled"):
        w.entity("Pig", x, 4.0, z, Saddle=b_(1 if kind == "pig_saddled" else 0), **_mob(), **_baby())
    elif kind == "chicken":
        w.entity("Chicken", x, 4.0, z, EggLayTime=i(6000), **_mob(), **_baby())
    elif kind == "creeper":
        w.entity("Creeper", x, 4.0, z, powered=b_(0), Fuse=sh(30), ExplosionRadius=b_(3), ignited=b_(0), **_mob())
    elif kind == "villager":
        offers = comp(Recipes=lst(COMPOUND, [comp(buy=_stack(4, 8), sell=_stack(388, 1), uses=i(0), maxUses=i(7)),
                                             comp(buy=_stack(280, 2), buyB=_stack(263, 1), sell=_stack(264, 1), uses=i(0), maxUses=i(7))]))
        w.entity("Villager", x, 4.0, z, Profession=i(0), Riches=i(0), Offers=offers, **_mob(), **_baby())
    elif kind == "horse_tame":
        w.entity("EntityHorse", x, 4.0, z, EatingHaystack=b_(0), Bred=b_(0), ChestedHorse=b_(0), HasReproduced=b_(0), Type=i(0), Variant=i(0), Temper=i(0), Tame=b_(1),
                 OwnerName=s(owner), **_mob(), **_baby())
    elif kind == "wolf_tame":
        w.entity("Wolf", x, 4.0, z, Angry=b_(0), Sitting=b_(0), Owner=s(owner), **_mob(), **_baby())
    elif kind == "ocelot_tame":
        w.entity("Ozelot", x, 4.0, z, CatType=i(1), Sitting=b_(0), Owner=s(owner), **_mob(), **_baby())
    elif kind in ("frame", "frame_item"):
        extra = {}
        if kind == "frame_item":
            extra = dict(Item=_stack(1, 1, 0), ItemRotation=b_(0))
        w.entity("ItemFrame", cx + 0.5, 4.5, cz + 0.5, Direction=b_(1), TileX=i(cx + 1), TileY=i(4), TileZ=i(cz), **extra)
    elif kind == "painting":
        w.entity("Painting", cx + 0.5, 4.5, cz + 0.5, Direction=b_(1), Motive=s("Kebab"), TileX=i(cx + 1), TileY=i(4), TileZ=i(cz))
    elif kind == "minecart":
        w.entity("MinecartRideable", cx + 0.5, 4.1, cz + 0.5)
    elif kind == "minecart_furnace":
        w.entity("MinecartFurnace", cx + 0.5, 4.1, cz + 0.5, PushX=d(0.0), PushZ=d(0.0), Fuel=sh(0))
    elif kind == "minecart_chest":
        w.entity("MinecartChest", cx + 0.5, 4.1, cz + 0.5, Items=lst(COMPOUND, []))
    elif kind == "boat":
        w.entity("Boat", cx + 0.5, 3.2, cz + 0.5)
    else:
        raise SystemExit(f"interact case: unknown entity kind {kind}")


TILE_TYPES = {"Record": i, "OutputSignal": i, "EntityId": s, "Delay": sh, "MinSpawnDelay": sh, "MaxSpawnDelay": sh, "SpawnCount": sh, "MaxNearbyEntities": sh,
              "RequiredPlayerRange": sh, "SpawnRange": sh}
TILE_DEFAULTS = {"Chest": lambda: dict(Items=lst(COMPOUND, [])), "Trap": lambda: dict(Items=lst(COMPOUND, [])), "Dropper": lambda: dict(Items=lst(COMPOUND, [])),
                 "Furnace": lambda: dict(Items=lst(COMPOUND, []), BurnTime=sh(0), CookTime=sh(0)), "Hopper": lambda: dict(Items=lst(COMPOUND, []), TransferCooldown=i(0)),
                 "Cauldron": lambda: dict(Items=lst(COMPOUND, []), BrewTime=sh(0)), "Music": lambda: dict(note=b_(0)),
                 "Beacon": lambda: dict(Levels=i(0), Primary=i(0), Secondary=i(0))}


def world_interact(game_type=0):
    """INTERACT-AUDIT (check_interact_audit.py): one spot per case of tools/screens/interact_cases.py (blocks, block entities, entities)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import interact_cases as ic
    w = World()
    w.generator = "default"
    w.ring = 14
    w.game_type = game_type
    for name in ic.NAMES:
        c = ic.CASES[name]
        x0, z0 = ic.spot(name)
        for x, y, z, bid, meta in ic.blocks(name):
            w.set(x, y, z, bid, meta)
        for t in c["tiles"]:
            dx, y, dz, spec = t[0], t[1], t[2], t[3]
            kw = TILE_DEFAULTS.get(spec[0] if isinstance(spec, tuple) else spec, dict)()
            if isinstance(spec, tuple):
                kw.update({k: TILE_TYPES.get(k, s if isinstance(v, str) else i)(v) for k, v in spec[1].items()})
                spec = spec[0]
            elif len(t) > 4:
                kw.update({k: TILE_TYPES.get(k, s if isinstance(v, str) else i)(v) for k, v in t[4].items()})
            w.tile(x0 + dx, y, z0 + dz, spec, **kw)
        for kind, edx, edz in c["ents"]:
            interact_entity(w, kind, x0 + 0.5 + edx, z0 + 0.5 + edz, x0 + 2, z0, "Other")
    return w


WORLDS["interact"] = (world_interact, (256, 4, 248))
WORLDS["interact_creative"] = (lambda: world_interact(1), (256, 4, 248))


def world_fxfield():
    """PERF-GEN-3 (Rust-only bench world, tools/scripts/gen_bench.py `fx`): the block-driven particle and redstone load in a 64 x 64 field of the
    flat world. x 0..39, z 8..39: fire on netherrack every second block (a torch between), three nether portals; x 40..63: burn-out torch clocks
    (torch on a block's side, a dust line back into the block), powered dust lines ending in redstone torches, and lava pools."""
    w = World()
    w.set(60, 4, 60, 1)
    for x in range(0, 40, 2):
        for z in range(8, 40, 2):
            w.set(x, 3, z, 87)
            w.set(x, 4, z, 51, 0)
            w.set(x + 1, 4, z + 1, 50, 5)
    for px in (6, 18, 30):  # portals in the x plane (z 44)
        for x in range(px, px + 4):
            for y in range(4, 9):
                edge = x in (px, px + 3) or y in (4, 8)
                w.set(x, y, 44, 49 if edge else 90, 0 if edge else 1)
    for cx in range(41, 63, 4):  # burn-out clocks: block B at (cx, 4, z), torch west of it, dust (cx-1, -1), (cx-1, -2), (cx, -2), (cx, -1)
        for z in range(10, 40, 5):
            w.set(cx, 4, z, 1)
            w.set(cx - 1, 4, z, 76, 2)
            for dx, dz in ((-1, -1), (-1, -2), (0, -2), (0, -1)):
                w.set(cx + dx, 4, z + dz, 55, 0)
    for z in range(41, 60, 3):  # powered dust lines and a redstone torch at their start
        w.set(41, 4, z, 76, 5)
        for n in range(1, 15):
            w.set(41 + n, 4, z, 55, max(15 - n, 1))
    for x in range(44, 60, 4):  # lava pools
        for z in range(42, 60, 3):
            w.set(x, 3, z, 11, 0)
    return w


WORLDS["fxfield"] = (world_fxfield, (32, 4, 4))

def world_ptwg():
    """PT22-B2 (tools/scripts/pt22_glass_water_shots.py): a pool 4 blocks deep (x 6..30, z 2..22, water y 4..7) with glass (x 8..13), stone bricks (x 15..20), a checker of
    glass and stone bricks (x 22..27) laid on its floor (y 4), and a wall of glass with a wall of stone bricks standing in the water (z 14 / 16, x 8..20, y 4..6)."""
    w = World()
    w.fill(6, 4, 2, 30, 7, 22, 9)
    w.fill(8, 4, 4, 13, 4, 12, 20, 0)
    w.fill(15, 4, 4, 20, 4, 12, 98, 0)
    for x in range(22, 28):
        for z in range(4, 13):
            w.set(x, 4, z, 20 if (x + z) % 2 else 98, 0)
    w.fill(8, 4, 14, 13, 6, 14, 20, 0)
    w.fill(15, 4, 16, 20, 6, 16, 98, 0)
    # the camera stands on stone pillars (the scene's player falls otherwise): a (16, 8) top 13, b (16, z 0) top 12, c (33, 8) top 12, d (20, z 0) top 8, e (14, 13) top 8
    for x, top, z in ((16, 12, 8), (16, 11, 0), (33, 11, 8), (20, 7, 0), (14, 7, 13)):
        w.fill(x, 4, z, x, top, z, 1, 0)
    w.set(28, 4, 28, 1)
    return w


WORLDS["ptwg"] = (world_ptwg, (16, 4, 8))


def world_ptwg2():
    """PT22-B2: six strips of water 1..6 blocks deep over the same row of things laid on the floor (y 4): glass, stained glass (white, blue, red), a glass pane, a stained
    pane and stone bricks, each 3 x 3 blocks (x 8 + 4 i, strip d at z 2 + 5 (d - 1)); stone pillars for the cameras (x 30 / 56, z -4 and 17 / 1)."""
    w = World()
    row = [(20, 0), (201, 0), (201, 11), (201, 14), (102, 0), (202, 3), (98, 0)]
    for d in range(1, 7):
        z0 = 2 + 5 * (d - 1)
        w.fill(6, 4, z0 - 1, 40, 4 + d, z0 + 3, 9)
        for i, (bid, meta) in enumerate(row):
            w.fill(8 + 4 * i, 4, z0, 10 + 4 * i, 4, z0 + 2, bid, meta)
    w.fill(30, 4, -4, 30, 21, -4, 1, 0)
    w.fill(30, 4, 17, 30, 21, 17, 1, 0)
    w.fill(56, 4, 1, 56, 14, 1, 1, 0)
    w.fill(24, 4, -4, 24, 7, -4, 1, 0)
    w.fill(20, 4, -4, 20, 8, -4, 1, 0)
    w.set(70, 4, 70, 1)
    return w


WORLDS["ptwg2"] = (world_ptwg2, (30, 4, -4))


def main():
    name, dest = sys.argv[1], sys.argv[2]
    fn, spawn = WORLDS[name]
    fn().write(dest, spawn)


def world_voxplaces():
    """VOX places P5 look (`tools/scripts/voxplaces_shots.py`): a wheat field (x 8..16, z 20..22), a pond with a pier bank (x 24..36, z 14..24) and a play yard (x 8..14,
    z 8..12) on a stone floor with a white wool backdrop at z 26; the villagers are posed by the scene file."""
    w = World()
    w.fill(4, 3, 4, 40, 3, 26, 1)
    w.fill(6, 4, 26, 38, 8, 26, 35, 0)
    w.fill(8, 3, 20, 16, 3, 22, 60, 7)
    w.fill(8, 4, 20, 16, 4, 22, 59, 7)
    w.fill(24, 3, 14, 36, 3, 24, 9, 0)
    w.fill(24, 2, 14, 36, 2, 24, 3, 0)
    w.fill(20, 3, 14, 23, 3, 24, 2, 0)
    return w


WORLDS["voxplaces"] = (world_voxplaces, (16, 4, 4))


if __name__ == "__main__":
    main()
