"""GUI-AUDIT: the saves of a menu scene (screens.py, the `saves=` key): level.dat-only worlds for the world list, written from scratch
(no Mojang data) so that both clients list the same entries.

    saves=<folder>|<LevelName>|<LastPlayed ms>|<GameType>|<hardcore 0/1>|<cheats 0/1>|<version>;...

`version` is 19133 (Anvil, the default) or 19132 (McRegion: the list says "Converting"). The files are the same for the original client
and the port (screens.py copies the dir into each game dir).
"""
import gzip
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_world as bw  # noqa: E402


def build_servers(game_dir, spec):
    """`servers=<name>|<ip>[|<hideAddress 0/1>];...`: servers.dat (uncompressed NBT, `ServerList.save`)."""
    items = []
    for entry in spec.split(";"):
        entry = entry.strip()
        if not entry:
            continue
        f = entry.split("|")
        items.append({"name": bw.s(f[0]), "ip": bw.s(f[1]), "hideAddress": bw.b_(int(f[2]) if len(f) > 2 else 0)})
    root = {"servers": (bw.LIST, (bw.COMPOUND, items))}
    (Path(game_dir) / "servers.dat").write_bytes(bw.nbt_bytes("", root))


def build(game_dir, spec):
    for entry in spec.split(";"):
        entry = entry.strip()
        if not entry:
            continue
        f = entry.split("|")
        folder, name, last, game_type, hardcore, cheats = f[0], f[1], int(f[2]), int(f[3]), int(f[4]), int(f[5])
        version = int(f[6]) if len(f) > 6 else 19133
        dest = Path(game_dir) / "saves" / folder
        dest.mkdir(parents=True, exist_ok=True)
        data = bw.comp(
            RandomSeed=bw.lo(1234), generatorName=bw.s("default"), generatorVersion=bw.i(1), generatorOptions=bw.s(""), MapFeatures=bw.b_(1),
            version=bw.i(version), initialized=bw.b_(1), LevelName=bw.s(name), SpawnX=bw.i(0), SpawnY=bw.i(64), SpawnZ=bw.i(0),
            Time=bw.lo(0), DayTime=bw.lo(0), LastPlayed=bw.lo(last), SizeOnDisk=bw.lo(0), GameType=bw.i(game_type),
            hardcore=bw.b_(hardcore), allowCommands=bw.b_(cheats), raining=bw.b_(0), rainTime=bw.i(1000000),
            thundering=bw.b_(0), thunderTime=bw.i(1000000),
        )
        (dest / "level.dat").write_bytes(gzip.compress(bw.nbt_bytes("", {"Data": data}), mtime=0))
