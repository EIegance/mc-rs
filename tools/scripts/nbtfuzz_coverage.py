"""Which tags the decompiled writers write (nbt_audit: writeNbt / writeCustomNbt of the class chain) that no output of the nbtfuzz golden
holds, per entity key / block entity id: the tags the fuzz never exercised. Runs where the golden is (the Oracle VM):

python3 tools/scripts/nbtfuzz_coverage.py --dump <golden>  > dump.txt      (on the VM)
python -I tools/scripts/nbtfuzz_coverage.py dump.txt                      (where the decompiled sources are)
"""
import os
import re
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))


def read_nbt(b):
    pos = 0

    def u8():
        nonlocal pos
        v = b[pos]
        pos += 1
        return v

    def take(n):
        nonlocal pos
        v = b[pos:pos + n]
        pos += n
        return v

    def string():
        n = struct.unpack(">H", take(2))[0]
        return take(n).decode("utf-8", errors="replace")

    def payload(t):
        if t == 1:
            return take(1)
        if t == 2:
            return take(2)
        if t == 3 or t == 5:
            return take(4)
        if t == 4 or t == 6:
            return take(8)
        if t == 7:
            return take(struct.unpack(">i", take(4))[0])
        if t == 8:
            return string()
        if t == 9:
            et = u8()
            n = struct.unpack(">i", take(4))[0]
            return [payload(et) for _ in range(n)] if et else []
        if t == 10:
            d = {}
            while True:
                tt = u8()
                if tt == 0:
                    return d
                k = string()
                d[k] = payload(tt)
        if t == 11:
            return take(4 * struct.unpack(">i", take(4))[0])
        raise ValueError(t)

    t = u8()
    string()
    return payload(t)


def keys_of(v, out):
    if isinstance(v, dict):
        for k, x in v.items():
            out.add(k)
            keys_of(x, out)
    elif isinstance(v, list):
        for x in v:
            keys_of(x, out)


def written_tags(A, T, cls, files, cache):
    out = set()
    cur = cls
    while cur and cur in files:
        f = files[cur]
        src = f.read_text(encoding="utf-8", errors="replace")
        key = f.relative_to(A.REF).as_posix()[:-5]
        for m, (w, _r) in cache.get(key, {}).items():
            if m in ("writeCustomNbt", "writeNbt", "writeNbtWithoutId"):
                out.update(w)
        cur = T.parent(src)
    return out


def dump(golden):
    """cat key<TAB>tags: every tag name in any output of the golden (run where the golden is)."""
    seen = {}
    for line in open(golden, errors="replace"):
        if not line.startswith("rt "):
            continue
        p = line.split(" ")
        cat, key, status = p[1], p[2], p[5]
        if status != "ok" or cat not in ("entity", "tile"):
            continue
        try:
            keys_of(read_nbt(bytes.fromhex(p[6].strip()[2:])), seen.setdefault((cat, key), set()))
        except (IndexError, ValueError, struct.error):
            pass  # (a record this small reader cannot follow: skipped)
    for (cat, key), keys in sorted(seen.items()):
        print(f"{cat} {key}\t{' '.join(sorted(keys))}")


def compare(dump_file):
    import nbt_audit as A
    import nbtfuzz_table as T
    files = T.class_files()
    cache = A.java_tags()
    ent_src = (A.REF / "entity/Entities.java").read_text(encoding="utf-8")
    ents = {k: c for c, k, _ in re.findall(r"register(?:WithSpawnEgg)?\((\w+)\.class,\s*\"(\w+)\",\s*(\d+)", ent_src)}
    be_src = (A.REF / "block/entity/BlockEntity.java").read_text(encoding="utf-8")
    bes = {k: c.split(".")[-1] for c, k in re.findall(r"register\(([\w.]+)\.class,\s*\"(\w+)\"\)", be_src)}
    holes = 0
    for line in open(dump_file, encoding="utf-8"):
        head, _, tags = line.rstrip("\n").partition("\t")
        cat, key = head.split(" ")
        keys = set(tags.split(" "))
        cls = (ents if cat == "entity" else bes).get(key)
        if not cls:
            continue
        miss = sorted(t for t in written_tags(A, T, cls, files, cache) if t not in keys)
        if miss:
            holes += 1
            print(f"{cat} {key}: written by the class, in no output: {' '.join(miss)}")
    print(f"{holes} kinds with tags the fuzz never saw written")


if __name__ == "__main__":
    if sys.argv[1] == "--dump":
        dump(sys.argv[2])
    else:
        compare(sys.argv[1])
