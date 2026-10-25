"""INTERACT-AUDIT (tools/scripts/check_interact_audit.py): the cases of the click matrix, held item x target x state, shared by the world builder
(`build_world.py` `interact` / `interact_creative`) and the harness. The sibling of `useon_cases.py` (P8-6b), same grid and mechanics:

The player stands with its feet on y 4 over the floor block (X, 3, Z) of its spot (16 spots per row, 6 apart, rows 10 apart), looks east
(`yaw` -90) at `pitch` and presses the use button on the ticks of `clicks` (one tick each) / holds the left button as `lmb` says. The target
is at (X + 2, 4, Z) unless the case says otherwise. What is compared (check_interact_audit.py): the body, the client world's column and
watched cells, the held stack, the hand and the swing (as P8-6b), the packets the client SENDS per tick (id, bytes, the exact cursor) and the
integrated server's own state (watched cells, inventory, food, entity count).

    extra   more blocks, (dx, y, dz, id, meta) relative to (X, Z)
    tiles   block entities, (dx, y, dz, name) or (dx, y, dz, name, {field: int | str})
    ents    entities, (kind, dx, dz) with kind a preset of build_world.py (`ENT_PRESETS`), dx / dz from the middle of the spot cell
    give    the chat commands that fill the inventory (the first one is the held stack)
    clicks  the ticks at which the use button is pressed for one tick; `use_hold`: (start tick, ticks) the use button held
    lmb     the left button: (tick, ticks held), the click in the first tick
    sneak   the sneak key held from tick 1
"""

OX, OZ = 240, 240
EYE = 5.620001  # the eye of a player standing on y 4
COLS, DX, DZ = 16, 6, 10
X0, Z0 = OX + 16, OZ + 8

STONE, GRASS, DIRT, SAND, FARM, SOULSAND, WATER, LAVA, FENCE, RAIL, FRAME, JUKEBOX, LOG = 1, 2, 3, 12, 60, 88, 9, 11, 85, 66, 120, 84, 17

EAST = -90.0  # yaw: looking along +x
P_T = 29.0  # pitch at the middle of a full block at (X + 2, 4, Z)
P_FLAT = 36.0  # pitch at the top of a flat thing at the bottom of that cell (trap door, carpet)
P_ENT = 30.0  # pitch at a mob standing at (X + 2.5, 4, Z + 0.5)
P_FLOOR = 42.0  # pitch at the floor top at (X + 2, 3, Z)
P_WALL = 0.0
ALL = ("col", "held", "heldd", "watch", "handh", "swing", "pkt", "srv")
NOSRV = ("col", "held", "heldd", "watch", "handh", "swing", "pkt")  # (drops that fly to random places and may be picked up: the server's inventory is not comparable)

DRINK = ("col", "held", "heldd", "watch", "swing", "srv")  # (the server finishes the drink: the held button then clicks again with the stack as the slot packet leaves it, a tick apart in the two servers)


def case(floor=GRASS, extra=(), tiles=(), ents=(), give="", yaw=EAST, pitch=P_T, clicks=(4,), use_hold=None, lmb=(), sneak=False, watch=((2, 4, 0),), mode="s", ticks=24, time=6000,
         esc=0, known="", local=False, compare=ALL, floor_meta=0, pin=None, looks=(), screens=True):
    if lmb and tuple(clicks) == (4,):
        clicks = ()
    return dict(floor=(floor, floor_meta), extra=list(extra), tiles=list(tiles), ents=list(ents), give=give, yaw=yaw, pitch=pitch, clicks=list(clicks), use_hold=use_hold,
                lmb=list(lmb), sneak=sneak, watch=list(watch), mode=mode, ticks=ticks, time=time, esc=esc, known=known, local=local, compare=compare, esc_after=esc, looks=list(looks), screens=screens)


def g(*items):
    """The /give commands for (id, count[, damage]) tuples."""
    return ";".join("/give {n} " + " ".join(str(v) for v in it) for it in items)


CASES = {}


def add(name, **kw):
    CASES[name] = case(**kw)


# ---------------------------------------------------------------------------------------------------------------- empty hand on blocks
def use_block(name, bid, meta=0, tile=None, give="", extra=(), **kw):
    tiles = [(2, 4, 0, tile)] if isinstance(tile, str) else ([(2, 4, 0, *tile)] if tile else [])
    add(name, extra=[(2, 4, 0, bid, meta), *extra], tiles=tiles, give=give, **kw)


CONT = dict(esc=12, ticks=24)  # a container window: opened by the server, closed by the escape key at tick 12
use_block("hand_chest", 54, 2, "Chest", **CONT)
use_block("hand_trapchest", 146, 2, "Chest", **CONT)
use_block("hand_workbench", 58, **CONT)
use_block("hand_furnace", 61, 2, "Furnace", **CONT)
use_block("hand_dispenser", 23, 4, "Trap", **CONT)
use_block("hand_dropper", 158, 4, "Dropper", **CONT)
use_block("hand_hopper", 154, 0, "Hopper", **CONT)
use_block("hand_enderchest", 130, 4, "EnderChest", **CONT)
use_block("hand_enchant", 116, 0, "EnchantTable", **CONT)
use_block("hand_anvil", 145, 0, **CONT)
use_block("hand_brewing", 117, 0, "Cauldron", **CONT)
use_block("hand_beacon", 138, 0, "Beacon", **CONT)
use_block("hand_chest_sneak", 54, 2, "Chest", sneak=True, **CONT)
use_block("hand_workbench_sneak", 58, sneak=True, **CONT)
use_block("hand_chest_twice", 54, 2, "Chest", clicks=(4, 8), esc=14, ticks=24)
use_block("hand_noteblock", 25, 0, "Music", clicks=(4, 8, 12), ticks=24)
use_block("hand_jukebox_empty", JUKEBOX, 0, "RecordPlayer")
use_block("hand_jukebox_disc", JUKEBOX, 1, ("RecordPlayer", {"Record": 2256}), compare=("col", "watch", "pkt"), known="the record item pops out at a random place (World.random)")
use_block("hand_cake", 92, 0)
use_block("hand_cauldron", 118, 3)
use_block("hand_flowerpot", 140, 0, pitch=P_FLAT)
use_block("hand_tnt", 46)
use_block("hand_repeater", 93, 0, local=True, pitch=P_FLAT, extra=[(2, 3, 0, STONE, 0)], clicks=(4, 8, 12))
use_block("hand_comparator", 149, 0, ("Comparator", {"OutputSignal": 0}), local=True, pitch=P_FLAT, extra=[(2, 3, 0, STONE, 0)], clicks=(4, 8))
use_block("hand_redstoneore", 73)
use_block("hand_fence", FENCE)
use_block("hand_stairs", 53, 0)
use_block("hand_stone", STONE)
use_block("hand_dragonegg", 122)
use_block("hand_piston", 33, 4)
use_block("hand_grass", GRASS)
use_block("hand_sign", 63, 4, ("Sign", {"Text1": "a", "Text2": "", "Text3": "", "Text4": ""}), pitch=P_T)
use_block("hand_torch", 50, 5)
use_block("hand_sapling", 6, 0, pitch=P_FLAT)
# doors, trap doors, gates: the client's own `use` flips the half-state at once
add("hand_door_wood", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], watch=[(2, 4, 0), (2, 5, 0)], local=True)
add("hand_door_wood_up", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], watch=[(2, 4, 0), (2, 5, 0)], pitch=20.0, local=True)
add("hand_door_iron", extra=[(2, 4, 0, 71, 0), (2, 5, 0, 71, 8)], watch=[(2, 4, 0), (2, 5, 0)])
add("hand_door_twice", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], watch=[(2, 4, 0), (2, 5, 0)], clicks=(4, 8), local=True)
add("hand_door_sneak", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], watch=[(2, 4, 0), (2, 5, 0)], sneak=True, local=True)
add("hand_trapdoor", extra=[(2, 4, 0, 96, 3), (3, 4, 0, STONE, 0)], pitch=P_FLAT, local=True)
add("hand_gate", extra=[(2, 4, 0, 107, 0)], pitch=P_T, local=True)
add("hand_gate_sneak", extra=[(2, 4, 0, 107, 0)], pitch=P_T, sneak=True, local=True)
add("hand_lever", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 69, 2)], clicks=(4, 8))
add("hand_button_stone", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 77, 2)], clicks=(4, 6), ticks=40, local=True)
add("hand_button_wood", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 143, 2)], clicks=(4, 6), ticks=40, local=True)
add("hand_bed_day", extra=[(2, 4, 0, 26, 0), (2, 4, 1, 26, 8)], watch=[(2, 4, 0), (2, 4, 1)])
add("hand_bed_night", extra=[(2, 4, 0, 26, 0), (2, 4, 1, 26, 8)], watch=[(2, 4, 0), (2, 4, 1)], time=14000, ticks=40)
add("hand_air", pitch=-40.0, watch=[])
add("hand_water", extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("hand_lava", extra=[(2, 3, 0, LAVA, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])

# ---------------------------------------------------------------------------------------------------------------- a block in the hand
for nm, held in (("stone", (1, 8)), ("planks", (5, 8))):
    add(f"place_{nm}_floor", give=g(held), pitch=P_FLOOR, watch=[(2, 4, 0)])
    add(f"place_{nm}_wall", give=g(held), extra=[(2, 4, 0, STONE, 0)], pitch=P_T, watch=[(1, 4, 0)])
add("place_stone_twice", give=g((1, 8)), pitch=P_FLOOR, clicks=(4, 8, 12), watch=[(2, 4, 0), (2, 5, 0)])
add("place_stone_water", give=g((1, 8)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("place_stone_ontop", give=g((1, 8)), extra=[(2, 4, 0, STONE, 0)], pitch=45.0, watch=[(2, 4, 0), (2, 5, 0)])
add("place_stone_grass_tall", give=g((1, 8)), extra=[(2, 4, 0, 31, 1)], pitch=P_FLOOR, watch=[(2, 4, 0), (2, 3, 0)])
add("place_stone_snow", give=g((1, 8)), extra=[(2, 4, 0, 78, 0)], pitch=P_FLOOR, watch=[(2, 4, 0), (2, 3, 0)])
add("place_stone_sneak_chest", give=g((1, 8)), extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], sneak=True, watch=[(1, 4, 0), (2, 4, 0), (2, 5, 0)])
add("place_stone_chest", give=g((1, 8)), extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], esc=12, watch=[(1, 4, 0), (2, 4, 0), (2, 5, 0)])
add("place_stone_door", give=g((1, 8)), extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], watch=[(1, 4, 0), (2, 4, 0), (2, 5, 0)])
add("place_stone_lever", give=g((1, 8)), extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 69, 2)], watch=[(1, 4, 0), (2, 4, 0)])
add("place_stone_fence", give=g((1, 8)), extra=[(2, 4, 0, FENCE, 0)], watch=[(1, 4, 0), (2, 4, 0)])
add("place_stone_cake", give=g((1, 8)), extra=[(2, 4, 0, 92, 0)], watch=[(1, 4, 0), (2, 4, 0)])
add("place_stone_noteblock", give=g((1, 8)), extra=[(2, 4, 0, 25, 0)], tiles=[(2, 4, 0, "Music")], watch=[(1, 4, 0), (2, 4, 0)])
add("place_stone_inside", give=g((1, 8)), pitch=80.0, watch=[(0, 4, 0), (0, 3, 0)], clicks=(4,))
# slabs: bottom, top (upper half of a side), double, on a slab of the same kind and of another
add("slab_floor", give=g((44, 8)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("slab_wall_low", give=g((44, 8)), extra=[(2, 4, 0, STONE, 0)], pitch=45.0, watch=[(1, 4, 0)])
add("slab_wall_high", give=g((44, 8)), extra=[(2, 5, 0, STONE, 0)], pitch=18.0, watch=[(1, 5, 0)])
add("slab_on_slab_bottom", give=g((44, 8)), extra=[(2, 4, 0, 44, 0)], pitch=P_FLOOR - 9, watch=[(2, 4, 0), (2, 5, 0)])
add("slab_on_slab_top", give=g((44, 8)), extra=[(2, 4, 0, 44, 8)], pitch=P_FLOOR - 9, watch=[(2, 4, 0), (2, 5, 0)])
add("slab_side_of_slab", give=g((44, 8)), extra=[(2, 4, 0, 44, 0)], pitch=P_FLAT + 2, watch=[(1, 4, 0), (2, 4, 0)])
add("slab_wood_on_stone_slab", give=g((126, 8)), extra=[(2, 4, 0, 44, 0)], pitch=P_FLOOR - 9, watch=[(2, 4, 0), (2, 5, 0)])
add("slab_double", give=g((43, 4)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("slab_stack_down", give=g((44, 8)), extra=[(2, 5, 0, STONE, 0)], pitch=-20.0, watch=[(2, 4, 0), (2, 5, 0)])
# stairs
for yaw, nm in ((EAST, "east"), (0.0, "south"), (90.0, "west"), (180.0, "north")):
    add(f"stairs_floor_{nm}", give=g((53, 8)), pitch=P_FLOOR, yaw=yaw, watch=[(2, 4, 0), (-2, 4, 0), (0, 4, 2), (0, 4, -2)],
        extra=[], local=True)
add("stairs_wall_high", give=g((53, 8)), extra=[(2, 5, 0, STONE, 0)], pitch=18.0, watch=[(1, 5, 0)])
add("stairs_wall_low", give=g((53, 8)), extra=[(2, 4, 0, STONE, 0)], pitch=40.0, watch=[(1, 4, 0)])
# the block faces: torch, ladder, lever, button, chest, furnace, pumpkin, piston, dispenser, repeater, sign
for nm, held in (("torch", (50, 8)), ("ladder", (65, 8)), ("lever", (69, 8)), ("button", (77, 8)), ("trapdoor", (96, 8)), ("gate", (107, 8))):
    add(f"face_{nm}_wall", give=g(held), extra=[(2, 4, 0, STONE, 0)], pitch=P_T, watch=[(1, 4, 0)])
    add(f"face_{nm}_floor", give=g(held), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_torch_ceiling", give=g((50, 8)), extra=[(2, 6, 0, STONE, 0)], pitch=-14.0, watch=[(2, 5, 0)])
for nm, held in (("chest", (54, 8)), ("furnace", (61, 8)), ("dispenser", (23, 8)), ("pumpkin", (86, 8)), ("piston", (33, 8)), ("stickypiston", (29, 8)), ("hopper", (154, 8)),
                 ("dropper", (158, 8)), ("pistonlog", (17, 8)), ("anvil", (145, 1)), ("enderchest", (130, 4)), ("tnt", (46, 4)), ("jukebox", (84, 4)), ("noteblock", (25, 4)),
                 ("cactus", (81, 4)), ("sapling", (6, 4)), ("flower", (38, 4)), ("mushroom", (39, 4)), ("tallgrass", (31, 4)), ("deadbush", (32, 4)), ("vine", (106, 4)),
                 ("cobblewall", (139, 4)), ("netherfence", (113, 4)), ("glasspane", (102, 4)), ("ironbars", (101, 4)), ("snow", (78, 4)), ("fencegate", (107, 4)), ("carpet", (171, 4)),
                 ("leaves", (18, 4)), ("sand", (12, 4)), ("gravel", (13, 4)), ("ice", (79, 4)), ("tripwirehook", (131, 4)), ("rail", (66, 8)), ("poweredrail", (27, 8)), ("detectorrail", (28, 8)),
                 ("daylight", (178, 2)), ("beacon", (138, 1)), ("enchtable", (116, 1)), ("cauldron", (380, 2)), ("brewing", (379, 2)), ("cake", (354, 1))):
    add(f"face_{nm}_floor", give=g(held), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_chest_next", give=g((54, 8)), extra=[(2, 4, 0, 54, 2), (2, 4, 2, STONE, 0)], tiles=[(2, 4, 0, "Chest")], sneak=True, pitch=P_T, watch=[(2, 4, 0), (2, 4, -1), (1, 4, 0), (2, 5, 0)])
add("face_cactus_sand", give=g((81, 4)), extra=[(2, 3, 0, SAND, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_sapling_sand", give=g((6, 4)), extra=[(2, 3, 0, SAND, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_flower_stone", give=g((38, 4)), extra=[(2, 3, 0, STONE, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_vine_wall", give=g((106, 4)), extra=[(2, 4, 0, STONE, 0)], pitch=P_T, watch=[(1, 4, 0)])
add("face_rail_floor_twice", give=g((66, 8)), pitch=P_FLOOR, clicks=(4, 8), watch=[(2, 4, 0), (3, 4, 0)])
NOSIGN = dict(screens=False, compare=("col", "held", "heldd", "watch", "handh", "swing", "srv"))
add("face_sign_floor", give=g((323, 4)), pitch=P_FLOOR, esc=12, watch=[(2, 4, 0)], **NOSIGN)
add("face_sign_wall", give=g((323, 4)), extra=[(2, 4, 0, STONE, 0)], pitch=P_T, esc=12, watch=[(1, 4, 0)], **NOSIGN)
add("face_bed_floor", give=g((355, 1)), pitch=P_FLOOR, watch=[(2, 4, 0), (3, 4, 0), (2, 4, 1), (2, 4, -1)])
add("face_door_floor", give=g((324, 3)), extra=[(2, 3, 0, STONE, 0)], pitch=P_FLOOR, watch=[(2, 4, 0), (2, 5, 0)])
add("face_repeater_floor", give=g((356, 3)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_skull_floor", give=g((397, 2, 0)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_flowerpot_floor", give=g((390, 2)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("face_painting_wall", give=g((321, 2)), extra=[(3, 4, 0, STONE, 0), (3, 5, 0, STONE, 0)], pitch=15.0, watch=[(2, 4, 0)])
# ---------------------------------------------------------------------------------------------------------------- tools and items on blocks
add("tool_flint_tnt", give=g((259, 1)), extra=[(2, 4, 0, 46, 0)], watch=[(2, 4, 0)])
add("tool_flint_tnt_sneak", give=g((259, 1)), extra=[(2, 4, 0, 46, 0)], watch=[(2, 4, 0)], sneak=True)
add("tool_flint_stone", give=g((259, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0), (2, 5, 0), (1, 4, 0)])
add("tool_flint_floor", give=g((259, 1)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_flint_netherrack", give=g((259, 1)), extra=[(2, 3, 0, 87, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_flint_obsidian", give=g((259, 1)), extra=[(2, 3, 0, 49, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_flint_wood", give=g((259, 1)), extra=[(2, 4, 0, 5, 0)], watch=[(2, 4, 0), (1, 4, 0)])
add("tool_flint_creative_tnt", give=g((259, 1)), extra=[(2, 4, 0, 46, 0)], watch=[(2, 4, 0)], mode="c")
add("tool_hoe_grass", give=g((290, 1)), pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_hoe_dirt", give=g((290, 1)), extra=[(2, 3, 0, DIRT, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_hoe_sand", give=g((290, 1)), extra=[(2, 3, 0, SAND, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_hoe_side", give=g((290, 1)), extra=[(2, 3, 0, DIRT, 0)], pitch=P_FLOOR + 12, watch=[(2, 3, 0)])
add("tool_hoe_covered", give=g((290, 1)), extra=[(2, 4, 0, 31, 1)], pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_hoe_creative", give=g((290, 1)), extra=[(2, 3, 0, DIRT, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)], mode="c")
add("tool_hoe_sneak", give=g((290, 1)), extra=[(2, 3, 0, DIRT, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)], sneak=True)
add("tool_shovel_grass", give=g((277, 1)), pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_axe_log", give=g((279, 1)), extra=[(2, 4, 0, LOG, 0)], watch=[(2, 4, 0)])
add("tool_pick_stone", give=g((278, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_sword_block", give=g((276, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_shears_leaves", give=g((359, 1)), extra=[(2, 4, 0, 18, 0)], watch=[(2, 4, 0)])
add("tool_shears_wool", give=g((359, 1)), extra=[(2, 4, 0, 35, 0)], watch=[(2, 4, 0)])
add("tool_bonemeal_sapling", give=g((351, 3, 15)), extra=[(2, 4, 0, 6, 0)], pitch=P_FLAT, watch=[(2, 4, 0), (2, 5, 0)], compare=("held", "heldd", "handh", "swing", "pkt"))
add("tool_bonemeal_grass", give=g((351, 3, 15)), pitch=P_FLOOR, watch=[(2, 3, 0)], compare=("held", "heldd", "handh", "swing", "pkt"))
add("tool_bonemeal_wheat", give=g((351, 3, 15)), extra=[(2, 3, 0, FARM, 7), (2, 4, 0, 59, 3)], pitch=P_FLAT, watch=[(2, 4, 0)], compare=("held", "heldd", "handh", "swing", "pkt"))
add("tool_bonemeal_wheat_ripe", give=g((351, 3, 15)), extra=[(2, 3, 0, FARM, 7), (2, 4, 0, 59, 7)], pitch=P_FLAT, watch=[(2, 4, 0)])
add("tool_bonemeal_stone", give=g((351, 3, 15)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_bonemeal_creative", give=g((351, 3, 15)), extra=[(2, 4, 0, 6, 0)], pitch=P_FLAT, watch=[(2, 4, 0)], mode="c", compare=("held", "heldd", "handh", "swing", "pkt"))
add("tool_dye_wool", give=g((351, 3, 1)), extra=[(2, 4, 0, 35, 0)], watch=[(2, 4, 0)])
add("tool_ink_stone", give=g((351, 3, 0)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_cocoa_jungle", give=g((351, 3, 3)), extra=[(2, 4, 0, LOG, 3)], watch=[(1, 4, 0), (2, 4, 0)])
add("tool_seeds_farmland", give=g((295, 4)), extra=[(2, 3, 0, FARM, 7)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_seeds_grass", give=g((295, 4)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_carrot_farmland", give=g((391, 4)), extra=[(2, 3, 0, FARM, 7)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_potato_farmland", give=g((392, 4)), extra=[(2, 3, 0, FARM, 7)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_melonseeds_farmland", give=g((362, 4)), extra=[(2, 3, 0, FARM, 7)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_pumpkinseeds_farmland", give=g((361, 4)), extra=[(2, 3, 0, FARM, 7)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_netherwart_soulsand", give=g((372, 4)), extra=[(2, 3, 0, SOULSAND, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_reeds_sand_water", give=g((338, 4)), extra=[(2, 3, 0, SAND, 0), (3, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_bucket_water", give=g((325, 1)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_bucket_lava", give=g((325, 1)), extra=[(2, 3, 0, LAVA, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_bucket_flowing", give=g((325, 1)), extra=[(2, 3, 0, 8, 3)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_bucket_ground", give=g((325, 1)), pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_bucket_water_floor", give=g((326, 1)), pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_bucket_water_wall", give=g((326, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(1, 4, 0), (2, 4, 0)])
add("tool_bucket_water_water", give=g((326, 1)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_bucket_water_cauldron", give=g((326, 1)), extra=[(2, 4, 0, 118, 0)], watch=[(2, 4, 0)])
add("tool_bucket_lava_floor", give=g((327, 1)), pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_bucket_lava_water", give=g((327, 1)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_bucket_milk_floor", give=g((335, 1)), pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)])
add("tool_bucket_water_creative", give=g((326, 1)), pitch=P_FLOOR, watch=[(2, 3, 0), (2, 4, 0)], mode="c")
add("tool_bucket_water_nether", give=g((326, 1)), extra=[(2, 3, 0, 87, 0)], pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_bottle_water", give=g((374, 3)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_bottle_cauldron", give=g((374, 3)), extra=[(2, 4, 0, 118, 3)], watch=[(2, 4, 0)])
add("tool_leather_cauldron", give=g((298, 1)), extra=[(2, 4, 0, 118, 3)], watch=[(2, 4, 0)])
add("tool_potion_cauldron", give=g((373, 1, 8261)), extra=[(2, 4, 0, 118, 3)], watch=[(2, 4, 0)])
add("tool_flower_pot", give=g((38, 3)), extra=[(2, 4, 0, 140, 0)], pitch=P_FLAT, watch=[(2, 4, 0)], local=True)
add("tool_flower_pot_sneak", give=g((38, 3)), extra=[(2, 4, 0, 140, 0)], pitch=P_FLAT, watch=[(2, 4, 0)], sneak=True)
add("tool_flower_pot_filled", give=g((38, 3)), extra=[(2, 4, 0, 140, 1)], pitch=P_FLAT, watch=[(2, 4, 0)])
add("tool_flower_pot_stone", give=g((1, 3)), extra=[(2, 4, 0, 140, 0)], pitch=P_FLAT, watch=[(2, 4, 0), (1, 4, 0)])
add("tool_flower_pot_creative", give=g((38, 3)), extra=[(2, 4, 0, 140, 0)], pitch=P_FLAT, watch=[(2, 4, 0)], mode="c")
add("tool_cactus_pot", give=g((81, 3)), extra=[(2, 4, 0, 140, 0)], pitch=P_FLAT, watch=[(2, 4, 0)])
add("tool_disc_jukebox", give=g((2256, 1)), extra=[(2, 4, 0, JUKEBOX, 0)], tiles=[(2, 4, 0, "RecordPlayer")], watch=[(2, 4, 0)])
add("tool_disc_jukebox_full", give=g((2257, 1)), extra=[(2, 4, 0, JUKEBOX, 1)], tiles=[(2, 4, 0, ("RecordPlayer", {"Record": 2256}))], watch=[(2, 4, 0)])
add("tool_disc_creative", give=g((2256, 1)), extra=[(2, 4, 0, JUKEBOX, 0)], tiles=[(2, 4, 0, "RecordPlayer")], watch=[(2, 4, 0)], mode="c")
add("tool_disc_stone", give=g((2256, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_eye_frame", give=g((381, 1)), extra=[(2, 4, 0, FRAME, 0)], pitch=P_T, watch=[(2, 4, 0)])
add("tool_eye_frame_filled", give=g((381, 1)), extra=[(2, 4, 0, FRAME, 4)], pitch=P_T, watch=[(2, 4, 0)])
add("tool_spawnegg_floor", give=g((383, 2, 90)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_spawnegg_creative", give=g((383, 2, 90)), pitch=P_FLOOR, watch=[(2, 4, 0)], mode="c")
add("tool_spawnegg_water", give=g((383, 2, 90)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_spawnegg_spawner", give=g((383, 2, 90)), extra=[(2, 4, 0, 52, 0)], tiles=[(2, 4, 0, ("MobSpawner", {"EntityId": "Pig", "Delay": 20, "MinSpawnDelay": 200, "MaxSpawnDelay": 800, "SpawnCount": 4, "MaxNearbyEntities": 6, "RequiredPlayerRange": 16, "SpawnRange": 4}))], watch=[(2, 4, 0)])
add("tool_minecart_rail", give=g((328, 2)), extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT, watch=[(2, 4, 0)])
add("tool_minecart_floor", give=g((328, 2)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_boat_water", give=g((333, 2)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_boat_floor", give=g((333, 2)), pitch=P_FLOOR, watch=[(2, 3, 0)])
add("tool_lead_fence", give=g((420, 2)), extra=[(2, 4, 0, FENCE, 0)], watch=[(2, 4, 0)])
add("tool_lead_stone", give=g((420, 2)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_nametag_block", give=g((421, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_saddle_block", give=g((329, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_map_block", give=g((395, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_firecharge_floor", give=g((385, 2)), pitch=P_FLOOR, watch=[(2, 4, 0)])
add("tool_firecharge_tnt", give=g((385, 2)), extra=[(2, 4, 0, 46, 0)], watch=[(2, 4, 0)])
add("tool_book_block", give=g((386, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)], esc=12, **NOSIGN)
add("tool_food_block", give=g((297, 3)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)], ticks=60)
add("tool_food_floor_hold", give=g((297, 3)), pitch=P_FLOOR, clicks=(), use_hold=(4, 40), ticks=60, watch=[(2, 4, 0)])
add("tool_rawfood_hold", give=g((319, 3)), pitch=P_FLOOR, clicks=(), use_hold=(4, 40), ticks=60, watch=[(2, 4, 0)])
add("tool_bow_block", give=g((261, 1), (262, 8)), extra=[(2, 4, 0, STONE, 0)], clicks=(), use_hold=(4, 25), ticks=50, watch=[(2, 4, 0)])
add("tool_bow_noarrow", give=g((261, 1)), extra=[(2, 4, 0, STONE, 0)], clicks=(), use_hold=(4, 25), ticks=50, watch=[(2, 4, 0)])
add("tool_sword_block_hold", give=g((267, 1)), extra=[(2, 4, 0, STONE, 0)], clicks=(), use_hold=(4, 10), ticks=30, watch=[(2, 4, 0)])
add("tool_pearl_block", give=g((368, 3)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)], known="the pearl flies with an unseeded gaussian spread: where it lands, and so the teleport, differs per run")
add("tool_snowball_block", give=g((332, 16)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_egg_block", give=g((344, 16)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_potion_drink", give=g((373, 1, 8261)), clicks=(), use_hold=(4, 40), pitch=-20.0, ticks=60, watch=[], compare=DRINK)
add("tool_potion_splash", give=g((373, 2, 16421)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_milk_drink", give=g((335, 1)), clicks=(), use_hold=(4, 40), pitch=-20.0, ticks=60, watch=[], compare=DRINK)
add("tool_rod_water", give=g((346, 1)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, clicks=(4, 14), watch=[(2, 3, 0)])
add("tool_map_air", give=g((395, 1)), pitch=-30.0, watch=[])
add("tool_xpbottle_block", give=g((384, 3)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_armor_block", give=g((298, 1)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_door_wood_wall", give=g((324, 2)), extra=[(2, 4, 0, STONE, 0)], watch=[(1, 4, 0), (1, 5, 0)])
add("tool_sugar_block", give=g((353, 3)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_glowstone_block", give=g((348, 3)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])
add("tool_stick_block", give=g((280, 3)), extra=[(2, 4, 0, STONE, 0)], watch=[(2, 4, 0)])

# ---------------------------------------------------------------------------------------------------------------- left clicks on blocks
LS = dict(yaw=EAST, pitch=P_T)
add("dig_stone_pick", give=g((278, 1)), extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 14)], ticks=30, watch=[(2, 4, 0)])
add("dig_stone_pick_release", give=g((278, 1)), extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 3)], ticks=20, watch=[(2, 4, 0)])
add("dig_stone_fist", extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 8)], ticks=24, watch=[(2, 4, 0)])
add("dig_dirt_fist", extra=[(2, 4, 0, DIRT, 0)], lmb=[(4, 30)], ticks=44, watch=[(2, 4, 0)])
add("dig_dirt_shovel", give=g((277, 1)), extra=[(2, 4, 0, DIRT, 0)], lmb=[(4, 10)], ticks=30, watch=[(2, 4, 0)])
add("dig_log_axe", give=g((279, 1)), extra=[(2, 4, 0, LOG, 0)], lmb=[(4, 14)], ticks=30, watch=[(2, 4, 0)])
add("dig_glass_fist", extra=[(2, 4, 0, 20, 0)], lmb=[(4, 14)], ticks=30, watch=[(2, 4, 0)])
add("dig_leaves_shears", give=g((359, 1)), extra=[(2, 4, 0, 18, 0)], lmb=[(4, 6)], ticks=24, watch=[(2, 4, 0)])
add("dig_chest_axe", give=g((279, 1)), extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], lmb=[(4, 14)], ticks=30, watch=[(2, 4, 0)])
add("dig_torch", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 50, 2)], lmb=[(4, 2)], ticks=20, watch=[(2, 4, 0)])
add("dig_tallgrass", extra=[(2, 4, 0, 31, 1)], lmb=[(4, 2)], ticks=20, watch=[(2, 4, 0)], pitch=P_FLOOR)
add("dig_door", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], lmb=[(4, 20)], ticks=40, watch=[(2, 4, 0), (2, 5, 0)])
add("dig_fire", extra=[(2, 4, 0, 51, 0)], lmb=[(4, 2)], ticks=20, watch=[(2, 4, 0)], pitch=P_FLOOR - 2)
add("dig_bedrock", extra=[(2, 4, 0, 7, 0)], lmb=[(4, 8)], ticks=24, watch=[(2, 4, 0)])
add("dig_obsidian_pick", give=g((278, 1)), extra=[(2, 4, 0, 49, 0)], lmb=[(4, 8)], ticks=24, watch=[(2, 4, 0)])
add("dig_water", extra=[(2, 3, 0, WATER, 0)], pitch=P_FLOOR, lmb=[(4, 4)], ticks=20, watch=[(2, 3, 0)])
add("dig_air_then_block", give=g((278, 1)), extra=[(2, 4, 0, STONE, 0)], pitch=-40.0, looks=[(8, EAST, P_T)], lmb=[(4, 30)], ticks=44, watch=[(2, 4, 0)])
add("dig_air", pitch=-40.0, lmb=[(4, 1), (8, 1), (16, 1)], ticks=30, watch=[])
add("dig_two_blocks", give=g((278, 1)), extra=[(2, 4, 0, STONE, 0), (2, 5, 0, STONE, 0)], lmb=[(4, 30)], ticks=44, watch=[(2, 4, 0), (2, 5, 0)])
add("dig_sword_creative", give=g((276, 1)), extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 2)], mode="c", ticks=20, watch=[(2, 4, 0)])
add("dig_stone_creative", extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 2)], mode="c", ticks=20, watch=[(2, 4, 0)])
add("dig_stone_creative_hold", extra=[(2, 4, 0, STONE, 0), (2, 5, 0, STONE, 0)], lmb=[(4, 14)], mode="c", ticks=30, watch=[(2, 4, 0), (2, 5, 0)])
add("dig_fire_creative", extra=[(2, 4, 0, 51, 0)], lmb=[(4, 2)], mode="c", ticks=20, watch=[(2, 4, 0)], pitch=P_FLOOR - 2)
add("dig_bedrock_creative", extra=[(2, 4, 0, 7, 0)], lmb=[(4, 2)], mode="c", ticks=20, watch=[(2, 4, 0)])
add("dig_chest_creative", extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], lmb=[(4, 2)], mode="c", ticks=20, watch=[(2, 4, 0)])
add("dig_pick_stone_swap", give=g((278, 1), (277, 1)), extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 5)], ticks=24, watch=[(2, 4, 0)])

# ---------------------------------------------------------------------------------------------------------------- entities
def ent(name, kind, give="", dz=0.0, **kw):
    kw.setdefault("pitch", P_ENT)
    kw.setdefault("watch", [])
    add(name, ents=[(kind, 2.0, dz)], give=give, **kw)


for kind in ("cow", "sheep", "pig", "pig_saddled", "chicken", "villager", "mooshroom", "horse_tame", "creeper"):
    ent(f"rent_{kind}_hand", kind, pitch=33.0 if kind == "chicken" else P_ENT, **(dict(esc=12) if kind == "villager" else {}))
ent("rent_cow_bucket", "cow", g((325, 1)))
ent("rent_cow_bucket_creative", "cow", g((325, 1)), mode="c")
ent("rent_cow_bucket_full", "cow", g((325, 1), (1, 64)))
ent("rent_cow_wheat", "cow", g((296, 3)))
ent("rent_cow_wheat_twice", "cow", g((296, 3)), clicks=(4, 8))
ent("rent_cow_wheat_creative", "cow", g((296, 3)), mode="c")
ent("rent_cow_sword", "cow", g((267, 1)))
ent("rent_cow_nametag", "cow", g((421, 1)))
ent("rent_cow_lead", "cow", g((420, 2)))
ent("rent_cow_lead_twice", "cow", g((420, 2)), clicks=(4, 8))
ent("rent_cow_shears", "cow", g((359, 1)))
ent("rent_cow_dye", "cow", g((351, 3, 1)))
ent("rent_cow_snowball", "cow", g((332, 16)))
ent("rent_cow_food", "cow", g((297, 3)))
ent("rent_cow_sneak", "cow", g((296, 3)), sneak=True)
ent("rent_cow_bucket_sneak", "cow", g((325, 1)), sneak=True)
ent("rent_sheep_shears", "sheep", g((359, 1)), compare=NOSRV)
ent("rent_sheep_shears_creative", "sheep", g((359, 1)), mode="c", compare=NOSRV)
ent("rent_sheep_shears_twice", "sheep", g((359, 1)), clicks=(4, 10), compare=NOSRV)
ent("rent_sheep_dye", "sheep", g((351, 3, 1)))
ent("rent_sheep_dye_black", "sheep", g((351, 3, 0)))
ent("rent_sheep_wheat", "sheep", g((296, 3)))
ent("rent_sheep_sheared_dye", "sheep_sheared", g((351, 3, 1)))
ent("rent_sheep_sheared_shears", "sheep_sheared", g((359, 1)))
ent("rent_pig_saddle", "pig", g((329, 1)))
ent("rent_pig_saddle_creative", "pig", g((329, 1)), mode="c")
ent("rent_pig_saddle_twice", "pig", g((329, 1)), clicks=(4, 8))
ent("rent_pig_saddled_saddle", "pig_saddled", g((329, 1)))
ent("rent_pig_carrot", "pig", g((391, 3)))
ent("rent_pig_hand_sneak", "pig_saddled", sneak=True)
ent("rent_chicken_seeds", "chicken", g((295, 3)), pitch=33.0)
ent("rent_chicken_egg", "chicken", g((344, 3)), pitch=33.0)
ent("rent_villager_emerald", "villager", g((388, 3)), esc=12)
ent("rent_villager_nametag", "villager", g((421, 1)), esc=12)
ent("rent_villager_sneak", "villager", sneak=True, esc=12)
ent("rent_villager_egg", "villager", g((383, 2, 90)), esc=12)
ent("rent_creeper_flint", "creeper", g((259, 1)))
ent("rent_creeper_flint_creative", "creeper", g((259, 1)), mode="c")
ent("rent_horse_saddle", "horse_tame", g((329, 1)))
ent("rent_horse_sneak", "horse_tame", sneak=True)
ent("rent_horse_wheat", "horse_tame", g((296, 3)))
ent("rent_horse_apple", "horse_tame", g((260, 3)))
ent("rent_horse_armor", "horse_tame", g((417, 1)))
ent("rent_mooshroom_bowl", "mooshroom", g((281, 1)))
ent("rent_mooshroom_shears", "mooshroom", g((359, 1)), compare=NOSRV)
ent("rent_mooshroom_wheat", "mooshroom", g((296, 3)))
ent("rent_wolf_bone", "wolf_tame", g((352, 2)))
ent("rent_wolf_hand", "wolf_tame", esc=0)
ent("rent_wolf_meat", "wolf_tame", g((363, 2)))
ent("rent_ocelot_fish", "ocelot_tame", g((349, 2)))
ent("rent_wolf_sneak", "wolf_tame", sneak=True)
# hanging things, vehicles
add("rent_frame_empty", ents=[("frame", 2.0, 0.0)], extra=[(3, 4, 0, STONE, 0)], pitch=P_T)
add("rent_frame_item", ents=[("frame_item", 2.0, 0.0)], extra=[(3, 4, 0, STONE, 0)], pitch=P_T, clicks=(4, 8))
add("rent_frame_stick", ents=[("frame", 2.0, 0.0)], give=g((280, 3)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T)
add("rent_frame_stick_twice", ents=[("frame", 2.0, 0.0)], give=g((280, 3)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T, clicks=(4, 8))
add("rent_frame_stick_creative", ents=[("frame", 2.0, 0.0)], give=g((280, 3)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T, mode="c")
add("rent_frame_map", ents=[("frame", 2.0, 0.0)], give=g((395, 1)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T)
add("rent_painting", ents=[("painting", 2.0, 0.0)], extra=[(3, 4, 0, STONE, 0)], pitch=P_T)
add("rent_painting_stick", ents=[("painting", 2.0, 0.0)], give=g((280, 3)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T)
add("rent_minecart_hand", ents=[("minecart", 2.0, 0.0)], extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT, watch=[(2, 4, 0)])
add("rent_minecart_coal", ents=[("minecart_furnace", 2.0, 0.0)], give=g((263, 3)), extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT)
add("rent_minecart_chest", ents=[("minecart_chest", 2.0, 0.0)], extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT, esc=12)
add("rent_minecart_sneak", ents=[("minecart", 2.0, 0.0)], extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT, sneak=True)
add("rent_minecart_stick", ents=[("minecart", 2.0, 0.0)], give=g((280, 3)), extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT)
add("rent_boat_hand", ents=[("boat", 2.0, 0.0)], extra=[(2, 3, 0, WATER, 0)], pitch=P_FLAT)
add("rent_boat_sneak", ents=[("boat", 2.0, 0.0)], extra=[(2, 3, 0, WATER, 0)], pitch=P_FLAT, sneak=True)
add("rent_boat_stick", ents=[("boat", 2.0, 0.0)], give=g((280, 3)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLAT)
# left clicks on entities
ent("lent_cow_fist", "cow", lmb=[(4, 1)], clicks=())
ent("lent_cow_sword", "cow", g((267, 1)), lmb=[(4, 1)], clicks=())
ent("lent_cow_sword_twice", "cow", g((276, 1)), lmb=[(4, 1), (8, 1)], clicks=(), ticks=30)
ent("lent_cow_creative", "cow", lmb=[(4, 1)], clicks=(), mode="c")
ent("lent_cow_bow", "cow", g((261, 1)), lmb=[(4, 1)], clicks=())
ent("lent_cow_hold", "cow", g((276, 1)), lmb=[(4, 6)], clicks=(), ticks=30)
ent("lent_pig_saddle", "pig", g((329, 1)), lmb=[(4, 1)], clicks=())
ent("lent_sheep_pick", "sheep", g((278, 1)), lmb=[(4, 1)], clicks=())
ent("lent_villager_fist", "villager", lmb=[(4, 1)], clicks=())
ent("lent_creeper_sword", "creeper", g((276, 1)), lmb=[(4, 1)], clicks=())
ent("lent_frame_fist", "frame", lmb=[(4, 1)], clicks=(), extra=[(3, 4, 0, STONE, 0)])
ent("lent_frame_item_creative", "frame_item", lmb=[(4, 1)], clicks=(), extra=[(3, 4, 0, STONE, 0)], mode="c")
ent("lent_painting_fist", "painting", lmb=[(4, 1)], clicks=(), extra=[(3, 4, 0, STONE, 0)])
add("lent_minecart_fist", ents=[("minecart", 2.0, 0.0)], extra=[(2, 4, 0, RAIL, 0)], pitch=P_FLAT, lmb=[(4, 1)], clicks=())
add("lent_boat_fist", ents=[("boat", 2.0, 0.0)], extra=[(2, 3, 0, WATER, 0)], pitch=P_FLAT, lmb=[(4, 1)], clicks=())
add("lent_boat_sword", ents=[("boat", 2.0, 0.0)], give=g((276, 1)), extra=[(2, 3, 0, WATER, 0)], pitch=P_FLAT, lmb=[(4, 1)], clicks=())
ent("lent_horse_fist", "horse_tame", lmb=[(4, 1)], clicks=())
# edge: the reach
add("reach_block_in", give=g((1, 8)), extra=[(4, 3, 0, STONE, 0)], pitch=P_FLOOR - 15, watch=[(4, 4, 0), (4, 3, 0)])
add("reach_block_out", give=g((1, 8)), extra=[(5, 3, 0, STONE, 0)], pitch=P_FLOOR - 20, watch=[(5, 4, 0), (5, 3, 0)])
add("reach_creative_far", give=g((1, 8)), extra=[(5, 3, 0, STONE, 0)], pitch=P_FLOOR - 20, watch=[(5, 4, 0), (5, 3, 0)], mode="c")

# ---------------------------------------------------------------------------------------------------------------- appended later (spots keep their numbers)
add("hold_place_floor", give=g((1, 16)), pitch=P_FLOOR, clicks=(), use_hold=(4, 22), ticks=36, watch=[(2, 4, 0), (2, 5, 0), (2, 6, 0), (1, 4, 0)])
add("hold_door", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], clicks=(), use_hold=(4, 22), ticks=36, watch=[(2, 4, 0), (2, 5, 0)], local=True)
add("hold_slab_floor", give=g((44, 16)), pitch=P_FLOOR, clicks=(), use_hold=(4, 22), ticks=36, watch=[(2, 4, 0), (2, 5, 0)])
add("hold_lever", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 69, 2)], clicks=(), use_hold=(4, 14), ticks=30)
add("hold_chest_close", extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], clicks=(), use_hold=(4, 14), ticks=30, esc=12)
for nm, held, kw in (("stone", (1, 8), {}), ("slab", (44, 8), {}), ("stairs", (53, 8), {}), ("door", (324, 3), {}), ("bed", (355, 1), {}), ("torch", (50, 8), {}),
                     ("chest", (54, 8), {}), ("furnace", (61, 8), {}), ("trapdoor", (96, 8), {}), ("glass", (20, 8), {}), ("lilypad", (111, 4), {}), ("reeds", (338, 4), {}),
                     ("sapling", (6, 4), {}), ("boat", (333, 2), {}), ("minecart", (328, 2), {}), ("tnt", (46, 4), dict(floor=STONE)), ("anvil", (145, 1), {})):
    add(f"cplace_{nm}", give=g(held), pitch=P_FLOOR, mode="c", watch=[(2, 4, 0), (3, 4, 0), (2, 5, 0), (2, 3, 0)], **kw)
add("cplace_sign", give=g((323, 4)), pitch=P_FLOOR, mode="c", esc=12, watch=[(2, 4, 0)], **NOSIGN)
add("cplace_stone_chest", give=g((1, 8)), extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], mode="c", esc=12, watch=[(1, 4, 0), (2, 4, 0), (2, 5, 0)])
add("cplace_stone_door", give=g((1, 8)), extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], mode="c", watch=[(1, 4, 0), (2, 4, 0)], local=True)
add("cuse_chest", extra=[(2, 4, 0, 54, 2)], tiles=[(2, 4, 0, "Chest")], mode="c", esc=12)
add("cuse_furnace", extra=[(2, 4, 0, 61, 2)], tiles=[(2, 4, 0, "Furnace")], mode="c", esc=12)
add("cuse_lever", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 69, 2)], mode="c", clicks=(4, 8))
add("cuse_door", extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], mode="c", watch=[(2, 4, 0), (2, 5, 0)], local=True)
add("cuse_cake", extra=[(2, 4, 0, 92, 0)], mode="c")
add("cuse_noteblock", extra=[(2, 4, 0, 25, 0)], tiles=[(2, 4, 0, "Music")], mode="c", clicks=(4, 8))
add("cuse_bed", extra=[(2, 4, 0, 26, 0), (2, 4, 1, 26, 8)], mode="c", watch=[(2, 4, 0), (2, 4, 1)])
add("sneak_place_stone", give=g((1, 8)), pitch=P_FLOOR, sneak=True, watch=[(2, 4, 0)])
add("sneak_place_slab", give=g((44, 8)), pitch=P_FLOOR, sneak=True, watch=[(2, 4, 0)])
add("sneak_lever_stone", give=g((1, 8)), extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 69, 2)], sneak=True, watch=[(2, 4, 0), (1, 4, 0)])
add("sneak_door_stone", give=g((1, 8)), extra=[(2, 4, 0, 64, 0), (2, 5, 0, 64, 8)], sneak=True, watch=[(1, 4, 0), (2, 4, 0), (2, 5, 0)])
add("sneak_noteblock_stone", give=g((1, 8)), extra=[(2, 4, 0, 25, 0)], tiles=[(2, 4, 0, "Music")], sneak=True, watch=[(1, 4, 0), (2, 4, 0)])
add("sneak_cake_stone", give=g((1, 8)), extra=[(2, 4, 0, 92, 0)], sneak=True, watch=[(1, 4, 0), (2, 4, 0)])
add("sneak_flowerpot_flower", give=g((38, 3)), extra=[(2, 4, 0, 140, 0)], pitch=P_FLAT, sneak=True, watch=[(2, 4, 0)])
add("sneak_trapdoor_stone", give=g((1, 8)), extra=[(2, 4, 0, 96, 3), (3, 4, 0, STONE, 0)], pitch=P_FLAT, sneak=True, watch=[(2, 4, 0), (2, 5, 0)])
add("rent_frame_stone", ents=[("frame", 2.0, 0.0)], give=g((1, 8)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T)
add("rent_frame_item_stick", ents=[("frame_item", 2.0, 0.0)], give=g((280, 3)), extra=[(3, 4, 0, STONE, 0)], pitch=P_T, clicks=(4, 8))
add("rent_cow_stone", ents=[("cow", 2.0, 0.0)], give=g((1, 8)), pitch=P_ENT, watch=[])
add("rent_cow_door", ents=[("cow", 2.0, 0.0)], give=g((324, 3)), pitch=P_ENT, watch=[])
add("rent_cow_rod", ents=[("cow", 2.0, 0.0)], give=g((346, 1)), pitch=P_ENT, watch=[])
add("rent_cow_bow", ents=[("cow", 2.0, 0.0)], give=g((261, 1), (262, 8)), pitch=P_ENT, clicks=(), use_hold=(4, 20), ticks=40, watch=[])
add("rent_sheep_stone_creative", ents=[("sheep", 2.0, 0.0)], give=g((1, 8)), pitch=P_ENT, mode="c", watch=[])
add("lent_cow_hold_fist", ents=[("cow", 2.0, 0.0)], pitch=P_ENT, lmb=[(4, 12)], clicks=(), ticks=30, watch=[])
add("lent_cow_two_clicks", ents=[("cow", 2.0, 0.0)], pitch=P_ENT, lmb=[(4, 1), (6, 1), (8, 1)], clicks=(), ticks=30, watch=[])
add("dig_two_clicks_stone", give=g((278, 1)), extra=[(2, 4, 0, STONE, 0)], lmb=[(4, 1), (7, 1)], ticks=30, watch=[(2, 4, 0)])
add("dig_ladder", extra=[(3, 4, 0, STONE, 0), (2, 4, 0, 65, 4)], lmb=[(4, 4)], ticks=24, watch=[(2, 4, 0)])
add("dig_cobweb_sword", give=g((276, 1)), extra=[(2, 4, 0, 30, 0)], lmb=[(4, 8)], ticks=24, watch=[(2, 4, 0)])
add("dig_sign", extra=[(2, 4, 0, 63, 4)], tiles=[(2, 4, 0, ("Sign", {"Text1": "a", "Text2": "", "Text3": "", "Text4": ""}))], lmb=[(4, 12)], ticks=30, watch=[(2, 4, 0)])
add("dig_grass_shovel_creative", give=g((277, 1)), pitch=P_FLOOR, lmb=[(4, 2)], mode="c", ticks=20, watch=[(2, 3, 0)])

# (a dug block's drop flies to a random place and is picked up in one run and not in the other: the server's inventory and entity count may
# differ by the pickup at the end, see `compare_srv`)
for _n in CASES:
    if _n.startswith(("dig_", "lent_")):
        CASES[_n]["drops"] = True

# (the rider's body: the harness pins the player at y 5.620001, which the original's server hands back at the mount (the port's server has the
# same place as 5.62000000477); a boat floats up out of the floor block by the physics of its tick, which the two servers reach a tick apart; and
# the port's rider runs no travel of its own (the original's `rideTick` ticks the body first: vy -0.0784, onGround false, see the audit's leftovers))
RIDE = "the mounted body: harness pin at y 5.620001, server timing of the vehicle, the rider's own travel tick (leftover)"
for _n in CASES:
    if _n in ("rent_minecart_hand", "rent_minecart_sneak", "rent_minecart_stick", "rent_boat_hand", "rent_boat_sneak", "rent_boat_stick") or _n in ("rent_pig_saddled_hand", "rent_pig_saddle_twice", "rent_pig_saddled_saddle", "rent_pig_hand_sneak", "rent_horse_tame_hand"):
        CASES[_n]["known"] = CASES[_n]["known"] or RIDE
# (a cow hit with the left button held: it is knocked back and walks on a Random of its own, so the tick at which the crosshair finds the block behind
# it, and the dig starts there, is 3 to 10 in the original's own runs)
CASES["lent_cow_hold_fist"]["known"] = "the hit cow leaves the crosshair at a different tick in every run, the dig behind it starts then (3 to 10 in the original)"
# (a flowing bucket's water reaches the player: the body follows the server's block updates, a tick apart between the two servers and the runs)
for _n in ("tool_bucket_water_wall", "tool_bucket_water_creative", "tool_bucket_water_nether"):
    CASES[_n]["known"] = CASES[_n]["known"] or "the water the bucket pours reaches the body: it follows the server's block updates, whose tick differs run to run"

NAMES = list(CASES)


def spot(name):
    """The (X, Z) of the case's player (the cell; the player stands at +0.5)."""
    k = NAMES.index(name)
    return X0 + DX * (k % COLS), Z0 + DZ * (k // COLS)


def blocks(name):
    """The blocks the world builder sets for the case: (x, y, z, id, meta)."""
    c = CASES[name]
    x, z = spot(name)
    out = [(x, 3, z, c["floor"][0], c["floor"][1])]
    for dx, y, dz, bid, meta in c["extra"]:
        out.append((x + dx, y, z + dz, bid, meta))
    return out
