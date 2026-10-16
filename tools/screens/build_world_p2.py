"""The worlds of the playtest-2 re-check (tools/scripts/check_playtest2.py): the `mp_net` floor (stone, y 3, x 240 .. 300, z 230 .. 300, world
spawn (264, 4, 250)) with one thing per scenario, no ring of window blocks. Survival unless the scenario says otherwise.

    python -I tools/screens/build_world_p2.py NAME DEST_DIR
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_world as bw  # noqa: E402
from build_world import b_, comp, f, i, lst, s, sh, COMPOUND  # noqa: E402

MOB = dict(Health=sh(20), HealF=f(20.0), AbsorptionAmount=f(0.0), DeathTime=sh(0), HurtTime=sh(0), AttackTime=sh(0), CanPickUpLoot=b_(0),
           PersistenceRequired=b_(1), CustomNameVisible=b_(0), Leashed=b_(0))
BABY = dict(Age=i(0), InLove=i(0), ForcedAge=i(0))


def floor():
    w = bw.World()
    w.game_type = 0
    w.generator = "default"
    w.ring = 40
    w.fill(240, 3, 230, 300, 3, 300, 1)
    return w


def p2lead():
    """A cow to tie."""
    w = floor()
    w.entity("Cow", 268.5, 4.0, 246.5, **MOB, **BABY)
    return w


def p2ender():
    """An enderman under a stone roof (it would teleport away from the sun), 12 blocks north of the spawn."""
    w = floor()
    w.fill(255, 9, 228, 275, 9, 245, 1)
    w.entity("Enderman", 264.5, 4.0, 238.5, carried=sh(0), carriedData=sh(0), **MOB)
    return w


def p2silver():
    """Monster-egg stone (97, metadata 0) in a row."""
    w = floor()
    for x in (266, 268, 270):
        w.set(x, 4, 246, 97, 0)
    return w


def p2plate():
    """A stone and a wooden pressure plate."""
    w = floor()
    w.set(266, 4, 246, 70)
    w.set(270, 4, 246, 72)
    return w


def p2piston():
    """A piston facing up with a stone block over it."""
    w = floor()
    w.set(270, 4, 246, 33, 1)
    w.set(270, 5, 246, 1)
    return w


def p2dig():
    """A row of stone at eye height (y 5) east of the standing spot (263.5, 244.5)."""
    w = floor()
    for x in range(266, 270):
        w.set(x, 5, 244, 1)
    return w


def p2cart():
    """Rails for the carts."""
    w = floor()
    for x in range(268, 273):
        w.set(x, 4, 246, 66)
    return w


def p2beacon():
    """A one-layer iron pyramid (the floor replaced) with a beacon, the sky open."""
    w = floor()
    w.fill(267, 3, 247, 269, 3, 249, 42)
    w.set(268, 4, 248, 138)
    w.tile(268, 4, 248, "Beacon", Levels=i(0), Primary=i(0), Secondary=i(0))
    return w


def p2table():
    """An enchanting table without bookshelves."""
    w = floor()
    w.set(268, 4, 248, 116)
    w.tile(268, 4, 248, "EnchantTable")
    return w


def web(volume):
    w = floor()
    if volume:
        w.fill(260, 4, 230, 268, 30, 246, 30)
    return w


WORLDS = {"p2lead": p2lead, "p2ender": p2ender, "p2silver": p2silver, "p2plate": p2plate, "p2piston": p2piston, "p2dig": p2dig, "p2cart": p2cart,
          "p2beacon": p2beacon, "p2table": p2table, "p2web": lambda: web(True), "p2noweb": lambda: web(False)}


def main():
    name, dest = sys.argv[1], sys.argv[2]
    WORLDS[name]().write(dest, (264, 4, 250))


if __name__ == "__main__":
    main()
