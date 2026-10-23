"""MVAUDIT (docs/decisions/pending/client-movement-audit.md): the movement course, eight arenas of terrain for the own player's movement chain.

One module for the world builder (`build_world.py` `movecourse`) and the harness (`tools/scripts/check_move_audit.py`): the blocks of an arena come
from a seeded generator (the same every run), and so do the spots a case may start from.

Every x / z is `OX + ...` / `OZ + ...` (the region file has no negative chunks). Arena `i` has its corner at `(ARENA_X0 + 32 * (i % 4), ARENA_Z0 + 32 * (i // 4))`
and is 28 x 28 with a stone wall three high around it; the floor is the superflat grass at y 3, a player stands on y 4. Arenas:

  0 ladders    ladders on walls (every facing), vines, a ladder over a pool, ladders with a trapdoor / a slab on top
  1 water      pools one to three deep, stairs into them, lily pads, a raised pool six deep, a pool next to a one-block wall
  2 lava       lava pools in obsidian (creative: no damage), lava at the edge of a ledge
  3 slippery   ice strips (floor and one high), soul sand, cobwebs, snow layers, carpets, farmland
  4 shapes     stairs (all eight), bottom / top slabs, fences, gates, cobble walls, panes and bars, trapdoors, doors, anvils, cauldrons
  5 ledges     sneak edges: plateaus, one-wide piers, pits, corners, a plateau with a slab rim
  6 jumps      trenches of width 1..5, pillars (1 / 1.5 / 2 high), low ceilings, one-high tunnels, steps of half a block
  7 mixed      sixty random blocks of everything above
"""
import random

OX, OZ = 240, 240
ARENA_X0, ARENA_Z0 = OX + 16, OZ + 16
SIZE = 28
NAMES = ["ladders", "water", "lava", "slippery", "shapes", "ledges", "jumps", "mixed"]

STONE, DIRT, GRASS, SAND, GLASS, COBBLE, PLANKS = 1, 3, 2, 12, 20, 4, 5
WATER, LAVA, OBSIDIAN, ICE, SOULSAND, WEB, SNOW, CARPET, FARM = 9, 11, 49, 79, 88, 30, 78, 171, 60
LADDER, VINE, TRAP, DOOR, IRONDOOR = 65, 106, 96, 64, 71
STAIRS, STAIRS2, SLAB, WSLAB, FENCE, NFENCE, GATE, WALL, PANE, BARS = 67, 53, 44, 126, 85, 113, 107, 139, 102, 101
ANVIL, CAULDRON, FRAME, CACTUS, LILY, TALLGRASS = 145, 118, 120, 81, 111, 31


def origin(i):
    return ARENA_X0 + 32 * (i % 4), ARENA_Z0 + 32 * (i // 4)


class Arena:
    def __init__(self, i):
        self.i = i
        self.x0, self.z0 = origin(i)
        self.rng = random.Random(0x6D5A + i)
        self.blocks = {}

    def set(self, x, y, z, bid, meta=0):
        self.blocks[(self.x0 + x, y, self.z0 + z)] = (bid, meta)

    def fill(self, x0, y0, z0, x1, y1, z1, bid, meta=0):
        for x in range(min(x0, x1), max(x0, x1) + 1):
            for y in range(min(y0, y1), max(y0, y1) + 1):
                for z in range(min(z0, z1), max(z0, z1) + 1):
                    self.set(x, y, z, bid, meta)

    def get(self, x, y, z):
        return self.blocks.get((self.x0 + x, y, self.z0 + z))

    def walls(self):
        s = SIZE - 1
        self.fill(0, 4, 0, s, 6, 0, STONE)
        self.fill(0, 4, s, s, 6, s, STONE)
        self.fill(0, 4, 0, 0, 6, s, STONE)
        self.fill(s, 4, 0, s, 6, s, STONE)

    # ---- templates: (x, z) is the corner inside the arena (2..25)

    def wall_ladder(self, x, z, h, face):
        """A stone block column h high and a ladder on its `face` side (2 +z-wall, 3 -z, 4 +x, 5 -x are the ladder's metadata: the block it hangs on is at the opposite side)."""
        self.fill(x, 4, z, x, 3 + h, z, STONE)
        dx, dz = {2: (0, -1), 3: (0, 1), 4: (-1, 0), 5: (1, 0)}[face]
        for y in range(4, 4 + h):
            self.set(x + dx, y, z + dz, LADDER, face)

    def tall_ladder_wall(self, x, z, face):
        """A wall five wide and six high with a ladder in the middle, a roof ledge on top."""
        for k in range(5):
            self.fill(x + (k if face in (2, 3) else 0), 4, z + (k if face in (4, 5) else 0), x + (k if face in (2, 3) else 0), 9, z + (k if face in (4, 5) else 0), STONE)
        dx, dz = {2: (2, -1), 3: (2, 1), 4: (-1, 2), 5: (1, 2)}[face]
        for y in range(4, 10):
            self.set(x + dx, y, z + dz, LADDER, face)

    def vine_wall(self, x, z, h, bits):
        self.fill(x, 4, z, x + 2, 3 + h, z, STONE)
        for xx in range(x, x + 3):
            for y in range(4, 4 + h):
                if self.rng.random() < 0.85:
                    self.set(xx, y, z - 1, VINE, 4 if bits is None else bits)

    def pool(self, x, z, w, d, depth, fluid=WATER):
        for xx in range(x, x + w):
            for zz in range(z, z + d):
                for y in range(4 - depth, 4):
                    self.set(xx, y, zz, fluid)

    def raised_pool(self, x, z, w, d, depth, fluid=WATER):
        """A pool in a stone box standing on the floor, `depth` deep from y 3 + depth - 1 (the surface is level with the box's top)."""
        top = 3 + 4
        self.fill(x - 1, 4, z - 1, x + w, top, z + d, STONE)
        self.fill(x, top - depth + 1, z, x + w - 1, top, z + d - 1, fluid)

    def stair_run(self, x, z, n, meta, block=STAIRS):
        for k in range(n):
            self.fill(x + k, 4, z, x + k, 3 + k, z, STONE) if k else None
            self.set(x + k, 3 + k + 1, z, block, meta)
            for y in range(4, 3 + k + 1):
                self.set(x + k, y, z, STONE)

    def trench(self, x, z, w, length, along_x):
        if along_x:
            self.fill(x, 1, z, x + length - 1, 3, z + w - 1, 0)
        else:
            self.fill(x, 1, z, x + w - 1, 3, z + length - 1, 0)

    def plateau(self, x, z, w, d, h=1, slab_rim=False):
        self.fill(x, 4, z, x + w - 1, 3 + h, z + d - 1, STONE)
        if slab_rim:
            for xx in range(x - 1, x + w + 1):
                self.set(xx, 4, z - 1, SLAB, 0)
                self.set(xx, 4, z + d, SLAB, 0)

    def pillar(self, x, z, h, slab=False):
        self.fill(x, 4, z, x, 3 + h, z, STONE)
        if slab:
            self.set(x, 4 + h, z, SLAB, 0)

    def ice_strip(self, x, z, w, d, high=False):
        self.fill(x, 4 if high else 3, z, x + w - 1, 4 if high else 3, z + d - 1, ICE)

    def ceiling(self, x, z, w, d, y):
        self.fill(x, y, z, x + w - 1, y, z + d - 1, STONE)

    def random_block(self, x, z):
        r = self.rng
        kinds = [
            lambda: self.set(x, 4, z, STAIRS, r.randrange(8)),
            lambda: self.set(x, 4, z, SLAB, r.choice([0, 8, 3, 11])),
            lambda: self.set(x, 4, z, FENCE),
            lambda: self.set(x, 4, z, WALL, r.randrange(2)),
            lambda: self.set(x, 4, z, GATE, r.randrange(8)),
            lambda: self.set(x, 4, z, TRAP, r.randrange(16)),
            lambda: (self.set(x, 4, z, DOOR, r.randrange(8)), self.set(x, 5, z, DOOR, 8 + r.randrange(2))),
            lambda: self.set(x, 4, z, STAIRS2, r.randrange(8)),
            lambda: self.set(x, 4, z, CAULDRON, r.randrange(4)),
            lambda: self.set(x, 4, z, FRAME, r.randrange(8)),
            lambda: self.set(x, 4, z, SNOW, r.randrange(8)),
            lambda: self.set(x, 4, z, CARPET, r.randrange(16)),
            lambda: self.set(x, 4, z, WEB),
            lambda: self.set(x, 4, z, STONE),
            lambda: self.set(x, 4, z, GLASS),
            lambda: self.set(x, 3, z, SOULSAND),
            lambda: self.set(x, 3, z, ICE),
            lambda: self.set(x, 3, z, FARM, r.randrange(1, 8)),
            lambda: self.set(x, 4, z, PANE),
            lambda: self.set(x, 4, z, BARS),
            lambda: self.set(x, 4, z, NFENCE),
            lambda: (self.set(x, 3, z, WATER), self.set(x, 2, z, WATER)),
        ]
        r.choice(kinds)()


def build(i):
    a = Arena(i)
    r = a.rng
    a.walls()
    name = NAMES[i]
    if name == "ladders":
        for k, face in enumerate((2, 3, 4, 5)):
            a.wall_ladder(3 + 6 * k, 3 + 3 * (k % 2), 3 + k, face)
        a.tall_ladder_wall(3, 12, 3)
        a.tall_ladder_wall(10, 12, 2)
        a.tall_ladder_wall(17, 12, 5)
        a.vine_wall(3, 20, 4, 4)
        a.vine_wall(9, 20, 3, 1)
        a.fill(15, 4, 20, 17, 7, 20, STONE)
        for xx in range(15, 18):
            for y in range(4, 8):
                a.set(xx, y, 21, VINE, 1)
        # a ladder over a pool, with a slab and a trapdoor on top of the ladder wall
        a.raised_pool(21, 14, 3, 3, 3)
        a.fill(21, 8, 17, 23, 11, 17, STONE)
        for y in range(8, 12):
            a.set(22, y, 16, LADDER, 3)
        a.set(22, 12, 17, SLAB, 0)
        a.set(21, 12, 17, TRAP, 9)
        a.fill(20, 4, 3, 20, 8, 3, STONE)
        for y in range(4, 9):
            a.set(21, y, 3, LADDER, 5)
        a.fill(21, 9, 3, 21, 9, 3, STONE)
        # a ladder broken in the middle, and one with a stone block in the way
        a.fill(24, 4, 5, 24, 9, 5, STONE)
        for y in (4, 5, 7, 8):
            a.set(23, y, 5, LADDER, 5)
        a.set(23, 6, 5, STONE)
    elif name == "water":
        a.pool(3, 3, 6, 6, 1)
        a.pool(11, 3, 6, 6, 2)
        a.pool(19, 3, 6, 6, 3)
        for k in range(3):
            a.set(3 + k, 4, 2, STAIRS, 2)
        a.set(13, 4, 2, STONE)
        a.set(14, 4, 2, STONE)
        a.set(14, 5, 2, STONE)
        a.set(5, 4, 5, LILY)
        a.set(5, 3, 5, WATER)
        a.set(7, 4, 7, LILY)
        a.set(13, 4, 4, LILY)
        a.set(13, 3, 4, WATER)
        a.raised_pool(5, 13, 4, 4, 5)
        a.raised_pool(14, 13, 3, 3, 3)
        a.fill(19, 4, 13, 22, 5, 13, STONE)
        a.pool(19, 14, 4, 5, 3)
        a.fill(24, 4, 14, 24, 7, 18, STONE)
        a.fill(3, 4, 21, 8, 4, 21, STONE)
        a.pool(3, 22, 6, 4, 2)
        a.fill(12, 4, 20, 14, 4, 26, STONE)
        a.pool(15, 20, 3, 6, 1)
        # a stairs pool: steps down into three deep
        for k in range(3):
            a.fill(19 + k, 4 - k, 21, 19 + k, 3, 25, STONE if k else STONE)
        a.pool(22, 21, 4, 5, 3)
        a.fill(19, 3, 21, 21, 3, 25, STONE)
        a.fill(20, 2, 21, 21, 2, 25, STONE)
    elif name == "lava":
        a.raised_pool(4, 4, 4, 4, 2, LAVA)
        a.pool(12, 4, 5, 5, 2, LAVA)
        a.fill(11, 4, 3, 17, 4, 3, OBSIDIAN)
        a.fill(11, 4, 9, 17, 4, 9, OBSIDIAN)
        a.fill(11, 4, 4, 11, 4, 8, OBSIDIAN)
        a.fill(17, 4, 4, 17, 4, 8, OBSIDIAN)
        a.pool(20, 4, 3, 8, 3, LAVA)
        a.plateau(4, 14, 4, 4, 1)
        a.pool(8, 14, 3, 4, 2, LAVA)
        a.plateau(12, 14, 3, 6, 2)
        a.pool(15, 14, 2, 6, 3, LAVA)
        a.pool(19, 14, 6, 6, 1, LAVA)
        a.fill(4, 4, 22, 25, 4, 22, OBSIDIAN)
        a.pool(5, 23, 8, 3, 2, LAVA)
        a.pool(16, 23, 8, 3, 3, WATER)
        a.set(15, 3, 24, LAVA)
        a.set(15, 3, 25, LAVA)
    elif name == "slippery":
        a.ice_strip(3, 3, 10, 4)
        a.ice_strip(3, 9, 10, 3, True)
        a.fill(16, 3, 3, 24, 3, 8, SOULSAND)
        a.fill(16, 4, 9, 18, 4, 9, STONE)
        a.fill(3, 4, 14, 3, 5, 24, STONE)
        for k in range(10):
            a.set(5 + k, 4, 15, WEB) if k % 3 != 1 else None
            a.set(5 + k, 4, 17, WEB) if k % 2 == 0 else None
            a.set(5 + k, 5, 17, WEB) if k % 2 == 0 else None
        for k in range(8):
            a.set(5 + k, 4, 20, SNOW, k)
            a.set(5 + k, 4, 22, CARPET, k)
            a.fill(5 + k, 3, 24, 5 + k, 3, 24, FARM, 7)
        a.fill(16, 3, 14, 24, 3, 18, ICE)
        a.fill(18, 4, 15, 20, 4, 17, ICE)
        a.fill(21, 4, 14, 21, 5, 18, STONE)
        a.fill(16, 4, 20, 24, 4, 20, SOULSAND)
        a.fill(16, 3, 22, 24, 3, 25, ICE)
        a.fill(19, 4, 22, 19, 5, 25, GLASS)
    elif name == "shapes":
        for k in range(8):
            a.set(3 + 2 * k, 4, 3, STAIRS, k)
            a.set(3 + 2 * k, 4, 5, STAIRS2, k)
            a.set(3 + 2 * k, 4, 7, SLAB, [0, 8, 1, 9, 2, 10, 3, 11][k])
            a.set(3 + 2 * k, 4, 9, FENCE if k % 2 == 0 else WALL)
            a.set(4 + 2 * k, 4, 9, FENCE if k % 2 == 0 else WALL) if k % 3 == 0 else None
        for k in range(8):
            a.set(3 + 2 * k, 4, 12, GATE, k)
            a.set(3 + 2 * k, 4, 14, TRAP, 2 * k)
            a.set(3 + 2 * k, 4, 16, TRAP, 8 + k)
        for k in range(4):
            a.set(3 + 2 * k, 4, 19, DOOR, k)
            a.set(3 + 2 * k, 5, 19, DOOR, 8)
            a.set(12 + 2 * k, 4, 19, DOOR, 4 + k)
            a.set(12 + 2 * k, 5, 19, DOOR, 9)
        for k in range(4):
            a.set(3 + 2 * k, 4, 22, TRAP, 4 + 2 * k)  # (anvils: their collision box is the shared singleton's last bounds, which the original's chunk renderer sets: docs/decisions/pending/client-movement-audit.md)
            a.set(12 + 2 * k, 4, 22, CAULDRON, k)
            a.set(21, 4, 3 + 2 * k, PANE)
            a.set(23, 4, 3 + 2 * k, BARS)
            a.set(24, 4, 3 + 2 * k, BARS)
        a.fill(20, 4, 12, 24, 4, 12, FENCE)
        a.fill(20, 4, 14, 24, 4, 14, WALL)
        a.fill(20, 4, 16, 24, 4, 16, PANE)
        a.set(22, 4, 19, FRAME, 0)
        a.set(23, 4, 19, FRAME, 4)
        a.set(24, 4, 19, SLAB, 6)
        a.set(21, 4, 22, STAIRS, 0)
        a.set(22, 4, 22, STAIRS, 1)
        a.set(21, 4, 23, STAIRS, 2)
        a.set(22, 4, 23, STAIRS, 3)
        a.set(24, 4, 22, SLAB, 0)
        a.set(24, 5, 22, FENCE)
        a.set(24, 4, 24, FENCE)
        a.set(24, 5, 24, SLAB, 8)
        # cacti on sand (creative: no damage; the box is inset 1/16), a flower-pot-high step and lily pads on grass
        for k, h in enumerate((1, 2, 1, 3)):
            a.set(4 + 4 * k, 3, 25, SAND)
            for y in range(4, 4 + h):
                a.set(4 + 4 * k, y, 25, CACTUS)
        a.set(6, 3, 24, SAND)
        a.set(6, 4, 24, CACTUS)
    elif name == "ledges":
        a.plateau(3, 3, 6, 6, 1)
        a.plateau(11, 3, 6, 6, 2)
        a.plateau(19, 3, 6, 6, 1, True)
        a.plateau(3, 12, 1, 8, 1)
        a.plateau(6, 12, 8, 1, 1)
        a.plateau(9, 14, 1, 1, 1)
        a.plateau(12, 14, 2, 2, 1)
        a.plateau(17, 12, 3, 3, 1)
        a.plateau(22, 12, 3, 3, 2)
        a.fill(3, 1, 22, 8, 3, 25, 0)
        a.fill(11, 1, 22, 11, 3, 25, 0)
        a.fill(14, 1, 22, 15, 3, 23, 0)
        a.fill(18, 1, 22, 24, 3, 25, 0)
        a.plateau(20, 23, 2, 2, 3)
        a.plateau(5, 23, 1, 1, 1)
        a.plateau(5, 12, 1, 8, 1) if False else None
        a.set(9, 5, 4, SLAB, 0)
        a.set(12, 6, 4, SLAB, 0)
        a.set(12, 6, 5, SLAB, 8)
    elif name == "jumps":
        for k in range(4):
            a.trench(3 + 6 * k, 2, 1 + k, 12, False)
        for k, h in enumerate((1, 2, 1, 2)):
            a.pillar(3 + 4 * k, 16, h, k % 2 == 0)
        a.pillar(20, 16, 1, True)
        a.pillar(22, 16, 2, True)
        a.pillar(24, 16, 1)
        for k in range(6):
            a.set(3 + k, 4, 18, SLAB, 0) if k % 2 == 0 else a.set(3 + k, 4, 18, STONE)
        # ceilings: two high, one high (cannot be entered), a top slab under a two-high roof (1.5 free)
        a.ceiling(3, 21, 5, 5, 6)
        a.ceiling(10, 21, 5, 5, 5)
        a.ceiling(17, 21, 5, 5, 6)
        a.fill(17, 5, 21, 21, 5, 25, SLAB, 8)
        a.fill(24, 4, 21, 24, 6, 25, STONE)
    elif name == "mixed":
        for _ in range(60):
            a.random_block(r.randrange(2, 26), r.randrange(2, 26))
        # a few more sticky shapes in a diagonal line, a column of ladder, a ceiling
        a.wall_ladder(14, 14, 4, 2)
        a.ceiling(5, 5, 3, 3, 6)
        a.pool(18, 18, 4, 4, 2)
    return a.blocks


def apply(w):
    """Put the course into a build_world.World."""
    for i in range(len(NAMES)):
        for (x, y, z), (bid, meta) in build(i).items():
            w.set(x, y, z, bid, meta)


def starts(i, n=8, seed=0):
    """Spots a case in arena `i` may start from: (x + 0.5-ish, z) on free floor cells (air at y 4 and 5 in the generated blocks), never on the wall.
    The same list for the same (i, seed) in every run."""
    blocks = build(i)
    rng = random.Random(0x5EED + 31 * i + seed)
    x0, z0 = origin(i)
    out = []
    tries = 0
    while len(out) < n and tries < 2000:
        tries += 1
        x, z = rng.randrange(2, SIZE - 2), rng.randrange(2, SIZE - 2)
        cells = [(x0 + x, y, z0 + z) for y in (3, 4, 5, 6)]
        if any(c in blocks and blocks[c][0] not in (GRASS, 0) for c in cells):
            continue
        out.append((x0 + x + rng.choice([0.5, 0.5, 0.31, 0.69, 0.5]), z0 + z + rng.choice([0.5, 0.5, 0.31, 0.69, 0.5])))
    return out
