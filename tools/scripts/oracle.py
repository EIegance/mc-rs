#!/usr/bin/env python3
"""
Regenerate oracle golden data from the original game code (Phase 1).

The probes (oracle/java/src, oracle/java/server-src, shared oracle/java/common) are compiled against the
deobfuscated *named* jars, then remapped to official (obfuscated) names with tiny-remapper and run against
Mojang's ORIGINAL client.jar / server.jar (DECISIONS D30): the named jars carry restored metadata (generic
signatures, inner-class attributes) and widened access that can change reflection-dependent behaviour.
Golden files go to the gitignored oracle/golden/ (in a worktree: oracle/golden-overlay/, see golden_paths.py) together with a
manifest of SHA-256 hashes.

Usage:
  python -I tools/scripts/oracle.py                 capture all suites, twice, and require identical output
  python -I tools/scripts/oracle.py random noise    only these suites
  python -I tools/scripts/oracle.py -j 8 worldtempt worldbreed
                                                    world suites (and their reruns) N at a time (default 6)
"""
import concurrent.futures
import hashlib
import json
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths  # noqa: E402
import setup_reference as s  # noqa: E402

ORACLE = s.ROOT / "oracle"
SRC = ORACLE / "java" / "src"
BUILD = ORACLE / "build"
# where captures are written: oracle/golden-overlay in a worktree (reads look there first, then in the shared oracle/golden;
# land.py promotes the overlay), oracle/golden itself in the main checkout (golden_paths.py)
GOLDEN = golden_paths.write_dir(s.ROOT)
NAMED = s.REF / "jars" / "client-named.jar"
SERVER_NAMED = s.REF / "jars" / "server-named.jar"
SERVER_SRC = ORACLE / "java" / "server-src"
COMMON_SRC = ORACLE / "java" / "common"
SERVER_NAMED_JAR = s.REF / "jars" / "server-named.jar"
# official -> named mappings with inner classes in their nested Outer$Inner form (as in the named jars)
NESTED_TINY = s.REF / "jars" / "feather-nested.tiny"

# Whole-world suites: the original dedicated server generates + populates its spawn area (no ticking), see
# oracle/java/server-src/oracle/ServerProbe.java. Offline mode, loopback only, ephemeral port (never online auth).
WORLDS = {
    "worlddefault": {"level-seed": "42", "level-type": "DEFAULT"},
    "worldlarge": {"level-seed": "-6214737271302233462", "level-type": "LARGEBIOMES"},
    # the same worlds without structures: population acceptance before structures are ported (D36)
    "worldnostruct": {"level-seed": "42", "level-type": "DEFAULT", "generate-structures": "false"},
    "worldnostructlarge": {"level-seed": "-6214737271302233462", "level-type": "LARGEBIOMES", "generate-structures": "false"},
    # seed 9: desert, extreme hills, forest, taiga, swamp, jungle; seed 4: mushroom island, desert, ocean, beach and a
    # spawn search that loads 802 chunks (found with crates/mc-core/examples/worldgen_scan.rs)
    "worldseed9": {"level-seed": "9", "level-type": "DEFAULT", "generate-structures": "false"},
    "worldseed4": {"level-seed": "4", "level-type": "DEFAULT", "generate-structures": "false"},
    # seed 4 with structures: the mushroom island's mooshrooms in the reproduced population spawning (D47)
    "worldseed4s": {"level-seed": "4", "level-type": "DEFAULT"},
    # worlds with structures whose spawn areas hold a temple (and no village): seed 2 a witch hut, seed 53 a jungle
    # temple, seed 38 a desert pyramid (found with crates/mc-core/tests/find_temple_seed.rs)
    "worldseed2": {"level-seed": "2", "level-type": "DEFAULT"},
    "worldseed53": {"level-seed": "53", "level-type": "DEFAULT"},
    "worldseed38": {"level-seed": "38", "level-type": "DEFAULT"},
    # worlds with villages at spawn: plains (seeds 3, 60) and desert (seeds 36, 138) (find_temple_seed.rs)
    "worldseed3": {"level-seed": "3", "level-type": "DEFAULT"},
    "worldseed60": {"level-seed": "60", "level-type": "DEFAULT"},
    "worldseed36": {"level-seed": "36", "level-type": "DEFAULT"},
    "worldseed138": {"level-seed": "138", "level-type": "DEFAULT"},
    # light engine script on the live ServerWorld after spawn generation (LightProbe)
    "worldlight": {"level-seed": "42", "level-type": "DEFAULT", "mode": "light"},
    # structure layout (starts + pieces as created, map order) over 81x81 chunks around spawn (StructureProbe)
    "structdefault": {"level-seed": "42", "level-type": "DEFAULT", "mode": "structures"},
    "structlarge": {"level-seed": "-6214737271302233462", "level-type": "LARGEBIOMES", "mode": "structures"},
    # the server tick loop without players (ServerProbe ticks mode): World.random seeded, 400 x ServerWorld.tick()
    "worldticks": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 400"},
    # a jungle temple (tripwire hook ticks), 600 ticks; a plains village through a whole day and night (darkness,
    # the village siege's midnight draw), 24100 ticks
    "worldticks53": {"level-seed": "53", "level-type": "DEFAULT", "mode": "ticks 600"},
    "worldticks3": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 24100"},
    # 60 fires lit around spawn (seed 3: trees and a village), then 1200 ticks: fire spread and burning
    "worldfire": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 1200 fire"},
    # a player standing at spawn (seed 3: village, forest): random ticks in the 15x15 chunks around it, light checks,
    # light-gap rechecks, the cave sound; mob spawning off (spawn-animals / spawn-monsters false)
    "worldplayer": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 600 player",
                    "spawn-animals": "false", "spawn-monsters": "false"},
    # a player at spawn in seed 24 (jungle with vines and cocoa, snow), 6000 ticks
    "worldplayer24": {"level-seed": "24", "level-type": "DEFAULT", "mode": "ticks 6000 player",
                      "spawn-animals": "false", "spawn-monsters": "false"},
    # a player at spawn in seed 3 with 600 plantings of saplings / stems / nether wart around it, plus targeted set-ups, 12000 ticks
    "worldplants": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 12000 plants",
                    "spawn-animals": "false", "spawn-monsters": "false"},
    # the player suites at night (time of day 13000: grass death, darkness) and in rain (seed 24: snow; with the
    # plantings, so stems' farmland is rained on)
    "worldnight": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 6000 player night",
                   "spawn-animals": "false", "spawn-monsters": "false"},
    "worldrain": {"level-seed": "24", "level-type": "DEFAULT", "mode": "ticks 6000 plants rain",
                  "spawn-animals": "false", "spawn-monsters": "false"},
    # entities ticked too (tick + tickEntities): falling blocks from the scheduled ticks generation left (seed 3: ~3000
    # sand / gravel blocks over air and water); entities tick for the first 1200 ticks only (no players: idle timeout)
    "worldfalling": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 1300 entities"},
    "worldfalling42": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1300 entities"},
    # primed TNT and explosions (seed 42: snowy taiga, no village at spawn) with the entity ticks
    "worldtnt": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 400 tnt"},
    # fire burning TNT (seed 42, entity ticks): 14 sites with TNT blocks around a fire, 600 ticks (D52)
    "worldfiretnt": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 600 firetnt"},
    # pistons (seed 42, entity ticks): 40 machines with block events, moving blocks and pushed items, 600 ticks (D54)
    "worldpistons": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 600 pistons"},
    # powered / activator / detector rails with power blocks (seed 3, a player at spawn: random ticks), 300 ticks (D55)
    "worldrails": {"level-seed": "3", "level-type": "DEFAULT", "mode": "ticks 300 player rails",
                   "spawn-animals": "false", "spawn-monsters": "false"},
    # a thunderstorm (rain and thunder for 20000 ticks) around the player in seed 24: lightning bolts (D51)
    "worldthunder": {"level-seed": "24", "level-type": "DEFAULT", "mode": "ticks 18000 player thunder",
                     "spawn-animals": "false", "spawn-monsters": "false"},
    # random redstone circuits (D59): wire, repeaters, torches, lamps, levers, redstone blocks, timed changes
    "worldcircuits": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 300 circuits"},
    # furnaces smelting and burning with comparators and lamps (D61): recorded set-ups, 800 ticks
    "worldfurnaces": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 800 furnaces"},
    # hoppers moving items between chests, furnaces, dispensers, droppers, hoppers and item entities (D62)
    "worldhoppers": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 600 hoppers"},
    # dispensers and droppers firing, their own Randoms pinned (D63)
    "worlddispensers": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 500 dispensers", "boot": True},
    "worldbats": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 400 bats", "boot": True},
    "worldchickens": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 400 chickens", "boot": True},
    "worldanimals": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1100 animals", "boot": True},
    "worldzombies": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1100 zombies", "boot": True},
    "worldmonsters": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1100 monsters", "boot": True},
    "worldredstone": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 600 redstone", "boot": True},
    "worldspiders": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1100 spiders", "boot": True},
    "worldhazards": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1100 hazards", "boot": True},
    "worldsquids": {"level-seed": "42", "level-type": "DEFAULT", "mode": "ticks 1100 squids", "boot": True},
    # a player joins through an in-process connection and MinecraftServer.tick() runs 300 times: the packets the server
    # sends (id, length, hash) every tick (D85)
    "worldjoin": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 300 join", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    # the same player flies 3 blocks per tick east for 70 ticks (move packets handled by the connection), 400 ticks (D86)
    "worldfly": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 400 fly", "boot": True,
                 "spawn-animals": "false", "spawn-monsters": "false"},
    "worldflyw": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 400 flyw", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    "worldflyn": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 400 flyn", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    "worldflys": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 400 flys", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    # a second player joins at tick 40 and its connection is lost at tick 120; both streams recorded (D89)
    "worldtwo": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 200 two", "boot": True,
                 "spawn-animals": "false", "spawn-monsters": "false"},
    # the first player digs a block (and gives up on another) while the second one, joined at tick 40, watches (D90)
    "worlddig": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 160 dig", "boot": True,
                 "spawn-animals": "false", "spawn-monsters": "false"},
    # the same dig, then the client walks to the dropped item and picks it up (D91)
    "worldpickup": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 160 pickup", "boot": True,
                    "spawn-animals": "false", "spawn-monsters": "false"},
    # the same dig and pickup, then the dirt is placed back where the player first stood, an empty-hand click, an air click (D92)
    "worldplace": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 160 place", "boot": True,
                   "spawn-animals": "false", "spawn-monsters": "false"},
    # chat from the first player; the second floods and is kicked for spam (D93)
    "worldchat": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 100 chat", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    # sneak / sprint / hotbar / client settings / plugin message / keep-alive answer, watched by a second player (D94)
    "worldactions": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 100 actions", "boot": True,
                     "spawn-animals": "false", "spawn-monsters": "false"},
    # CraftingManager's sorted recipes and getResult for generated crafting grids (D97)
    "recipes": {"level-seed": "3", "level-type": "DEFAULT", "mode": "recipes"},
    # the inventory menu: crafting planks and a table (drag), shift-clicks, repair, hotbar swap, drops, close, rejection (D98)
    "worldmenu": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 100 menu", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    # digging with an iron shovel that breaks on its second use, then by hand (D99)
    "worldtools": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 120 tools", "boot": True,
                   "spawn-animals": "false", "spawn-monsters": "false"},
    # a crafting table: opened, a wooden pickaxe crafted in 3x3, closed, reopened, removed under the open menu (D100)
    "worldtable": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 100 table", "boot": True,
                   "spawn-animals": "false", "spawn-monsters": "false"},
    # a chest: opened, shift-clicks both ways, closed; made double, reopened, half removed under the open menu (D101)
    "worldchest": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 120 chest", "boot": True,
                   "spawn-animals": "false", "spawn-monsters": "false"},
    # the player dies (void damage between ticks 49 and 50: drops, message) and respawns at 70 (D102)
    "worlddeath": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 120 death", "boot": True,
                   "spawn-animals": "false", "spawn-monsters": "false"},
    # a filled chest broken with an iron axe: its contents scatter (the chest block's own Random, pinned) (D103)
    "worldbreakchest": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 120 breakchest", "boot": True,
                        "spawn-animals": "false", "spawn-monsters": "false"},
    # a hungry player eats bread; a second one is interrupted by a hotbar change (D104)
    "worldeat": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 120 eat", "boot": True,
                 "spawn-animals": "false", "spawn-monsters": "false"},
    # a furnace: opened, ore and coal put in, two ingots smelted and taken (experience orbs flying to the player) (D105)
    "worldfurnace": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 480 furnace", "boot": True,
                     "spawn-animals": "false", "spawn-monsters": "false"},
    # experience orbs fly to the player and are picked up (a level gained); one is out of reach (D106)
    "worldorbs": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 160 orbs", "boot": True,
                  "spawn-animals": "false", "spawn-monsters": "false"},
    # animals around a player: looking at it, following the wheat it holds (D107)
    "worldtempt": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 220 animals", "boot": True,
                   "spawn-animals": "true", "spawn-monsters": "false"},
    # natural spawning around a player: bats and squid every tick, animals at time 400 (D108)
    "worldspawning": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 220 spawning", "boot": True,
                      "spawn-animals": "true", "spawn-monsters": "false"},
    # a player punches and then kills animals with a sword: damage, knockback, fleeing, drops, experience (D109)
    "worldattack": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 200 attack", "boot": True,
                    "spawn-animals": "true", "spawn-monsters": "false"},
    # a player feeds two cows and two sheep: love, mating, babies with their age, following the parents (D110)
    "worldbreed": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 400 breed", "boot": True,
                   "spawn-animals": "true", "spawn-monsters": "false"},
    # a player shears two sheep, milks a cow twice and saddles a pig: wool with its velocity, wear, buckets (D112)
    "worldshear": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 200 shear", "boot": True,
                   "spawn-animals": "true", "spawn-monsters": "false"},
    # a player places signs (standing, wall, on a sign) and edits their text; another player's edits are refused (D113)
    "worldsigns": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 160 signs", "boot": True,
                   "spawn-animals": "true", "spawn-monsters": "false"},
    # entities of every ported kind, ticked 120 times, saved as NBT (D87)
    "worldentitynbt": {"level-seed": "42", "level-type": "DEFAULT", "mode": "entitynbt 120", "boot": True,
                       "spawn-animals": "true", "spawn-monsters": "true"},
    # Nether raw chunks (terrain, surfaces, caves) from a fresh NetherChunkGenerator (D65)
    "worldnether": {"level-seed": "42", "level-type": "DEFAULT", "mode": "nether"},
    # the Nether generated and populated by the server (chunks -10..10, World.random pinned): saved chunks (D67)
    "worldnetherpop": {"level-seed": "42", "level-type": "DEFAULT", "mode": "netherworld"},
    # the End: raw chunks and the server-generated, populated End (chunks -8..8, World.random pinned) (D68)
    "worldend": {"level-seed": "42", "level-type": "DEFAULT", "mode": "endworld"},
    # block shapes probed directly (ShapeProbe): rays and collision boxes against stairs, cake, walls, slabs, ...
    "worldshapes": {"level-seed": "42", "level-type": "DEFAULT", "mode": "shapes"},
    # single worldgen features placed on the live ServerWorld (FeatureProbe)
    "worldfeatures": {"level-seed": "42", "level-type": "DEFAULT", "mode": "features"},
}
# New suites live in files of their own (oracle/suites/<suite>.json, one object {"world<name>": {...}}) so parallel
# slices do not collide in this table; they are merged in here.
for _f in sorted((ORACLE / "suites").glob("*.json")):
    for _k, _v in json.loads(_f.read_text(encoding="utf-8")).items():
        if _k in WORLDS:
            raise SystemExit(f"suite {_k} of {_f.name} is already defined")
        WORLDS[_k] = _v
SERVER_PROPERTIES = {
    "online-mode": "false", "server-ip": "127.0.0.1", "server-port": "0", "snooper-enabled": "false",
    "enable-query": "false", "enable-rcon": "false", "generate-structures": "true",
}



def javac(opts, srcs):
    """javac with the source list in an @argfile: the probe sources overflow Windows' 32k command line (WinError 206)."""
    BUILD.mkdir(parents=True, exist_ok=True)
    argfile = BUILD / f"javac-srcs-{os.getpid()}.txt"
    argfile.write_text("\n".join('"' + Path(f).as_posix() + '"' for f in srcs), encoding="utf-8")
    try:
        subprocess.run([str(s.JDK8 / "bin" / "javac"), "-encoding", "UTF-8", "-nowarn", *opts, f"@{argfile}"], check=True)
    finally:
        argfile.unlink(missing_ok=True)

def log(msg):
    print(f"[oracle] {msg}", flush=True)


def nested_tiny():
    """feather (official, intermediary, named) with named class names rewritten to the nested form the nester gave
    the named jars (Outer__Inner -> Outer$Inner, anonymous Outer__12345 -> Outer$<index>)."""
    nests = {}
    for line in (s.REF / "jars" / "nests-named.nest").read_text().splitlines():
        if line.strip():
            cls, outer, _, _, inner, _ = line.split("\t")
            nests[cls] = (outer, inner)
    cache = {}

    def nested(n):
        if n not in cache:
            cache[n] = nested(nests[n][0]) + "$" + nests[n][1] if n in nests else n
        return cache[n]

    lines = s.feather_tiny().read_text(encoding="utf-8").split("\n")
    out = [lines[0]]
    for line in lines[1:]:
        p = line.split("\t")
        if p[0] == "c" and len(p) == 4:
            p[3] = nested(p[3])
        out.append("\t".join(p))
    NESTED_TINY.write_text("\n".join(out), encoding="utf-8")
    # every class of the named jars must be covered, or the probe remap would silently miss references
    with zipfile.ZipFile(NAMED) as z1, zipfile.ZipFile(SERVER_NAMED_JAR) as z2:
        named_classes = {n[:-6] for z in (z1, z2) for n in z.namelist() if n.endswith(".class")}
    mapped = {l.split("\t")[3] for l in out[1:] if l.startswith("c\t")}
    missing = sorted(c for c in named_classes if c.startswith("net/minecraft/") and c not in mapped)
    if missing:
        raise SystemExit(f"nested mappings miss {len(missing)} named classes, e.g. {missing[:5]}")
    return NESTED_TINY


def remap_to_official(classes_dir, named_cp, out_jar):
    """Jar the compiled probe classes and remap their references named -> official."""
    named_jar = out_jar.with_name(out_jar.stem + "-named.jar")
    with zipfile.ZipFile(named_jar, "w") as z:
        for f in classes_dir.rglob("*.class"):
            z.write(f, f.relative_to(classes_dir).as_posix())
    if out_jar.exists():
        out_jar.unlink()
    subprocess.run([str(s.JDK8 / "bin" / "java"), "-jar", str(s.TOOLS_BIN / s.TINY_REMAPPER[0]),
                    str(named_jar), str(out_jar), str(NESTED_TINY), "named", "official", *named_cp],
                   check=True, stdout=subprocess.DEVNULL)


def compile_probe():
    if not NAMED.exists():
        raise SystemExit(f"{NAMED} missing: run tools/scripts/setup_reference.py first")
    s.clear_dir(BUILD)
    classes = BUILD / "classes"
    classes.mkdir(parents=True, exist_ok=True)
    nested_tiny()
    libs = [str(p) for p in s.library_jars()]
    srcs = [str(p) for p in [*SRC.rglob("*.java"), *COMMON_SRC.rglob("*.java")]]
    javac(["-cp", os.pathsep.join([str(NAMED), *libs]), "-d", str(classes)], srcs)
    probe = BUILD / "probe-official.jar"
    remap_to_official(classes, [str(NAMED), *libs], probe)
    return os.pathsep.join([str(probe), str(s.GAME / "client.jar"), *libs])


def compile_server_probe():
    if not SERVER_NAMED.exists():
        raise SystemExit(f"{SERVER_NAMED} missing: run tools/scripts/setup_reference.py first")
    out = BUILD / "server"
    s.clear_dir(out)
    classes = out / "classes"
    classes.mkdir(parents=True, exist_ok=True)
    nested_tiny()
    # (the integrated probe needs the client jar: `compile_client_world_probe` compiles it, with the rest)
    srcs = [str(p) for p in [*SERVER_SRC.rglob("*.java"), *COMMON_SRC.rglob("*.java")] if p.name != "IntegratedProbe.java"]
    javac(["-cp", str(SERVER_NAMED), "-d", str(classes)], srcs)
    probe = out / "probe-official.jar"
    remap_to_official(classes, [str(SERVER_NAMED)], probe)
    return os.pathsep.join([str(probe), str(s.GAME / "server.jar")])


def compile_client_world_probe():
    """The server probe sources (oracle/java/server-src, ServerProbe's helpers and the integrated probe included) compiled against
    the CLIENT jar, for the suites with "client": true: `IntegratedServer` exists only there (the client jar holds every server
    class too, under the same names). Run with the client jar behind the probe's."""
    if not NAMED.exists():
        raise SystemExit(f"{NAMED} missing: run tools/scripts/setup_reference.py first")
    out = BUILD / "client-world"
    s.clear_dir(out)
    classes = out / "classes"
    classes.mkdir(parents=True, exist_ok=True)
    nested_tiny()
    libs = [str(p) for p in s.library_jars()]
    srcs = [str(p) for p in [*SERVER_SRC.rglob("*.java"), *COMMON_SRC.rglob("*.java")]]
    javac(["-cp", os.pathsep.join([str(NAMED), *libs]), "-d", str(classes)], srcs)
    probe = out / "probe-official.jar"
    remap_to_official(classes, [str(NAMED), *libs], probe)
    return os.pathsep.join([str(probe), str(s.GAME / "client.jar"), *libs])


BOOT_SRC = ORACLE / "java" / "boot"


_BOOT = []


def compile_boot():
    """The oracle's clean-room java.util.Random (entity Randoms seeded by construction order, D69), for -Xbootclasspath/p
    (compiled once per run: the parallel captures share it)."""
    out = BUILD / "boot"
    if _BOOT:
        return out
    s.clear_dir(out)
    out.mkdir(parents=True, exist_ok=True)
    srcs = [str(p) for p in BOOT_SRC.rglob("*.java")]
    javac(["-d", str(out)], srcs)
    _BOOT.append(out)
    return out


_BOOT_UUID = []


def compile_boot_uuid():
    """The oracle's clean-room java.util.UUID whose randomUUID() returns counter-based UUIDs (a leader zombie's modifier
    in packet 44), for -Xbootclasspath/p of the suites with "uuid" (compiled once per run)."""
    out = BUILD / "boot-uuid"
    if _BOOT_UUID:
        return out
    s.clear_dir(out)
    out.mkdir(parents=True, exist_ok=True)
    srcs = [str(p) for p in (ORACLE / "java" / "boot-uuid").rglob("*.java")]
    javac(["-d", str(out)], srcs)
    _BOOT_UUID.append(out)
    return out


def capture_world(cp, out_dir, suite):
    """Runs the server probe in a fresh directory; returns the golden file's sha256."""
    work = BUILD / "worlds" / f"{suite}-{out_dir.name}"
    s.clear_dir(work)
    work.mkdir(parents=True, exist_ok=True)
    props = {**SERVER_PROPERTIES, **{k: v for k, v in WORLDS[suite].items() if k not in ("mode", "boot", "heap", "uuid", "stream", "gzip", "test-ticks", "client", "main")}}
    (work / "server.properties").write_text("".join(f"{k}={v}" + chr(10) for k, v in props.items()), encoding="latin-1")
    out_dir.mkdir(parents=True, exist_ok=True)
    # "gzip": the golden is gzip-framed (<suite>.golden.gz; mc_golden reads either)
    golden = (out_dir / golden_name(suite)).resolve()
    mode = WORLDS[suite]["mode"].split() if "mode" in WORLDS[suite] else []
    # suites with "boot": the oracle's java.util.Random (entity Randoms in construction order, D69)
    boot = [f"-Xbootclasspath/p:{compile_boot()}"] if WORLDS[suite].get("boot") else []
    # suites with "uuid": also the oracle's java.util.UUID (counter-based randomUUID)
    if WORLDS[suite].get("uuid"):
        boot = [f"-Xbootclasspath/p:{compile_boot_uuid()}{os.pathsep}{compile_boot()}"]
    # "heap": a larger maximum heap for long suites (without "stream" the probe keeps every record until the end)
    heap = WORLDS[suite].get("heap", "2G")
    # "stream": the probe writes each record as it is made instead of keeping them all (same bytes); ("test-ticks" is for
    # the suite's test only: how many of the captured ticks the everyday run compares)
    stream = ["-Doracle.stream=1"] if WORLDS[suite].get("stream") else []
    subprocess.run([str(s.JDK8 / "bin" / "java"), f"-Xmx{heap}", *boot, *stream, f"-Doracle.mappings={NESTED_TINY}", "-cp", cp,
                    WORLDS[suite].get("main", "oracle.ServerProbe"), str(golden), *mode],
                   cwd=work, check=True, stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
    # a plain capture replaces an older copy compressed to save disk (tools/scripts/golden_gz.py)
    stale = golden.with_name(golden.name + ".gz")
    if not WORLDS[suite].get("gzip") and stale.exists():
        stale.unlink()
    return sha256_file(golden)


def golden_name(suite):
    return f"{suite}.golden.gz" if WORLDS[suite].get("gzip") else f"{suite}.golden"


def sha256_file(p):
    """The file's sha256, read in chunks (soak goldens are gigabytes)."""
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    return h.hexdigest()


def drop_matching_rerun(suite, first_hash, second_hash):
    """Deletes the suite's rerun golden (oracle/build/rerun) when both runs hashed the same; a mismatch keeps it."""
    if first_hash == second_hash:
        (BUILD / "rerun" / golden_name(suite)).unlink(missing_ok=True)


def capture(cp, out_dir, suites):
    out_dir.mkdir(parents=True, exist_ok=True)
    # Replace only the suites being captured (all of them when none are named).
    for p in [*out_dir.glob("*.golden"), *out_dir.glob("*.golden.gz")]:
        if not suites or p.name.split(".")[0] in suites:
            p.unlink()
    subprocess.run([str(s.JDK8 / "bin" / "java"), "-Xmx2G", f"-Doracle.mappings={NESTED_TINY}", "-cp", cp,
                    "oracle.Probe", str(out_dir), *suites],
                   check=True, stdout=subprocess.DEVNULL)
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(out_dir.glob("*.golden"))
            if not suites or p.stem in suites}


def main(argv):
    jobs = 6
    if "-j" in argv:
        i = argv.index("-j")
        jobs = int(argv[i + 1])
        argv = argv[:i] + argv[i + 2:]
    unknown = [a for a in argv if a not in WORLDS and not a.isidentifier()]
    if unknown:
        raise SystemExit(f"unknown arguments {unknown}")
    worlds = [a for a in argv if a in WORLDS]
    others = [a for a in argv if a not in WORLDS]
    first, second = {}, {}
    if others or not argv:
        cp = compile_probe()
        first.update(capture(cp, GOLDEN, others))
        second.update(capture(cp, BUILD / "rerun", others))
    if worlds or not argv:
        todo = worlds or list(WORLDS)
        # suites with "client": true run against the client jar (integrated server), the others against the server jar
        scp = compile_server_probe() if any(not WORLDS[w].get("client") for w in todo) else None
        ccp = compile_client_world_probe() if any(WORLDS[w].get("client") for w in todo) else None
        if any(WORLDS[w].get("boot") for w in todo):
            compile_boot()
        if any(WORLDS[w].get("uuid") for w in todo):
            compile_boot_uuid()
        # each suite and its rerun are independent processes (own directories, ephemeral loopback ports)
        with concurrent.futures.ThreadPoolExecutor(jobs) as ex:
            futs = {(w, which): ex.submit(capture_world, ccp if WORLDS[w].get("client") else scp, GOLDEN if which == 0 else BUILD / "rerun", w)
                    for w in todo for which in (0, 1)}
            # a suite whose two runs have both finished is compared right away: the rerun copy (as big as the golden,
            # gigabytes for the soak) is deleted when the hashes match and kept when they differ (D1: disk guard)
            by_future = {f: k for k, f in futs.items()}
            finished = set()
            for f in concurrent.futures.as_completed(list(futs.values())):
                w = by_future[f][0]
                finished.add(by_future[f])
                if (w, 0) in finished and (w, 1) in finished:
                    drop_matching_rerun(w, futs[(w, 0)].result(), futs[(w, 1)].result())
        for (w, which), f in futs.items():
            (first if which == 0 else second)[golden_name(w)] = f.result()
        # A few suites differ between two runs now and then (S15: worldnight, 3 of 24 runs under 12 JVMs on 20 cores; the divergence starts
        # at tick ~5505 with the identity hashes of the ticking chunks going to other positions - a thread of the original racing the
        # probe for System.identityHashCode). The machine-independent outcome is the common one (the GCP and Oracle VMs agree on it), so
        # a suite whose two runs differ is captured again, up to 3 times, before the capture is called non-deterministic.
        for attempt in range(1, 4):
            again = [w for w in todo if first[golden_name(w)] != second.get(golden_name(w))]
            if not again:
                break
            log(f"{again}: the two runs differ; capturing them again ({attempt}/3)")
            with concurrent.futures.ThreadPoolExecutor(jobs) as ex:
                futs = {(w, which): ex.submit(capture_world, ccp if WORLDS[w].get("client") else scp, GOLDEN if which == 0 else BUILD / "rerun", w)
                        for w in again for which in (0, 1)}
                for (w, which), f in futs.items():
                    (first if which == 0 else second)[golden_name(w)] = f.result()
            for w in again:
                drop_matching_rerun(w, first[golden_name(w)], second[golden_name(w)])
    bad = [n for n in first if first[n] != second.get(n)]
    if bad:
        raise SystemExit(f"NON-DETERMINISTIC golden output: {bad}")
    manifest = GOLDEN / "MANIFEST.sha256"
    every = {p.name: sha256_file(p) for p in sorted([*GOLDEN.glob("*.golden"), *GOLDEN.glob("*.golden.gz")])}
    manifest.write_text("".join(f"{h}  {n}\n" for n, h in every.items()))
    for n, h in first.items():
        log(f"{n}: {(GOLDEN / n).stat().st_size:>10} bytes  sha256 {h[:16]}...  deterministic")


if __name__ == "__main__":
    main(sys.argv[1:])
