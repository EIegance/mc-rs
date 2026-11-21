"""clivil_gen_scene.py - CLIENT-VILLAGE-CPU's town scene: the sod9_village world (seed 60) with a crowd of overhaul villagers.

    python -I tools/scripts/clivil_gen_scene.py OUT_DIR [--n 120]

Writes OUT_DIR/clivil_town.txt: ~N villagers with every look the overhaul gives (profession, level, guard ranks with armour and weapons, held tools, activities such as
work / sit / meal / march / ring / sleep, a bandit or two), a few iron golems, around the camera of sod9_village. Deterministic (fixed seed).
"""
import random
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def build(n=120, size=None, mode='mixed'):
    src = (ROOT / "tools" / "screens" / "scenes" / "sod9_village.txt").read_text(encoding="utf-8").splitlines()
    head = [l for l in src if not re.match(r"\s*(e\d+\s*=|width|height|mask)", l)]
    rnd = random.Random(1117)
    ents = []
    swords = [267, 272, 276, 283]
    armour = [(298, 299, 300, 301), (302, 303, 304, 305), (306, 307, 308, 309), (310, 311, 312, 313)]
    tools = [257, 258, 256, 290, 292, 346, 297, 296, 340, 388, 261]
    for i in range(n):
        x = 158.0 + rnd.random() * 38
        z = 2.0 + rnd.random() * 28
        y = 70 + rnd.choice((0, 0, 0, 2, 5))
        yaw = rnd.randrange(360)
        kind = i % 12
        if kind == 11 and mode == 'mixed':
            ents.append(f"irongolem {x:.1f} {y} {z:.1f} yaw={yaw} " + rnd.choice(("", "attackticks=5", "rose=200")))
            continue
        prof = rnd.choice((0, 1, 2, 3, 4, 5, 15, 15))
        if mode == 'plain':
            prof = rnd.choice((0, 1, 2, 3, 4, 5))
        elif mode == 'guards':
            prof = 15
        level = rnd.randint(1, 5)
        rank = rnd.randint(1, 3) if prof == 15 else 0
        act = rnd.choice((0, 0, 1, 1, 2, 3, 5, 7, 8, 9))
        meta = prof | (level << 8) | (rank << 14)
        if i % 37 == 5 and mode == 'mixed':
            meta = 16 | (1 << 8) | (1 << 16)
        parts = [f"villager {x:.1f} {y} {z:.1f} yaw={yaw} profession={prof % 6} vox={meta} voxact={act} voxint={rnd.randint(0, 9)}"]
        if prof == 15:
            parts.append(f"held={rnd.choice(swords)}")
            a = rnd.choice(armour)
            for key, idv in zip(("helmet", "chest", "legs", "boots"), a):
                if rnd.random() < 0.8:
                    parts.append(f"{key}={idv}")
            if rnd.random() < 0.3:
                parts.append("attack=0.5")
        elif rnd.random() < 0.6 and mode != 'plain':
            parts.append(f"held={rnd.choice(tools)}")
        if rnd.random() < 0.1:
            parts.append("age=-24000")
        ents.append(" ".join(parts))
    out = head + [f"e{i + 1}={e}" for i, e in enumerate(ents)]
    if size:
        out += [f"width={size[0]}", f"height={size[1]}"]
    return "\n".join(out) + "\n"


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    n = int(sys.argv[sys.argv.index("--n") + 1]) if "--n" in sys.argv else 120
    (out / "clivil_town.txt").write_text(build(n), encoding="utf-8")
    print(out / "clivil_town.txt")
