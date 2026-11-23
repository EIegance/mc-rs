#!/usr/bin/env python3
"""
golden_diff.py - compare one suite's golden capture between two machines record by record (D220).

  golden_diff.py SUITE A B [--max N] [--per-op N] [--ops OP,...] [--limit LINES]
      A, B: `local` (the PC's oracle/golden), `azure`, `oracle`, `aws`, `gcp` (the VMs' ~/mc-rs/oracle/golden), `gcp:/abs/dir`
            (a capture elsewhere on a VM), or a local directory path.
      SUITE: a golden name (`worldfurnace`, `worldfurnace.golden`, `worldsoak.golden.gz`).

Goldens never leave the machine they live on (they are Mojang-derived output). So each side computes a per-record
index (line number, op, a 64-bit hash of the raw line, a CR flag) where the golden is; only the indexes travel. For
the first differing records a per-token summary is fetched from both sides (short tokens verbatim, a long token as
kind:length:hash) and compared locally. Each difference goes into a bucket:

  harness:identity-hash  differing System.identityHashCode values (tickorder, attrhash, ...): printed with their
                     index in the main thread's HotSpot hash stream, so an offset of N means one side drew N more
                     identity hashes before that record (D220)
  harness:order      the op's records are the same multiset on both sides, only their order differs
  harness:crlf       the raw lines differ only by a trailing CR
  harness:path       a differing u: string looks like a file path
  harness:timestamp  a differing l: value is in the epoch-milliseconds range
  harness:missing    records present on one side only (with the ops affected)
  math:nan-sign      a differing d:/f: is NaN on both sides (different sign / payload bits)
  math:ulp           every differing token is a d:/f: within 16 ulps (first divergence of a Math.* intrinsic?)
  os                 a differing string mentions the OS (os.name, line separators, Windows / Linux)
  other              anything else (often a cascade from an earlier difference: look at the FIRST difference)

The first difference in file order is printed first with context: it is the one that matters, later ones usually
cascade from it. Everything runs on the machines' own CPUs; the PC only hashes its own file once (sequential read).
"""
import argparse
import gzip
import hashlib
import struct
import subprocess
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve()
ROOT = HERE.parents[2]
VMS = {
    "gcp": {"user": "mc-rs-gcp", "host": "136.87.183.194", "key": "~/.ssh/gcp_build"},
    "oracle": {"user": "ubuntu", "host": "147.224.55.70", "key": "~/.ssh/oracle_build.key"},
    "aws": {"user": "ubuntu", "host": "3.144.251.75", "key": "~/.ssh/aws_build"},
    "azure": {"user": "azureuser", "host": "20.3.145.205", "key": "~/.ssh/mcrs-build_key.pem"},
    "civo": {"user": "ubuntu", "host": "212.2.243.132", "key": "~/.ssh/civo_build"},
    "ibm": {"user": "ubuntu", "host": "174.37.175.82", "key": "~/.ssh/ibm_build"},
    "ovh": {"user": "ubuntu", "host": "135.148.170.55", "key": "~/.ssh/ovh_build"},
    "akamai": {"user": "mcrs", "host": "172.232.171.164", "key": "~/.ssh/akamai_build"},
}


# ---------------------------------------------------------------- side-local work (also runs on the VMs via stdin)
def _open(path):
    return gzip.open(path, "rb") if str(path).endswith(".gz") else open(path, "rb")


def _h(b):
    return hashlib.blake2b(b, digest_size=8).hexdigest()


def cmd_index(path, limit):
    """Prints a zlib-compressed index: one 'n op hash cr' line per non-empty record."""
    out = []
    with _open(path) as f:
        for n, raw in enumerate(f, 1):
            if limit and n > limit:
                break
            line = raw.rstrip(b"\n")
            cr = line.endswith(b"\r")
            line = line.rstrip(b"\r")
            if not line:
                continue
            op = line.split(b" ", 1)[0].decode("latin-1")
            out.append(f"{n} {op} {_h(line)} {int(cr)}")
    sys.stdout.buffer.write(zlib.compress("\n".join(out).encode(), 6))


def _summ(tok, width):
    if len(tok) <= width:
        return tok.decode("latin-1")
    kind = tok.split(b":", 1)[0].decode("latin-1") if b":" in tok[:3] else "?"
    return f"{kind}:#{len(tok)}:{_h(tok)}"


def cmd_tokens(path, wanted, width):
    """Prints, for each wanted line number, 'n<TAB>token token ...' (long tokens summarised)."""
    want = set(wanted)
    last = max(want) if want else 0
    res = []
    with _open(path) as f:
        for n, raw in enumerate(f, 1):
            if n > last:
                break
            if n in want:
                toks = raw.rstrip(b"\n").rstrip(b"\r").split(b" ")
                res.append(f"{n}\t" + " ".join(_summ(t, width) for t in toks))
    sys.stdout.buffer.write(zlib.compress("\n".join(res).encode(), 6))


# ---------------------------------------------------------------- transport
def _golden_dir_local():
    for base in (ROOT, Path(subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                           cwd=ROOT, capture_output=True, text=True).stdout.strip() or ROOT).parent):
        d = base / "oracle" / "golden"
        if d.is_dir():
            return d
    raise SystemExit("no local oracle/golden")


def _resolve(side, suite):
    names = [suite] if suite.endswith((".golden", ".gz")) else [f"{suite}.golden", f"{suite}.golden.gz"]
    vm, _, rdir = side.partition(":")
    if vm in VMS:  # `gcp`, or `gcp:/abs/dir` for a capture outside ~/mc-rs/oracle/golden
        return side, [f"{rdir or '~/mc-rs/oracle/golden'}/{n}" for n in names]
    d = _golden_dir_local() if side == "local" else Path(side)
    for nm in names:
        if (d / nm).exists():
            return "path", [str(d / nm)]
    raise SystemExit(f"{side}: no {names} in {d}")


def _run(side, names, args):
    """Runs this script's `args` mode on one side; returns the decompressed text."""
    if side == "path":
        cmd = [sys.executable, "-I", str(HERE), *args[:1], names[0], *args[1:]]
        p = subprocess.run(cmd, capture_output=True)
    else:
        c = VMS[side.partition(":")[0]]
        key = str(Path(c["key"]).expanduser())
        # pick whichever of the candidate paths exists on the VM
        pick = " ".join(names)
        remote = (f"for f in {pick}; do [ -e \"$f\" ] && exec nice -n 10 python3 -I - {args[0]} \"$f\" "
                  + " ".join(args[1:]) + "; done; echo missing >&2; exit 3")
        p = subprocess.run(["ssh", "-i", key, "-o", "BatchMode=yes", "-o", "ConnectTimeout=30",
                            f"{c['user']}@{c['host']}", remote], input=HERE.read_bytes(), capture_output=True)
    if p.returncode != 0:
        raise SystemExit(f"{side} {args[0]} failed ({p.returncode}): {p.stderr.decode(errors='replace')[-1500:]}")
    return zlib.decompress(p.stdout).decode("latin-1")


def index(side, names, limit):
    rows = []
    for l in _run(side, names, ["index", str(limit)]).splitlines():
        n, op, h, cr = l.split(" ")
        rows.append((int(n), op, h, cr == "1"))
    return rows


def tokens(side, names, lines, width=48):
    if not lines:
        return {}
    out = {}
    for l in _run(side, names, ["tokens", str(width), *map(str, sorted(set(lines)))]).splitlines():
        n, t = l.split("\t", 1)
        out[int(n)] = t.split(" ")
    return out


# ---------------------------------------------------------------- classification
def _float_bits(tok):
    k, v = tok.split(":", 1)
    if "#" in v:
        return None
    try:
        return k, int(v, 16)
    except ValueError:
        return None


def _is_nan(k, b):
    return (b & 0x7FFFFFFF) > 0x7F800000 if k == "f" else (b & 0x7FFFFFFFFFFFFFFF) > 0x7FF0000000000000


def _ordered(k, b):
    """Maps IEEE bits to a monotonic integer (for an ulp distance)."""
    sign = 1 << (31 if k == "f" else 63)
    return -(b & (sign - 1)) if b & sign else b


def _str(tok):
    v = tok.split(":", 1)[1]
    try:
        return "".join(chr(int(v[i:i + 4], 16)) for i in range(0, len(v), 4))
    except ValueError:
        return ""


HASH_OPS = {"attrhash", "tickorder", "spawnorder", "warmorder", "horsehash", "nspawnorder", "ntickorder", "xspawnorder",
            "xtickorder"}


def hash_stream_index(values, limit=1 << 23):
    """Index of each value in the main thread's identity-hash stream (HotSpot 8, -XX:hashCode=5, seeded by the VM's
    first os::random(): 1422014746), or None past `limit` draws."""
    want, found = set(values), {}
    x, y, z, w, m = 1422014746, 842502087, 0x8767, 273326509, 0xFFFFFFFF
    for i in range(limit):
        t = x ^ ((x << 11) & m)
        x, y, z = y, z, w
        w = ((w ^ (w >> 19)) ^ (t ^ (t >> 8))) & m
        h = (w & 0x7FFFFFFF) or 0xBAD
        if h in want and h not in found:
            found[h] = i
            if len(found) == len(want):
                break
    return {v: found.get(v) for v in values}


def classify(ta, tb):
    """Bucket + a short reason for one differing record pair (token summaries)."""
    if ta is None or tb is None:
        return "harness:missing", "record on one side only"
    if len(ta) != len(tb) or ta[0] != tb[0]:
        return "other", f"shape {len(ta)} vs {len(tb)} tokens"
    diffs = [(i, a, b) for i, (a, b) in enumerate(zip(ta, tb)) if a != b]
    if not diffs:
        return "harness:crlf", "same tokens (raw bytes differ: CR / spacing)"
    if ta[0] in HASH_OPS and all(a.startswith("i:") and b.startswith("i:") for _, a, b in diffs):
        vals = [(int(a[2:]), int(b[2:])) for _, a, b in diffs[:3]]
        idx = hash_stream_index([v for p in vals for v in p])
        return "harness:identity-hash", "; ".join(f"{a}@{idx[a]} vs {b}@{idx[b]}" + (f" (offset {idx[b] - idx[a]:+d})" if idx[a] is not None and idx[b] is not None else "") for a, b in vals)
    kinds = set()
    notes = []
    for i, a, b in diffs:
        ka, kb = a.split(":", 1)[0], b.split(":", 1)[0]
        if ka in ("d", "f") and ka == kb:
            fa, fb = _float_bits(a), _float_bits(b)
            if fa and fb:
                if _is_nan(*fa) and _is_nan(*fb):
                    kinds.add("math:nan-sign")
                    notes.append(f"#{i} NaN {a} vs {b}")
                    continue
                ulp = abs(_ordered(*fa) - _ordered(*fb))
                if ulp <= 16:
                    kinds.add("math:ulp")
                    notes.append(f"#{i} {ulp} ulp {a} vs {b}")
                    continue
            kinds.add("other")
            notes.append(f"#{i} {a} vs {b}")
        elif ka == "u" == kb:
            sa, sb = _str(a), _str(b)
            low = (sa + sb).lower()
            if any(s in low for s in ("windows", "linux", "os.name", "\r\n")):
                kinds.add("os")
            elif any(c in sa + sb for c in "/\\") or ":\\" in sa + sb:
                kinds.add("harness:path")
            else:
                kinds.add("other")
            notes.append(f"#{i} {sa[:40]!r} vs {sb[:40]!r}")
        elif ka == "l" == kb:
            try:
                va, vb = int(a[2:]), int(b[2:])
            except ValueError:
                va = vb = 0
            kinds.add("harness:timestamp" if 1.0e12 < va < 2.5e12 and 1.0e12 < vb < 2.5e12 else "other")
            notes.append(f"#{i} {a} vs {b}")
        else:
            kinds.add("other")
            notes.append(f"#{i} {a[:60]} vs {b[:60]}")
    order = ["other", "os", "harness:path", "harness:timestamp", "math:nan-sign", "math:ulp"]
    bucket = next(k for k in order if k in kinds)
    return bucket, "; ".join(notes[:4]) + (f" (+{len(notes) - 4})" if len(notes) > 4 else "")


# ---------------------------------------------------------------- comparison
def compare(args):
    sa, na = _resolve(args.a, args.suite)
    sb, nb = _resolve(args.b, args.suite)
    ia, ib = index(sa, na, args.limit), index(sb, nb, args.limit)
    print(f"{args.suite}: {args.a} {len(ia)} records, {args.b} {len(ib)} records"
          + (f" (first {args.limit} lines)" if args.limit else ""))
    cra, crb = sum(r[3] for r in ia), sum(r[3] for r in ib)
    if cra or crb:
        print(f"  harness:crlf  CR-terminated lines: {args.a} {cra}, {args.b} {crb}")
    ops = sorted({r[1] for r in ia} | {r[1] for r in ib})
    if args.ops:
        ops = [o for o in ops if o in args.ops.split(",")]
    by = lambda rows, op: [r for r in rows if r[1] == op]
    first = None
    pairs = []  # (lineA or None, lineB or None, op)
    summary = []
    import difflib
    for op in ops:
        ra, rb = by(ia, op), by(ib, op)
        ha, hb = [r[2] for r in ra], [r[2] for r in rb]
        if ha == hb:
            continue
        if sorted(ha) == sorted(hb):
            summary.append((op, "harness:order", len(ra), len(rb), 0))
            continue
        sm = difflib.SequenceMatcher(None, ha, hb, autojunk=False)
        nd = 0
        mine = []
        for tag, a0, a1, b0, b1 in sm.get_opcodes():
            if tag == "equal":
                continue
            nd += max(a1 - a0, b1 - b0)
            for k in range(max(a1 - a0, b1 - b0)):
                la = ra[a0 + k][0] if a0 + k < a1 else None
                lb = rb[b0 + k][0] if b0 + k < b1 else None
                mine.append((la, lb, op))
        summary.append((op, "diff", len(ra), len(rb), nd))
        pairs.extend(mine[: args.per_op])
        cand = min(mine, key=lambda p: (p[0] if p[0] is not None else 1 << 60))
        if first is None or (cand[0] or 1 << 60) < (first[0] or 1 << 60):
            first = cand
    if not summary:
        print("  IDENTICAL (every record hash equal)")
        return 0
    print("  per op (records A / B, differing):")
    for op, kind, la, lb, nd in summary:
        print(f"    {op:<16} {la:>8} {lb:>8}  " + ("same multiset, order differs -> harness:order" if kind != "diff" else f"{nd} differ"))
    # first differing record + context (by A's line numbers)
    ctx = []
    if first and first[0] is not None:
        pos = next(i for i, r in enumerate(ia) if r[0] == first[0])
        ctx = [r[0] for r in ia[max(0, pos - args.context): pos]]
    wanted_a = [p[0] for p in pairs if p[0] is not None] + ctx + ([first[0]] if first and first[0] else [])
    wanted_b = [p[1] for p in pairs if p[1] is not None] + ([first[1]] if first and first[1] else [])
    wanted_a, wanted_b = sorted(set(wanted_a))[: args.max * 4], sorted(set(wanted_b))[: args.max * 4]
    ta, tb = tokens(sa, na, wanted_a), tokens(sb, nb, wanted_b)
    if first:
        print(f"\n  FIRST difference: op {first[2]}, {args.a} line {first[0]}, {args.b} line {first[1]}")
        for n in ctx:
            print(f"    ctx  {n:>8} {' '.join(ta.get(n, ['?']))[:160]}")
        b, why = classify(ta.get(first[0]), tb.get(first[1]))
        print(f"    A {first[0]}: {' '.join(ta.get(first[0], ['-']))[:240]}")
        print(f"    B {first[1]}: {' '.join(tb.get(first[1], ['-']))[:240]}")
        print(f"    -> {b}: {why}")
    buckets = {}
    print(f"\n  first differences per op (up to {args.per_op} each):")
    for la, lb, op in pairs[: args.max]:
        b, why = classify(ta.get(la), tb.get(lb))
        buckets.setdefault(b, 0)
        buckets[b] += 1
        print(f"    {op:<14} A{la} B{lb}  {b}: {why[:200]}")
    for op, kind, *_ in summary:
        if kind == "harness:order":
            buckets["harness:order"] = buckets.get("harness:order", 0) + 1
    print("\n  buckets (of the records shown): " + ", ".join(f"{k} {v}" for k, v in sorted(buckets.items())))
    return 1


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "index":
        return cmd_index(sys.argv[2], int(sys.argv[3]))
    if len(sys.argv) > 1 and sys.argv[1] == "tokens":
        return cmd_tokens(sys.argv[2], [int(x) for x in sys.argv[4:]], int(sys.argv[3]))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("suite")
    ap.add_argument("a")
    ap.add_argument("b")
    ap.add_argument("--max", type=int, default=40, help="differing record pairs to show (default 40)")
    ap.add_argument("--per-op", type=int, default=6, help="differing pairs per op (default 6)")
    ap.add_argument("--context", type=int, default=4, help="records of context before the first difference")
    ap.add_argument("--ops", help="only these ops (comma-separated)")
    ap.add_argument("--limit", type=int, default=0, help="only the first LINES lines (the soak goldens)")
    sys.exit(compare(ap.parse_args()))


if __name__ == "__main__":
    main()
