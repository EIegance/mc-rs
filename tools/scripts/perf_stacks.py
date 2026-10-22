#!/usr/bin/env python3
"""perf_stacks.py - queries over a collapsed-stacks file (`a;b;c COUNT` per line, root first; perfbench.py --callgraph writes
stacks-<side>-<phase>.txt, perf_serve.py writes stacks-tick.txt).

    python -I tools/scripts/perf_stacks.py incl   FILE [N]          # the N symbols with the largest inclusive share
    python -I tools/scripts/perf_stacks.py callees FILE SYMBOL [N]  # what the stacks through SYMBOL spend below it (percent of ALL samples)
    python -I tools/scripts/perf_stacks.py callers FILE SYMBOL [N]  # who calls SYMBOL (the frame above its first occurrence)
    python -I tools/scripts/perf_stacks.py self   FILE SYMBOL [N]   # SYMBOL's self time split by leaf-most caller

SYMBOL is a substring. Percentages are of all the samples in the file.
"""
import sys
from collections import Counter


def load(path):
    out = []
    for line in open(path, encoding="utf-8"):
        stack, _, n = line.rstrip("\n").rpartition(" ")
        out.append((stack.split(";"), int(n)))
    return out


def run(argv):
    cmd, path, rest = argv[0], argv[1], argv[2:]
    stacks = load(path)
    total = sum(n for _, n in stacks)
    c = Counter()
    if cmd == "incl":
        top = int(rest[0]) if rest else 40
        for st, n in stacks:
            for sym in set(st):
                c[sym] += n
    else:
        sym = rest[0]
        top = int(rest[1]) if len(rest) > 1 else 25
        for st, n in stacks:
            idx = [i for i, f in enumerate(st) if sym in f]
            if not idx:
                continue
            if cmd == "callees":
                i = idx[0]
                c[st[i + 1] if i + 1 < len(st) else "(self)"] += n
                c["== inclusive =="] += n
            elif cmd == "callers":
                i = idx[0]
                c[st[i - 1] if i > 0 else "(root)"] += n
            elif cmd == "self" and sym in st[-1]:
                c[st[-2] if len(st) > 1 else "(root)"] += n
    lines = [f"samples {total}"]
    lines += [f"{100.0 * n / total:6.2f}  {k[:130]}" for k, n in c.most_common(top + (1 if cmd == "callees" else 0))]
    return "\n".join(lines)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    print(run(sys.argv[1:]))
