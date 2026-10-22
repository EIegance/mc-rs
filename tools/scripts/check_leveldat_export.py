"""level.dat differential: a world's level.dat is loaded and saved again by the ORIGINAL 1.6.4 server and by mc_serve; the two files
must have the same tags with the same values (except what the clock and the ticks move: LastPlayed, Time, DayTime, weather).

The level.dat is first patched with what a fresh world does not have: SizeOnDisk, generatorOptions, generatorVersion 0, another
LevelName, a `Player` compound and a tag nobody knows. The original keeps SizeOnDisk and generatorOptions, reads "default"
with generatorVersion 0 as the 1.1 generator ("default_1_1"), sets the level's name, and drops the last two (a dedicated server saves with no single-player data); mc_serve has to do the same.

Run: cargo build --release -p mc-server && python -I tools/scripts/check_leveldat_export.py
Needs vendor-private/1.6.4/server.jar and tools/jdk/zulu8. Works in a gitignored run/ folder.
"""
import gzip
import shutil
import struct
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
from check_world_export import free_ports, stop_after  # noqa: E402

CLOCK = {"LastPlayed", "Time", "DayTime", "rainTime", "raining", "thunderTime", "thundering"}


def read_typed(b, i, t):
    """(type, value): compounds are dicts name -> (type, value), lists are (element type, [values])."""
    fixed = {1: ">b", 2: ">h", 3: ">i", 4: ">q", 5: ">f", 6: ">d"}
    if t in fixed:
        n = struct.calcsize(fixed[t])
        return struct.unpack(fixed[t], b[i:i + n])[0], i + n
    if t == 7:
        n = struct.unpack(">i", b[i:i + 4])[0]
        return bytes(b[i + 4:i + 4 + n]), i + 4 + n
    if t == 8:
        n = struct.unpack(">H", b[i:i + 2])[0]
        return b[i + 2:i + 2 + n].decode("utf8"), i + 2 + n
    if t == 9:
        et = b[i]
        n = struct.unpack(">i", b[i + 1:i + 5])[0]
        i += 5
        out = []
        for _ in range(n):
            v, i = read_typed(b, i, et)
            out.append(v)
        return (et, out), i
    if t == 10:
        d = {}
        while True:
            tt = b[i]
            i += 1
            if tt == 0:
                return d, i
            n = struct.unpack(">H", b[i:i + 2])[0]
            k = b[i + 2:i + 2 + n].decode("utf8")
            i += 2 + n
            v, i = read_typed(b, i, tt)
            d[k] = (tt, v)
    if t == 11:
        n = struct.unpack(">i", b[i:i + 4])[0]
        return list(struct.unpack(">%di" % n, b[i + 4:i + 4 + 4 * n])), i + 4 + 4 * n
    raise ValueError(t)


def write_typed(t, v):
    fixed = {1: ">b", 2: ">h", 3: ">i", 4: ">q", 5: ">f", 6: ">d"}
    if t in fixed:
        return struct.pack(fixed[t], v)
    if t == 8:
        raw = v.encode("utf8")
        return struct.pack(">H", len(raw)) + raw
    if t == 9:
        et, items = v
        return bytes([et]) + struct.pack(">i", len(items)) + b"".join(write_typed(et, x) for x in items)
    if t == 10:
        out = b""
        for k, (tt, vv) in v.items():
            raw = k.encode("utf8")
            out += bytes([tt]) + struct.pack(">H", len(raw)) + raw + write_typed(tt, vv)
        return out + b"\0"
    raise ValueError(t)


def load(path):
    raw = gzip.decompress(Path(path).read_bytes())
    n = struct.unpack(">H", raw[1:3])[0]
    root, _ = read_typed(raw, 3 + n, 10)
    return root


def save(path, root):
    raw = bytes([10]) + struct.pack(">H", 0) + write_typed(10, root)
    Path(path).write_bytes(gzip.compress(raw))


def main():
    work = ROOT / "run" / "leveldat-check"
    shutil.rmtree(work, ignore_errors=True)
    (work / "seed").mkdir(parents=True)
    exe = ROOT / "target" / "release" / "mc_serve.exe"
    # a world to start from
    seed_port, orig_port, ours_port = free_ports(3)
    out = stop_after([str(exe), "--world", str(work / "seed" / "world"), "--files", str(work / "seed"), "--seed", "3", "--port", str(seed_port)], "Done.")
    assert "Stopping the server" in out, out
    root = load(work / "seed" / "world" / "level.dat")
    data = root["Data"][1]
    data["SizeOnDisk"] = (4, 987654321)
    data["generatorOptions"] = (8, "3;minecraft:bedrock")
    data["generatorVersion"] = (3, 0)  # "default" with version 0 is the 1.1 generator: both write "default_1_1"
    data["LevelName"] = (8, "Old Name")
    data["LastPlayed"] = (4, 1600000000000)
    data["Player"] = (10, {"Dimension": (3, 0), "Health": (2, 20)})
    data["ModData"] = (8, "from a mod")
    for name in ("ours", "orig"):
        shutil.copytree(work / "seed" / "world", work / name / "world")
        save(work / name / "world" / "level.dat", root)
    (work / "orig" / "server.properties").write_text(f"online-mode=false\nserver-port={orig_port}\nlevel-name=world\n")
    (work / "ours" / "server.properties").write_text(f"server-port={ours_port}\n")
    java = ROOT / "tools" / "jdk" / "zulu8" / "bin" / "java.exe"
    jar = ROOT / "vendor-private" / "1.6.4" / "server.jar"
    stop_after([str(java), "-Xmx1G", "-cp", str(jar), "net.minecraft.server.MinecraftServer", "nogui"], "Done (", cwd=work / "orig")
    before = int(time.time() * 1000)
    out = stop_after([str(exe), "--world", str(work / "ours" / "world"), "--files", str(work / "ours")], "Done.")
    assert "Stopping the server" in out, out
    ours = load(work / "ours" / "world" / "level.dat")["Data"][1]
    orig = load(work / "orig" / "world" / "level.dat")["Data"][1]
    ok = True
    for k in sorted(set(ours) | set(orig)):
        a, b = ours.get(k), orig.get(k)
        if k in CLOCK:
            if a is None or b is None or a[0] != b[0]:
                print(f"{k}: ours {a} original {b}")
                ok = False
            continue
        if a != b:
            print(f"{k}: ours {a} original {b}")
            ok = False
    last = ours["LastPlayed"][1]
    if not before - 60_000 <= last <= int(time.time() * 1000) + 1000:
        print(f"LastPlayed {last} is not the clock")
        ok = False
    for kept, want in (("SizeOnDisk", 987654321), ("version", 19133)):
        if orig[kept][1] != want or ours[kept][1] != want:
            print(f"{kept} was not kept: ours {ours[kept]} original {orig[kept]}")
            ok = False
    if ours["generatorName"][1] != "default_1_1" or ours["generatorVersion"][1] != 0:
        print(f"the generator: ours {ours['generatorName']} {ours['generatorVersion']}")
        ok = False
    for dropped in ("Player", "ModData"):
        if dropped in ours or dropped in orig:
            print(f"{dropped} survived: ours {dropped in ours} original {dropped in orig}")
            ok = False
    print("OK: mc_serve re-saves level.dat as the original does" if ok else "FAILED")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
