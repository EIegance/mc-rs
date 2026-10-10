"""Per-variable byte/short vs int decision for methods whose narrowing count differs from the original.

Usage: solve_narrow.py <side>
Reads reference/verify/<side>-recompiled.txt for methods with +/- I2B/I2S/I2C, then for each method tries
narrow/int for every local whose *pristine* declaration was byte/short, compiling only that source file,
and keeps the assignment whose per-method narrowing counts (I2B, I2S, I2C separately) equal the original's.
"""
import itertools
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import setup_reference as s  # noqa: E402

side = sys.argv[1]
REF = s.REF
src, pristine = REF / "src" / side, REF / "src-pristine" / side
classes = REF / "build" / side / "classes"
named = REF / "jars" / f"{side}-named.jar"
JAVAC = str(s.JDK8 / "bin" / "javac.exe")
JAVAP = str(s.JDK8 / "bin" / "javap.exe")
TMP = s.ROOT / "run" / "narrow_tmp"
CP = os.pathsep.join([str(classes), *map(str, s.library_jars())])

flagged = set()
for line in open(REF / "verify" / f"{side}-recompiled.txt", encoding="utf-8"):
    if line.startswith("FLOW "):
        break
    if line.startswith("OPS "):
        cur = line.split()[1]
    elif re.match(r"^  [-+] I2[BSC]$", line):
        flagged.add(cur)


def narrow_counts(javap_text, name, desc):
    """(I2B, I2S, I2C) counts for one method in `javap -c -p -s` output."""
    blocks = re.split(r"\n(?=  \S)", javap_text)
    for b in blocks:
        m = re.search(r"descriptor: (\S+)", b)
        head = b.strip().split("\n")[0]
        if m and m.group(1) == desc and re.search(rf"[ .]{re.escape(name)}\(", head):
            return tuple(len(re.findall(rf"\b{op}\b", b)) for op in ("i2b", "i2s", "i2c"))
    return None


def javap(cp, cls):
    return subprocess.run([JAVAP, "-c", "-p", "-s", "-cp", cp, cls.replace("/", ".")],
                          capture_output=True, text=True).stdout


DECL = re.compile(r"^(\s+(?:for \()?)(byte|short|int) (var\d+)( = |;)")


def method_range(lines, name, desc, cls_simple):
    """Line range [start, end) of the method body in the source (best effort, by name and arg count)."""
    nargs = len(re.findall(r"\[*(?:L[^;]+;|[ZBCSIJFD])", desc[1:desc.index(")")]))
    target = cls_simple if name == "<init>" else name
    for i, l in enumerate(lines):
        if re.match(rf"^\s+(?:public |protected |private |static |final |synchronized )*(?:[\w.<>\[\], ?]+ )?{re.escape(target)}\(", l):
            sig = l
            j = i
            while "{" not in sig and j + 1 < len(lines):
                j += 1
                sig += lines[j]
            args = sig[sig.index("(") + 1: sig.rindex(")")].strip()
            if (0 if not args else args.count(",") + 1 - args.count("<") * 0) != nargs and args.count("<") == 0:
                continue
            indent = len(l) - len(l.lstrip())
            for k in range(j + 1, len(lines)):
                if lines[k].startswith(" " * indent + "}") and len(lines[k]) - len(lines[k].lstrip()) == indent:
                    return i, k + 1
    return None


report = []
for mid in sorted(flagged):
    owner, rest = mid.split(".", 1) if "(" not in mid.split(".")[0] else (None, None)
    owner = mid[:mid.index("(")].rsplit(".", 1)[0]
    name = mid[:mid.index("(")].rsplit(".", 1)[1]
    desc = mid[mid.index("("):]
    top = owner.split("$")[0]
    simple = owner.rsplit("/", 1)[1].split("$")[-1]
    path = src / (top + ".java")
    ppath = pristine / (top + ".java")
    lines = path.read_bytes().decode("utf-8").split("\n")
    plines = ppath.read_bytes().decode("utf-8").split("\n")
    rng, prng = method_range(lines, name, desc, simple), method_range(plines, name, desc, simple)
    if not rng or not prng:
        report.append(f"SKIP {mid}: method not found in source")
        continue
    cur = [(i, DECL.match(lines[i])) for i in range(*rng) if DECL.match(lines[i])]
    pri = [DECL.match(plines[i]) for i in range(*prng) if DECL.match(plines[i])]
    pri_types = {}
    for m in pri:
        pri_types.setdefault(m.group(3), set()).add(m.group(2))
    cands = [(i, m) for i, m in cur if pri_types.get(m.group(3), set()) & {"byte", "short"}]
    want = narrow_counts(javap(str(named), owner), name, desc)
    if want is None or not cands:
        report.append(f"SKIP {mid}: original counts {want}, {len(cands)} candidates")
        continue

    def build(narrow_set):
        new = list(lines)
        for i, m in cands:
            t = sorted(pri_types[m.group(3)] & {"byte", "short"})[0] if i in narrow_set else "int"
            new[i] = DECL.sub(rf"\g<1>{t} \3\4", new[i], count=1)
        if TMP.exists():
            shutil.rmtree(TMP)
        TMP.mkdir(parents=True)
        f = TMP / "src" / (top + ".java")
        f.parent.mkdir(parents=True)
        (TMP / "out").mkdir()
        f.write_bytes("\n".join(new).encode("utf-8"))
        r = subprocess.run([JAVAC, "-source", "1.7", "-target", "1.7", "-encoding", "UTF-8", "-nowarn",
                            "-Xlint:-options", "-proc:none", "-cp", CP, "-d", str(TMP / "out"), str(f)],
                           capture_output=True, text=True)
        if r.returncode != 0:
            return None, new
        return narrow_counts(javap(str(TMP / "out") + os.pathsep + CP, owner), name, desc), new

    idx = [i for i, _ in cands]
    found = None
    if len(idx) <= 10:
        subsets = itertools.chain.from_iterable(itertools.combinations(idx, k) for k in range(len(idx) + 1))
        for sub in subsets:
            got, new = build(set(sub))
            if got == want:
                found = (sub, new)
                break
    if found:
        path.write_bytes("\n".join(found[1]).encode("utf-8"))
        names = [m.group(3) for i, m in cands if i in found[0]]
        report.append(f"OK   {mid}: narrow {names or 'none'} (target {want})")
    else:
        report.append(f"FAIL {mid}: no assignment of {len(idx)} candidates gives {want}")
print("\n".join(report))
