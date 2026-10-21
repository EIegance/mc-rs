"""P7-12: the fuzz scenes of the entity lighting (`tools/screens/scenes/p712_fz*.txt`), written from fixed seeds.

    python -I tools/screens/gen_p712_fuzz.py [N]       (default 12 scenes: p712_fz01 .. p712_fz12)

Each scene is the third person view (`view=1`) of the own player at a random yaw / pitch, with random players (stuck arrows, armour,
held items, names, sneaking) and mobs, items and xp orbs in front of it, at day, dusk or night, in the open (`ents`) or partly under a
stone roof (`ents_shade`). What it guards: the state one renderer leaves for the next (`LivingEntityRenderer.renderStuckArrows` sets
the lights again in its player's model space, `SlimeRenderer` leaves `GL_NORMALIZE` on, the glint its blend function), the light
level at each entity and the draw order (the scene's entities in their line order, the own player first, as the original's
`World.entities`). The original client draws the golden (`screens.py oracle`), the port must match it (`screens.py all`).
The scenes are regenerated identically from the seeds; edit this file, not the scenes.
"""
import random
import sys
from pathlib import Path

SCENES = Path(__file__).resolve().parent / "scenes"

ARMOR = [(298, 299, 300, 301), (302, 303, 304, 305), (306, 307, 308, 309), (310, 311, 312, 313), (314, 315, 316, 317)]
HELD = [0, 276, 267, 261, 1, 2, 50, 264, 283, 346, 358]
MOBS = ["zombie", "skeleton", "pig", "cow", "creeper", "spider", "chicken", "sheep", "pigman", "villager", "slime", "enderman"]
NAMES = ["Alex", "Notch_Fan", "Builder", "Miner42", "Dinnerbone", "zz"]
TIMES = [6000, 6000, 12100, 1000, 18000]


def scene(k: int) -> str:
    r = random.Random(7120 + k)
    shade = k % 2 == 0
    world = "ents_shade" if shade else "ents"
    px, pz = (18.5, 15.5) if shade else (16.5, 16.5)
    yaw = r.choice([0, 45, 90, 135, 180, 225, 270, 315]) + r.randint(-20, 20)
    # (below about 17 degrees the eyes' ray meets no block within reach: the capture draws the block outline with `nametags=1`
    # (`hideGui` off), the port's scene mode draws none)
    pitch = r.randint(3, 16)
    time = r.choice(TIMES)
    lines = [
        f"# P7-12 fuzz scene {k} (tools/screens/gen_p712_fuzz.py, seed {7120 + k}): the own player in the third person view and random",
        "# players / mobs / items in front of it; the lights one renderer leaves for the next (stuck arrows), the light level at each entity",
        f"world={world}", "seed=1", f"x={px}", "y=5.62", f"z={pz}", f"yaw={yaw}", f"pitch={pitch}", f"time={time}", "weather=clear",
        "wait=200", "view=1", "nametags=1",
    ]
    import math
    fx, fz = -math.sin(math.radians(yaw)), math.cos(math.radians(yaw))
    rx, rz = -fz, fx
    n = r.randint(4, 7)
    arrows_first = k % 3 != 0
    for i in range(1, n + 1):
        d = r.uniform(2.0, 7.0)
        s = r.uniform(-3.0, 3.0)
        x = round(px + fx * d + rx * s, 2)
        z = round(pz + fz * d + rz * s, 2)
        x = min(max(x, 1.5), 30.5)
        z = min(max(z, 1.5), 30.5)
        ey = r.randint(0, 359)
        roll = r.random()
        if i == 1 and arrows_first or roll < 0.45:
            kv = [f"yaw={ey}"]
            if i == 1 and arrows_first or r.random() < 0.4:
                kv.append(f"stuck={r.randint(1, 6)} nid={r.randint(1, 5000)}")
            if r.random() < 0.4:
                a = r.choice(ARMOR)
                kv.append(f"helmet={a[0]} chest={a[1]} legs={a[2]} boots={a[3]}")
            h = r.choice(HELD)
            if h:
                kv.append(f"held={h}")
            if r.random() < 0.5:
                kv.append(f"name={r.choice(NAMES)}")
            if r.random() < 0.2:
                kv.append("sneak=1")
            lines.append(f"e{i}=player {x} 4 {z} " + " ".join(kv))
        elif roll < 0.85:
            mob = r.choice(MOBS)
            kv = [f"yaw={ey}"]
            if mob == "slime":
                kv.append(f"size={r.choice([1, 2])}")
            if mob in ("zombie", "skeleton", "pigman") and r.random() < 0.5:
                kv.append(f"held={r.choice([267, 261, 283])}")
            lines.append(f"e{i}={mob} {x} 4 {z} " + " ".join(kv))
        elif roll < 0.95:
            lines.append(f"e{i}=item {x} 4.1 {z} id={r.choice([1, 276, 264, 50, 35])} count={r.randint(1, 20)} age={r.randint(1, 90)} hover={round(r.uniform(0, 6), 1)}")
        else:
            lines.append(f"e{i}=xporb {x} 4.2 {z} xp={r.choice([3, 11, 37])}")
    return "\n".join(lines) + "\n"


def main(argv):
    n = int(argv[0]) if argv else 12
    for k in range(1, n + 1):
        path = SCENES / f"p712_fz{k:02d}.txt"
        path.write_text(scene(k), encoding="utf-8")
        print(path.name)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
