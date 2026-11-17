"""server.properties differential: the ORIGINAL 1.6.4 server and mc_serve start on the same server.properties and a new world, then stop.

For each case the two must agree on
- the world's seed (`level-seed`: empty / 0 -> random, a number, else String.hashCode()) - the cases with a fixed seed;
- the values the files end up with (a missing key written with its default, difficulty and max-build-height clamped, a bad number
  replaced), for every key both servers read by then (the original reads spawn-protection and a few more only when a player
  does something, mc_serve reads them at start);
- the order of the lines of the keys both have (`Properties.store` lists a `Hashtable`'s buckets).
It also checks that `whitelist on` writes `white-list=true` to mc_serve's file, and `whitelist off` writes false.

Run: cargo build --release -p mc-server && python -I tools/scripts/check_properties_export.py
Needs vendor-private/1.6.4/server.jar and tools/jdk/zulu8. Works in a gitignored run/ folder.
"""
import gzip
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
from check_world_export import free_ports, stop_after  # noqa: E402

def java_hash(s):
    """String.hashCode() of an ASCII string."""
    h = 0
    for c in s:
        h = (h * 31 + ord(c)) & 0xFFFFFFFF
    return h - (1 << 32) if h >= 1 << 31 else h


# (name, lines of the server.properties both start on; the seed to expect, or None for a random one)
CASES = [
    ("empty-seed", "level-seed=\n", None),
    ("zero-seed", "level-seed=0\n", None),
    ("number", "level-seed=-1234567890123\ndifficulty=9\nmax-build-height=250\nmax-players=abc\n", -1234567890123),
    ("word", "level-seed=glacier\nmotd=Hello World\npvp=TRUE\nview-distance=6\n", 108181935),
    ("too-big", "level-seed=9223372036854775808\ndifficulty=-4\nspawn-monsters=false\n", java_hash("9223372036854775808")),
    ("spaces", "level-seed= 5\nlevel-type=LargeBiomes\ngenerator-settings=abc\n", 5),  # (Properties.load skips the white space)
]


def level_data(path):
    raw = gzip.decompress(Path(path).read_bytes())
    sys.path.insert(0, str(ROOT / "tools" / "scripts"))
    from check_leveldat_export import read_typed  # noqa: E402
    n = struct.unpack(">H", raw[1:3])[0]
    root, _ = read_typed(raw, 3 + n, 10)
    return {k: v[1] for k, v in root["Data"][1].items()}


def parse(path):
    lines = [l for l in Path(path).read_text(encoding="latin-1").splitlines() if l and not l.startswith("#")]
    return [tuple(l.split("=", 1)) for l in lines]


def main():
    work = ROOT / "run" / "properties-check"
    shutil.rmtree(work, ignore_errors=True)
    exe = ROOT / "target" / "release" / "mc_serve.exe"
    java = ROOT / "tools" / "jdk" / "zulu8" / "bin" / "java.exe"
    jar = ROOT / "vendor-private" / "1.6.4" / "server.jar"
    ok = True
    for i, (name, body, want_seed) in enumerate(CASES):
        ports = dict(zip(("orig", "ours"), free_ports(2)))
        base = "online-mode=false\nlevel-name=world\n"
        for side in ("orig", "ours"):
            (work / side).mkdir(parents=True)
            (work / side / "server.properties").write_text(base + f"server-port={ports[side]}\n" + body, encoding="latin-1")
        stop_after([str(java), "-Xmx1G", "-cp", str(jar), "net.minecraft.server.MinecraftServer", "nogui"], "Done (", cwd=work / "orig", extra_wait=1.0)
        out = stop_after([str(exe), "--files", str(work / "ours"), "--world", str(work / "ours" / "world")], "Done.", extra_wait=1.0)
        assert "Stopping the server" in out, out
        o, u = level_data(work / "orig" / "world" / "level.dat"), level_data(work / "ours" / "world" / "level.dat")
        problems = []
        if want_seed is not None and (o["RandomSeed"], u["RandomSeed"]) != (want_seed, want_seed):
            problems.append(f"seed: original {o['RandomSeed']} ours {u['RandomSeed']} want {want_seed}")
        for k in ("GameType", "MapFeatures", "generatorName", "generatorVersion", "generatorOptions", "hardcore", "allowCommands", "LevelName", "version", "SizeOnDisk", "initialized"):
            if o[k] != u[k]:
                problems.append(f"level.dat {k}: original {o[k]!r} ours {u[k]!r}")
        po, pu = parse(work / "orig" / "server.properties"), parse(work / "ours" / "server.properties")
        do, du = dict(po), dict(pu)
        for k in sorted(set(do) & set(du)):
            if k in ("server-port",):
                continue
            if do[k] != du[k]:
                problems.append(f"property {k}: original {do[k]!r} ours {du[k]!r}")
        common = [k for k, _ in po if k in du]
        if common != [k for k, _ in pu if k in do]:
            problems.append(f"order of the common keys:\n  original {common}\n  ours     {[k for k, _ in pu if k in do]}")
        print(f"{name}: " + ("identical" if not problems else "DIFFERENT"), f"(keys: original {len(do)}, ours {len(du)}; only in the original: {sorted(set(do) - set(du))})")
        for p in problems:
            print("   ", p)
        ok = ok and not problems
        shutil.rmtree(work / "orig")
        shutil.rmtree(work / "ours")
    # whitelist on / off are written to the file
    (work / "wl").mkdir(parents=True)
    (work / "wl" / "server.properties").write_text(f"server-port={free_ports(1)[0]}\n")
    p = bgproc.popen_game([str(exe), "--files", str(work / "wl"), "--world", str(work / "wl" / "world"), "--seed", "3"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    seen = []
    sent = 0
    for line in p.stdout:
        seen.append(line)
        if "Done." in line:
            p.stdin.write("whitelist on\n")
            p.stdin.flush()
            time.sleep(0.5)
            on = dict(parse(work / "wl" / "server.properties")).get("white-list")
            p.stdin.write("whitelist off\n")
            p.stdin.flush()
            time.sleep(0.5)
            off = dict(parse(work / "wl" / "server.properties")).get("white-list")
            p.stdin.write("stop\n")
            p.stdin.flush()
            sent = 1
    p.wait(timeout=120)
    if not sent or on != "true" or off != "false":
        print(f"whitelist: FAILED (after on: {on!r}, after off: {off!r})")
        ok = False
    else:
        print("whitelist: on -> white-list=true, off -> white-list=false in server.properties")
    print("OK: server.properties and the seed are read as the original reads them" if ok else "FAILED")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
