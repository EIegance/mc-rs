"""P8-6b (tools/scripts/check_p8_6b_useon.py): the cases of the client-side `useOn` check, one per held item, shared by the world builder
(`build_world.py` `useon` / `useon_creative`) and the harness.

Every case has its own spot on a grid (10 per row, 6 apart, rows 12 apart; the layout is shifted by OX, OZ because the region file has no
negative chunks): the player stands with its feet on y 4 over the floor block (X, 3, Z) (grass unless the case names another), looks where
`yaw` / `pitch` say and clicks the use button on the ticks of `clicks` (one tick each). `extra`: more blocks around, `(dx, y, dz, id, meta)`
relative to (X, Z). `watch`: more cells to log, `(dx, y, dz)`, besides the player's column. `compare`: the logged fields that are compared
(`col` is left out where the server's random world changes make the column differ run to run).
"""

OX, OZ = 240, 240
EYE = 5.620001  # the eye of a player standing on y 4
COLS, DX, DZ = 10, 6, 12
X0, Z0 = OX + 16, OZ + 8

STONE, GRASS, SAND, FARM, SOULSAND, WATER, LAVA, FENCE, RAIL, FRAME, JUKEBOX, LOG = 1, 2, 12, 60, 88, 9, 11, 85, 66, 120, 84, 17


def case(floor=GRASS, extra=(), give="", yaw=0.0, pitch=90.0, clicks=(4,), watch=(), mode="s", ticks=40, known="", local=False, esc_after=0, compare=("col", "held", "heldd", "watch", "handh", "swing"), floor_meta=0):
    return dict(floor=(floor, floor_meta), extra=list(extra), give=give, yaw=yaw, pitch=pitch, clicks=list(clicks), watch=list(watch), mode=mode, ticks=ticks, compare=compare, known=known, local=local, esc_after=esc_after)


KNOWN_PLACE = "the Rust SERVER places it into the player's own cell (vanilla's server counts the player: canPlace(.., null, ..)); the client is right"
KNOWN_FIRE = "a body standing in fire: vy differs by 2.5e-5 every tenth tick (unrelated to the prediction)"
EAST = -90.0  # yaw: looking along +x
FAR = 30.0  # pitch that hits the floor 2.8 blocks east of the player's middle (the cell x + 3), within the 4-block reach, and the floor under water not
SIDE = 42.0  # pitch that hits the floor 1.8 blocks east of the player's middle (the cell x + 2)

CASES = {
    # --- blocks the client places itself (the column shows them at once)
    "door_wood": case(STONE, [(2, 4, 1, STONE, 0)], "/give {n} 324 3", yaw=EAST, pitch=SIDE, local=True),
    "door_iron": case(GRASS, [], "/give {n} 330 2", local=True),
    "door_blocked": case(STONE, [(2, 5, 0, STONE, 0)], "/give {n} 324 2", yaw=EAST, pitch=SIDE),
    "wheat": case(FARM, [], "/give {n} 295 5", floor_meta=7, local=True),
    "melon": case(FARM, [], "/give {n} 362 5", floor_meta=7, local=True),
    "carrot": case(FARM, [], "/give {n} 391 5", floor_meta=7, local=True),
    "wart": case(SOULSAND, [], "/give {n} 372 5", local=True),
    "wheat_wrongsoil": case(GRASS, [], "/give {n} 295 5"),
    "carrot_wrongsoil": case(GRASS, [], "/give {n} 391 5"),
    "redstone": case(STONE, [], "/give {n} 331 5", local=True),
    "repeater": case(STONE, [], "/give {n} 356 3", yaw=40.0, known=KNOWN_PLACE, local=True),
    "comparator": case(STONE, [], "/give {n} 404 3", yaw=200.0, known=KNOWN_PLACE, local=True),
    "cake": case(STONE, [], "/give {n} 354 1", known=KNOWN_PLACE, local=True),
    "reeds": case(SAND, [(1, 3, 0, WATER, 0)], "/give {n} 338 5", local=True),
    "reeds_dry": case(GRASS, [], "/give {n} 338 5"),
    "string": case(STONE, [], "/give {n} 287 5", local=True),
    "flowerpot": case(STONE, [], "/give {n} 390 3", known=KNOWN_PLACE, local=True),
    "cauldron": case(STONE, [], "/give {n} 380 3", known=KNOWN_PLACE, local=True),
    "brewingstand": case(STONE, [], "/give {n} 379 3", known=KNOWN_PLACE, local=True),
    "flint": case(STONE, [], "/give {n} 259 1", known=KNOWN_FIRE, local=True),
    "flint_creative": case(STONE, [], "/give {n} 259 1", mode="c", local=True),
    "skull": case(STONE, [], "/give {n} 397 2 0", yaw=100.0, local=True),
    "cocoa": case(GRASS, [(1, 4, 0, LOG, 3), (1, 5, 0, LOG, 3)], "/give {n} 351 3 3", yaw=EAST, pitch=0.0, local=True),
    "hoe": case(GRASS, [], "/give {n} 290 1"),
    "hoe_stone": case(STONE, [], "/give {n} 290 1"),
    # --- the client leaves the work to the server (the held stack and the cells it changes show when the server's answer arrives)
    "sign": case(STONE, [], "/give {n} 323 4", esc_after=7, ticks=14),
    "minecart": case(STONE, [(2, 4, 0, RAIL, 0)], "/give {n} 328 1", yaw=EAST, pitch=SIDE, local=True),
    "painting": case(STONE, [(1, 4, 0, STONE, 0), (1, 5, 0, STONE, 0)], "/give {n} 321 3", yaw=EAST, pitch=0.0, local=True),
    "painting_twice": case(STONE, [(1, 4, 0, STONE, 0), (1, 5, 0, STONE, 0)], "/give {n} 321 3", yaw=EAST, pitch=0.0, clicks=(4, 24), local=True),
    "frame": case(STONE, [(1, 4, 0, STONE, 0), (1, 5, 0, STONE, 0)], "/give {n} 389 3", yaw=EAST, pitch=0.0, local=True),
    "lead": case(STONE, [(1, 4, 0, FENCE, 0), (1, 5, 0, FENCE, 0)], "/give {n} 420 2", yaw=EAST, pitch=0.0),
    "bed": case(STONE, [], "/give {n} 355 1"),
    "egg": case(STONE, [], "/give {n} 383 2 90"),
    "firecharge": case(STONE, [], "/give {n} 385 3", known=KNOWN_FIRE),
    "eye": case(STONE, [(1, 4, 0, FRAME, 0)], "/give {n} 381 3", yaw=EAST, pitch=39.0),
    "disc": case(STONE, [(1, 4, 0, JUKEBOX, 0)], "/give {n} 2256 1", yaw=EAST, pitch=32.0),
    # (the grass the server spreads is random: the column is not compared)
    "bonemeal_grass": case(GRASS, [], "/give {n} 351 5 15", compare=("held", "heldd", "handh", "swing")),
    # --- the item used in the air at the water or the ground it looks at (`startUsing`)
    "bucket_water_up": case(STONE, [(3, 3, 0, WATER, 0)], "/give {n} 325 1", yaw=EAST, pitch=FAR, watch=[(3, 3, 0)], local=True),
    "bucket_lava_up": case(STONE, [(3, 3, 0, LAVA, 0)], "/give {n} 325 1", yaw=EAST, pitch=FAR, watch=[(3, 3, 0)], local=True),
    "bucket_water_down": case(STONE, [], "/give {n} 326 1", yaw=EAST, pitch=FAR, watch=[(3, 4, 0)], local=True, ticks=12),
    "bucket_lava_down": case(STONE, [], "/give {n} 327 1", yaw=EAST, pitch=FAR, watch=[(3, 4, 0)], local=True),
    "bucket_water_creative": case(STONE, [], "/give {n} 326 1", yaw=EAST, pitch=FAR, watch=[(3, 4, 0)], mode="c", local=True, ticks=12),
    "lilypad": case(STONE, [(3, 3, 0, WATER, 0)], "/give {n} 111 4", yaw=EAST, pitch=FAR, watch=[(3, 4, 0)], local=True),
    "boat": case(STONE, [(3, 3, 0, WATER, 0)], "/give {n} 333 2", yaw=EAST, pitch=FAR, watch=[(3, 3, 0)], local=True),
    # (the same items against the cell beside the player: no entity in the way, the server agrees)
    "repeater_side": case(GRASS, [], "/give {n} 356 3", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "comparator_side": case(GRASS, [], "/give {n} 404 3", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "cake_side": case(GRASS, [], "/give {n} 354 1", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "flowerpot_side": case(GRASS, [], "/give {n} 390 3", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "cauldron_side": case(GRASS, [], "/give {n} 380 3", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "brewingstand_side": case(GRASS, [], "/give {n} 379 3", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "string_side": case(GRASS, [], "/give {n} 287 5", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "flint_side": case(GRASS, [], "/give {n} 259 1", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "skull_side": case(GRASS, [], "/give {n} 397 2 1", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "redstone_side": case(GRASS, [], "/give {n} 331 5", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], local=True),
    "sign_side": case(GRASS, [], "/give {n} 323 4", yaw=EAST, pitch=SIDE, watch=[(2, 4, 0)], esc_after=7, ticks=14),
    # --- P8-8: the use button aimed at the sky (no block, no entity): `useItem` only; the hand drops when the stack comes back changed, no swing
    "air_stone": case(GRASS, [], "/give {n} 1 16", pitch=-40.0),
    "air_door": case(GRASS, [], "/give {n} 324 2", pitch=-40.0),
    "air_sword": case(GRASS, [], "/give {n} 267 1", pitch=-40.0, clicks=(4, 30), ticks=50),
    "air_apple": case(GRASS, [], "/give {n} 260 3", pitch=-40.0),
    "air_bow": case(GRASS, [], "/give {n} 261 1", pitch=-40.0),
    "air_snowball": case(GRASS, [], "/give {n} 332 16", pitch=-40.0, local=True),
    "air_snowball_creative": case(GRASS, [], "/give {n} 332 16", pitch=-40.0, mode="c"),
    "air_egg": case(GRASS, [], "/give {n} 344 16", pitch=-40.0, local=True),
    "air_pearl": case(GRASS, [], "/give {n} 368 4", pitch=-40.0, local=True),
    "air_pearl_creative": case(GRASS, [], "/give {n} 368 4", pitch=-40.0, mode="c"),
    "air_xpbottle": case(GRASS, [], "/give {n} 384 3", pitch=-40.0, local=True),
    "air_splash": case(GRASS, [], "/give {n} 373 3 16421", pitch=-40.0, local=True),
    "air_potion": case(GRASS, [], "/give {n} 373 3 8261", pitch=-40.0),
    "air_bucket": case(GRASS, [], "/give {n} 325 1", pitch=-40.0),
    "air_waterbucket": case(GRASS, [], "/give {n} 326 1", pitch=-40.0),
    "air_helmet": case(GRASS, [], "/give {n} 298 1", pitch=-40.0, local=True),
    "air_bottle": case(GRASS, [], "/give {n} 374 3", pitch=-40.0, local=True),
    "air_boat": case(GRASS, [], "/give {n} 333 2", pitch=-40.0, local=True),
    "air_rod": case(GRASS, [], "/give {n} 346 1", pitch=-40.0),
    "air_flint": case(GRASS, [], "/give {n} 259 1", pitch=-40.0),
    "air_spawnegg": case(GRASS, [], "/give {n} 383 2 90", pitch=-40.0),
    "air_eye": case(GRASS, [], "/give {n} 381 3", pitch=-40.0),
    "air_lead": case(GRASS, [], "/give {n} 420 2", pitch=-40.0),
    "air_hand": case(GRASS, [], "", pitch=-40.0),
}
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
