"""Static NBT tag audit: tag names + types the decompiled 1.6.4 classes write/read vs. the tags the Rust writers use.

python -I tools/scripts/nbt_audit.py java   -> per class: method, written tags (name:type), read tags
python -I tools/scripts/nbt_audit.py rust   -> tag literals per Rust source (put("X", Nbt::T..), put_bool, get_*)
python -I tools/scripts/nbt_audit.py diff   -> Java written tags that never occur as a written literal in the Rust sources of that area
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REF = ROOT / "reference/src/client/net/minecraft"

W_CALLS = {"putInt": "int", "putBoolean": "bool", "putShort": "short", "putByte": "byte", "putString": "string",
           "putLong": "long", "putFloat": "float", "putDouble": "double", "putByteArray": "bytes", "putIntArray": "ints",
           "putCompound": "compound"}
R_CALLS = {"getInt": "int", "getBoolean": "bool", "getShort": "short", "getByte": "byte", "getString": "string",
           "getLong": "long", "getFloat": "float", "getDouble": "double", "getByteArray": "bytes", "getIntArray": "ints",
           "getCompound": "compound", "getList": "list"}

METHOD_RE = re.compile(r"^\s*(?:public|protected|private)?\s*(?:static\s+)?(?:final\s+)?[\w<>\[\]]+\s+(\w+)\s*\(([^)]*)\)\s*(?:throws [\w, .]+)?\s*\{", re.M)


def body(src, start):
    depth = 0
    i = start
    while i < len(src):
        c = src[i]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return src[start:i + 1]
        i += 1
    return src[start:]


def put_type(arg):
    arg = arg.strip()
    m = re.match(r"new Nbt(\w+)", arg)
    if m:
        return m.group(1).lower()
    if "toNbtList" in arg or "NbtList" in arg or re.search(r"\blist\b|Items|var\d+\b", arg):
        return "tag"
    return "tag"


def java_tags():
    out = {}
    for f in sorted(REF.rglob("*.java")):
        src = f.read_text(encoding="utf-8", errors="replace")
        for m in METHOD_RE.finditer(src):
            params = m.group(2)
            if "NbtCompound" not in params and "NbtList" not in params:
                continue
            b = body(src, m.end() - 1)
            w, r = {}, {}
            for call, ty in W_CALLS.items():
                for t in re.findall(r"\.%s\(\s*\"([^\"]+)\"" % call, b):
                    w[t] = ty
            for t, rest in re.findall(r"\.put\(\s*\"([^\"]+)\"\s*,\s*([^;]*)", b):
                w.setdefault(t, put_type(rest))
            for call, ty in R_CALLS.items():
                for t in re.findall(r"\.%s\(\s*\"([^\"]+)\"" % call, b):
                    r[t] = ty
            for t in re.findall(r"\.contains\(\s*\"([^\"]+)\"", b):
                r.setdefault(t, "contains")
            if w or r:
                key = f.relative_to(REF).as_posix()[:-5]
                out.setdefault(key, {})[m.group(1)] = (w, r)
    return out


RUST_PUT = re.compile(r"\bput\(\s*(?:\"([^\"]+)\"|\w+)\s*(?:\.into\(\))?\s*,\s*Nbt::(\w+)")
RUST_PUT_BOOL = re.compile(r"put_bool\(\s*&mut \w+\s*,\s*\"([^\"]+)\"")
RUST_LIT = re.compile(r"\"([A-Za-z][A-Za-z0-9_]*)\"")


def rust_written(path):
    src = path.read_text(encoding="utf-8", errors="replace")
    w = {}
    for t, ty in RUST_PUT.findall(src):
        if t:
            w.setdefault(t, set()).add(ty.lower())
    for t in RUST_PUT_BOOL.findall(src):
        w.setdefault(t, set()).add("bool")
    return w


def rust_all(paths):
    w = {}
    lits = set()
    for p in paths:
        for t, tys in rust_written(p).items():
            w.setdefault(t, set()).update(tys)
        lits.update(RUST_LIT.findall(p.read_text(encoding="utf-8", errors="replace")))
    return w, lits


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "java"
    if mode == "java":
        for cls, ms in java_tags().items():
            for m, (w, r) in ms.items():
                print(f"{cls}.{m}: W[{' '.join(f'{k}:{v}' for k, v in sorted(w.items()))}] R[{' '.join(f'{k}:{v}' for k, v in sorted(r.items()))}]")
    elif mode == "rust":
        paths = [p for p in (ROOT / "crates").rglob("*.rs") if "tests" not in p.parts]
        for p in paths:
            w = rust_written(p)
            if w:
                print(p.relative_to(ROOT).as_posix(), " ".join(f"{k}:{'|'.join(sorted(v))}" for k, v in sorted(w.items())))
    elif mode == "diff":
        paths = [p for p in (ROOT / "crates").rglob("*.rs") if "tests" not in p.parts]
        w, lits = rust_all(paths)
        for cls, ms in java_tags().items():
            for m, (jw, _) in ms.items():
                for t, ty in sorted(jw.items()):
                    rt = w.get(t)
                    if rt is None:
                        print(f"MISSING-WRITE {cls}.{m} {t}:{ty}" + ("" if t in lits else "  (literal absent in Rust)"))
                    elif ty not in rt and ty not in ("tag", "bool", "list") and not (ty == "bool" and "byte" in rt):
                        print(f"TYPE {cls}.{m} {t}: java {ty} rust {sorted(rt)}")


if __name__ == "__main__":
    main()
