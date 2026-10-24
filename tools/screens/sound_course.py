"""SNDAUDIT (docs/decisions/pending/sound-audit.md): the sound course, arenas of terrain for the own player's sounds.

One module for the world builder (`build_world.py` `soundcourse`) and the harness (`tools/scripts/check_sound_audit.py`). Every x / z is `OX + ...` /
`OZ + ...` (the region file has no negative chunks). Arena `i` has its corner at `(ARENA_X0 + 32 * (i % 4), ARENA_Z0 + 32 * (i // 4))`, is 28 x 28 with a
stone wall three high around it; the floor is the superflat grass at y 3 (replaced by the patch's material), a player stands on y 4.

  0 mosaic   49 patches (7 x 7 of 4 x 4) of random floor materials, a third of them with something on top (snow layer, carpet, tall grass, slab ...)
  1 rows     9 rows of 9 patches (3 x 3) in a fixed order: every floor material of MATS at least once, walked along row by row
  2 heights  pillars of 1 .. 14 blocks, each of another top material, with a floor of another material below: walk off, fall, land
  3 blocks   three rings of 16 blocks of every material (for breaking and hitting): the player stands in the middle of a ring
  5 portal   a lone nether portal block (a way in and a way out): `portal.trigger` on the first tick inside
  4 use      a ring of doors, trapdoors, gates, buttons, levers, a note block ... two cells from the middle cell (with their supports behind)
"""
import random

OX, OZ = 240, 240
ARENA_X0, ARENA_Z0 = OX + 16, OZ + 16
SIZE = 28
NAMES = ["mosaic", "rows", "heights", "blocks", "use", "portal"]

# (id, meta): every material whose step / dig sound differs. Nothing in here may change by itself (no random-tick block: grass next to dirt, farmland, cactus,
# saplings, leaves that decay (meta 4 = player placed), fire, ice or snow next to a light source ...): the two servers' random ticks would differ from run to run.
MATS = [
    (1, 0),      # stone
    (4, 0),      # cobblestone
    (7, 0),      # bedrock
    (45, 0),     # brick
    (49, 0),     # obsidian
    (87, 0),     # netherrack
    (24, 0),     # sandstone
    (98, 0),     # stone brick
    (121, 0),    # end stone
    (5, 0),      # planks (wood)
    (17, 0),     # log (wood)
    (47, 0),     # bookshelf
    (25, 0),     # note block
    (86, 0),     # pumpkin
    (13, 0),     # gravel
    (82, 0),     # clay (gravel)
    (2, 0),      # grass block (never next to dirt, never under anything)
    (18, 4),     # leaves (player placed)
    (19, 0),     # sponge
    (48, 0),     # mossy cobblestone (TNT was here: a redstone block next to it set it off)
    (12, 0),     # sand
    (88, 0),     # soul sand
    (35, 0),     # white wool (cloth)
    (35, 14),    # red wool
    (20, 0),     # glass
    (79, 0),     # ice
    (42, 0),     # iron block (metal)
    (41, 0),     # gold block
    (57, 0),     # diamond block
    (80, 0),     # snow block
    (112, 0),    # nether brick
    (22, 0),     # lapis block
    (133, 0),    # emerald block
    (152, 0),    # redstone block
    (170, 0),    # hay bale
    (172, 0),    # hardened clay
    (173, 0),    # coal block
    (103, 0),    # melon
    (56, 0),     # diamond ore
    (61, 2),     # furnace
    (23, 2),     # dispenser
    (125, 0),    # double wooden slab
    (43, 0),     # double stone slab
    (84, 0),     # jukebox
    (58, 0),     # crafting table
]

# full opaque blocks a torch / rail / plate / wire / carpet / snow layer may stand on
SOLID_FLOORS = {1, 4, 7, 45, 49, 87, 24, 98, 121, 5, 17, 47, 25, 86, 19, 48, 35, 42, 41, 57, 112, 22, 133, 152, 170, 172, 173, 103, 56, 125, 43, 84, 58, 80}
# plants need grass / dirt below
PLANT_FLOORS = {2}

# what stands on top of a floor cell (y 4): (id, meta, needs)  needs: "any", "solid" or "plant"
OVERLAYS = [
    (78, 0, "solid"), (78, 3, "solid"), (78, 7, "solid"),  # snow layers
    (171, 0, "solid"), (171, 5, "solid"),                  # carpet
    (31, 1, "plant"), (31, 2, "plant"),                    # tall grass, fern
    (37, 0, "plant"), (38, 0, "plant"),                    # dandelion, rose
    (44, 0, "any"), (44, 3, "any"), (44, 8, "any"),        # slabs: stone, cobblestone, upside down
    (126, 0, "any"),                                       # wooden slab
    (55, 0, "solid"),                                      # redstone wire
    (27, 0, "solid"),                                      # powered rail
    (66, 0, "solid"),                                      # rail
    (70, 0, "solid"),                                      # stone pressure plate
    (72, 0, "solid"),                                      # wooden pressure plate
    (85, 0, "any"),                                        # fence
    (139, 0, "any"),                                       # cobblestone wall
    (107, 0, "any"),                                       # fence gate
    (67, 0, "any"),                                        # stairs
    (53, 0, "any"),                                        # oak stairs
    (118, 0, "any"),                                       # cauldron
    (44, 5, "any"),                                        # stone brick slab (an anvil was here: its shape is set by whatever drew one last)
    (126, 8, "any"),                                       # wooden slab, upside down (a chest was here: a double chest's shape is set by whatever drew it last)
    (116, 0, "any"),                                       # enchanting table
    (92, 0, "solid"),                                      # cake
    (93, 0, "solid"),                                      # repeater
]


def origin(i):
    return ARENA_X0 + 32 * (i % 4), ARENA_Z0 + 32 * (i // 4)


class Arena:
    def __init__(self, i):
        self.i = i
        self.x0, self.z0 = origin(i)
        self.rng = random.Random(0x5A4D + i)
        self.blocks = {}

    def set(self, x, y, z, bid, meta=0):
        self.blocks[(self.x0 + x, y, self.z0 + z)] = (bid, meta)

    def fill(self, x0, y0, z0, x1, y1, z1, bid, meta=0):
        for x in range(min(x0, x1), max(x0, x1) + 1):
            for y in range(min(y0, y1), max(y0, y1) + 1):
                for z in range(min(z0, z1), max(z0, z1) + 1):
                    self.set(x, y, z, bid, meta)

    def walls(self):
        s = SIZE - 1
        self.fill(0, 4, 0, s, 6, 0, 1)
        self.fill(0, 4, s, s, 6, s, 1)
        self.fill(0, 4, 0, 0, 6, s, 1)
        self.fill(s, 4, 0, s, 6, s, 1)


def overlay_ok(floor, ov):
    need = ov[2]
    if need == "any":
        return floor[0] != 2
    if need == "solid":
        return floor[0] in SOLID_FLOORS
    return floor[0] in PLANT_FLOORS


def mosaic(a):
    """49 patches of 4 x 4 (x, z 0 .. 27): a floor material each, a third with an overlay (not on grass: it would die to dirt)."""
    order = list(MATS)
    a.rng.shuffle(order)
    k = 0
    for px in range(7):
        for pz in range(7):
            mat = order[k % len(order)]
            k += 1
            a.fill(px * 4, 3, pz * 4, px * 4 + 3, 3, pz * 4 + 3, mat[0], mat[1])
            if a.rng.random() < 0.4:
                ov = a.rng.choice(OVERLAYS)
                if not overlay_ok(mat, ov):
                    continue
                # the overlay on the whole patch, or on a few cells of it (fences and the like are walked around)
                for dx in range(4):
                    for dz in range(4):
                        if ov[0] in (85, 139, 107, 67, 53, 118, 116, 92) and a.rng.random() < 0.6:
                            continue
                        a.set(px * 4 + dx, 4, pz * 4 + dz, ov[0], ov[1])


def rows(a):
    """9 rows of 9 patches (3 x 3, z 0 .. 26): the floor materials in MATS order, wrapping."""
    k = 0
    for r in range(9):
        for c in range(9):
            mat = MATS[k % len(MATS)]
            k += 1
            a.fill(c * 3, 3, r * 3, c * 3 + 2, 3, r * 3 + 2, mat[0], mat[1])


HEIGHTS = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 9, 11, 13, 16, 20]


def heights(a):
    """4 x 4 pillars (x 2 + 6 * c, z 2 + 6 * r; 3 x 3 on top), heights 1..14, the top and the floor around each of other materials."""
    k = 0
    for r in range(4):
        for c in range(4):
            h = HEIGHTS[k]
            top = MATS[(k * 5) % len(MATS)]
            low = MATS[(k * 7 + 3) % len(MATS)]
            x, z = 2 + 6 * c, 2 + 6 * r
            a.fill(x - 1, 3, z - 1, x + 4, 3, z + 4, low[0], low[1])
            a.fill(x, 4, z, x + 2, 3 + h, z + 2, top[0], top[1])
            k += 1


CLUSTERS = [(6, 6), (14, 6), (22, 6)]
RING = [(dx, dz) for dx in range(-2, 3) for dz in range(-2, 3) if max(abs(dx), abs(dz)) == 2]


def ring_materials(c):
    """The 16 materials of cluster `c` (MATS order, wrapping)."""
    return [MATS[(c * 16 + k) % len(MATS)] for k in range(16)]


def blocks(a):
    """Three clusters of 16 blocks (the ring of cells two away from the cluster's middle cell, at y 4): the player stands in the middle and digs round the ring."""
    for c, (cx, cz) in enumerate(CLUSTERS):
        for (dx, dz), mat in zip(RING, ring_materials(c)):
            a.set(cx + dx, 4, cz + dz, mat[0], mat[1])


# the ring cells (dx, dz) a use target stands in, with the side of the middle cell they are on
USE_CELLS = [((2, -1), "E"), ((2, 0), "E"), ((2, 1), "E"), ((-2, -1), "W"), ((-2, 0), "W"), ((-2, 1), "W"),
             ((-1, 2), "S"), ((0, 2), "S"), ((1, 2), "S"), ((-1, -2), "N"), ((0, -2), "N"), ((1, -2), "N")]
# the metadata of a door's slab on the player's side, of a button / lever attached to a block behind it, by the side of the middle cell
DOOR_META = {"E": 3, "W": 1, "S": 0, "N": 2}
STICK_META = {"E": 2, "W": 1, "S": 4, "N": 3}  # (the support is behind the target, away from the middle cell: E -> x + 1 -> meta 2)
BEHIND = {"E": (1, 0), "W": (-1, 0), "S": (0, 1), "N": (0, -1)}
# the gate / trapdoor facing metadata that puts the closed panel on the near side (0 .. 3)
GATE_META = {"E": 1, "W": 3, "S": 0, "N": 2}
TRAP_META = {"E": 3, "W": 2, "S": 1, "N": 0}

# the four corner cells: note blocks over another floor each (the instrument is the block below's: sand snare, glass hat, stone bass drum, wood bass)
USE_CORNERS = [((2, 2), "note_snare", (12, 0)), ((-2, 2), "note_hat", (20, 0)), ((2, -2), "note_bd", (1, 0)), ((-2, -2), "note_bass", (5, 0))]

# the targets in the order of the cells; each (name, builder(arena, x, z, side, cell index)) puts its blocks in
USE_TARGETS = ["door", "door_open", "trapdoor", "gate", "stone_button", "wood_button", "lever", "note_block", "repeater", "cake", "jukebox", "gate_open"]


def use_target(a, name, x, z, side):
    bx, bz = BEHIND[side]
    if name in ("door", "door_open"):
        meta = DOOR_META[side] | (4 if name == "door_open" else 0)
        a.set(x, 4, z, 64, meta)
        a.set(x, 5, z, 64, 8)
    elif name == "trapdoor":
        a.set(x, 4, z, 96, TRAP_META[side])
        a.set(x + bx, 4, z + bz, 1)
    elif name in ("gate", "gate_open"):
        a.set(x, 4, z, 107, GATE_META[side] | (4 if name == "gate_open" else 0))
    elif name in ("stone_button", "wood_button"):
        a.set(x + bx, 4, z + bz, 1)
        a.set(x, 4, z, 77 if name == "stone_button" else 143, STICK_META[side])
    elif name == "lever":
        a.set(x + bx, 4, z + bz, 1)
        a.set(x, 4, z, 69, STICK_META[side])
    elif name == "note_block":
        a.set(x, 4, z, 25, 0)
    elif name == "repeater":
        a.set(x, 4, z, 93, 0)
    elif name == "cake":
        a.set(x, 4, z, 92, 0)
    elif name == "jukebox":
        a.set(x, 4, z, 84, 0)


def use(a):
    """Three rings (CLUSTERS) of the twelve targets; the cluster `c` is rotated through the cells by 4 * c."""
    for c, (cx, cz) in enumerate(CLUSTERS):
        for k, ((dx, dz), side) in enumerate(USE_CELLS):
            name = USE_TARGETS[(k + 4 * c) % len(USE_TARGETS)]
            use_target(a, name, cx + dx, cz + dz, side)
        for (dx, dz), name, floor in USE_CORNERS:
            a.set(cx + dx, 3, cz + dz, floor[0], floor[1])
            a.set(cx + dx, 4, cz + dz, 25, 0)


def use_layout(c):
    """[(name, (dx, dz), side)] of cluster `c`."""
    return [(USE_TARGETS[(k + 4 * c) % len(USE_TARGETS)], cell, side) for k, (cell, side) in enumerate(USE_CELLS)] + [(name, cell, "E") for cell, name, _ in USE_CORNERS]


def portal(a):
    """A lone portal block (the b4zoo way: no frame, nothing checks it until a neighbour changes) at (10, 4, 10), axis x."""
    a.set(10, 4, 10, 90, 1)
    a.set(10, 5, 10, 90, 1)


BUILDERS = [mosaic, rows, heights, blocks, use, portal]


def build(i):
    a = Arena(i)
    a.walls()
    BUILDERS[i](a)
    return a.blocks


def apply(w):
    """Put the course into a build_world.World."""
    for i in range(len(NAMES)):
        for (x, y, z), (bid, meta) in build(i).items():
            w.set(x, y, z, bid, meta)


def starts(i, n=8, seed=0):
    """Spots a case in arena `i` may start from: free floor cells (air at y 4 and 5)."""
    blocks_ = build(i)
    rng = random.Random(0x5EED + 31 * i + seed)
    x0, z0 = origin(i)
    out = []
    tries = 0
    while len(out) < n and tries < 4000:
        tries += 1
        x, z = rng.randrange(2, SIZE - 2), rng.randrange(2, SIZE - 2)
        cells = [(x0 + x, y, z0 + z) for y in (4, 5, 6)]
        if any(c in blocks_ for c in cells):
            continue
        out.append((x0 + x + rng.choice([0.5, 0.5, 0.31, 0.69, 0.5]), z0 + z + rng.choice([0.5, 0.5, 0.31, 0.69, 0.5])))
    return out
