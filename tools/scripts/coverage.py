#!/usr/bin/env python3
"""
coverage.py - code coverage of the whole test suite (the oracle differential tests included), measured on a VM.

  coverage.py run [--vm azure] [-p PKG]... [-k SUBSTR]... [--keep]
        sync + a coverage build (`-C instrument-coverage`, release profile, own target dir) and the whole testpar suite of
        mc-core / mc-server / mc-net on the VM (goldens never leave it), then `analyse` there; the summary comes back to
        U:/mcwt/reports/coverage-<name>-<vm>.json (+ .txt). The target dir (10-25 GB) is removed afterwards unless --keep.
  coverage.py analyse --target-dir D --prof DIR --out FILE     (VM side) merge the .profraw files, llvm-cov export, summarise
  coverage.py show FILE [--top N]                                print a fetched summary

The summary JSON holds: totals (lines / regions / functions), per file the same, the largest uncovered functions (a function
that no instantiation ran) and the largest uncovered blocks (runs of executable lines with count 0, also inside functions that
ran). Only crates/*/src files outside tests are counted. Needs `rustup component add llvm-tools` on the VM (done once).
"""
import argparse
import glob
import json
import os
import re
import shlex
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
IGNORE = r"(/rustc/|/\.cargo/|/registry/|/tools/rust/|/tests/|/benches/|/examples/|/build\.rs$|/tests?\.rs$)"
KEEP = re.compile(r"/crates/([^/]+)/src/")
COVERAGE_NEED_GB = 30
DEFAULT_PACKAGES = ("mc-core", "mc-server", "mc-net")


# ---------------------------------------------------------------- pure parts (analyse)
_SUB = {"LT": "<", "GT": ">", "u20": " ", "C": ",", "RF": "&", "BP": "*", "SP": "@", "LP": "(", "RP": ")", "u7b": "{",
        "u7d": "}", "u5b": "[", "u5d": "]", "u3b": ";", "u27": "'", "u22": '"', "u2b": "+"}


_B62 = re.compile(r"[0-9a-zA-Z]*_")


def demangle_v0(name):
    """Rust v0 mangling (_R...), good enough to read: the path's identifiers in order ('impl' types included, generic
    arguments dropped), crate disambiguators and back references skipped."""
    i, n, out, depth = 2, len(name), [], 0
    while i < n:
        c = name[i]
        if c == "I":  # generic arguments: skip to the matching E
            depth += 1
            i += 1
            while i < n and depth:
                if name[i] == "I":
                    depth += 1
                elif name[i] == "E":
                    depth -= 1
                i += 1
            continue
        if c in "CB" and i + 1 < n:
            m = _B62.match(name, i + 2 if c == "C" and name[i + 1] == "s" else i + 1)
            if m:
                i = m.end()
                continue
        if c.isdigit():
            j = i
            while j < n and name[j].isdigit():
                j += 1
            ln = int(name[i:j])
            if j < n and name[j] == "_":
                j += 1
            out.append(name[j:j + ln])
            i = j + ln
            continue
        i += 1
    return "::".join(out) or name


def demangle(name):
    """Rust symbol (legacy _ZN...E or v0 _R...) to a readable path; anything else comes back unchanged."""
    if name.startswith("_R"):
        return demangle_v0(name)
    if not name.startswith("_ZN"):
        return name
    i, parts = 3, []
    while i < len(name) and name[i].isdigit():
        j = i
        while name[j].isdigit():
            j += 1
        n = int(name[i:j])
        parts.append(name[j:j + n])
        i = j + n
    out = []
    for p in parts:
        if p.startswith("_$"):
            p = p[1:]
        p = re.sub(r"\$([A-Za-z0-9]+)\$", lambda m: _SUB.get(m.group(1), m.group(0)), p)
        p = p.replace("..", "::")
        out.append(p)
    if out and re.fullmatch(r"h[0-9a-f]{16}", out[-1]):
        out.pop()
    return "::".join(out) or name


def line_counts(segments):
    """llvm-cov export segments [line, col, count, hasCount, isRegionEntry, isGap] -> {line: count} for the executable lines
    (LLVM's line coverage: the largest count of the regions starting on the line, the carried-in region when the first
    region starts after column 1)."""
    lines, cur, last_line = {}, None, None
    i, n = 0, len(segments)
    while i < n:
        ln = segments[i][0]
        j = i
        while j < n and segments[j][0] == ln:
            j += 1
        group = segments[i:j]
        if last_line is not None and cur is not None:
            for k in range(last_line + 1, ln):
                lines[k] = max(lines.get(k, 0), cur)
        entries = [s[2] for s in group if s[3] and s[4] and not s[5]]
        mx = None
        if group[0][1] == 1 and group[0][3] and not group[0][5]:
            mx = group[0][2]  # a (continuation) segment at column 1 sets the line's base count
        elif cur is not None and (not entries or group[0][1] > 1):
            mx = cur
        for c in entries:
            mx = c if mx is None else max(mx, c)
        if mx is not None:
            lines[ln] = max(lines.get(ln, 0), mx)
        tail = group[-1]
        cur = tail[2] if tail[3] else None
        last_line = ln
        i = j
    return lines


def uncovered_blocks(lines):
    """Runs of executable lines with count 0 (unmapped lines in between do not end a run; a covered line does)
    -> [(first, last, n_executable_lines)]."""
    out, start, last, n = [], None, None, 0
    for ln in sorted(lines):
        if lines[ln] == 0:
            if start is None:
                start, n = ln, 0
            last = ln
            n += 1
        elif start is not None:
            out.append((start, last, n))
            start = None
    if start is not None:
        out.append((start, last, n))
    return out


def function_extent(fn):
    """(file, first line, last line) of the function's own regions in its first file, None when it has none."""
    files = fn.get("filenames") or []
    if not files:
        return None
    regs = [r for r in fn["regions"] if r[5] == 0 and r[6] == 0 and r[7] == 0]
    if not regs:
        return None
    return files[0], min(r[0] for r in regs), max(r[2] for r in regs)


def summarise(export, top=400):
    """llvm-cov export JSON -> the summary dict (see the module doc)."""
    data = export["data"][0]
    files = {}
    for f in data["files"]:
        m = KEEP.search(f["filename"])
        if not m:
            continue
        lc = line_counts(f["segments"])
        exe = len(lc)
        cov = sum(1 for c in lc.values() if c > 0)
        s = f["summary"]
        rel = f["filename"][f["filename"].index("/crates/") + 1:]
        files[f["filename"]] = {
            "file": rel, "crate": m.group(1), "lines": exe, "lines_covered": cov,
            "regions": s["regions"]["count"], "regions_covered": s["regions"]["covered"],
            "functions": s["functions"]["count"], "functions_covered": s["functions"]["covered"],
            "blocks": [{"first": a, "last": b, "lines": c} for a, b, c in uncovered_blocks(lc)],
        }
    # functions: monomorphisations of one source function are one function (covered when any instance ran)
    fns = {}
    for fn in data["functions"]:
        ext = function_extent(fn)
        if not ext or ext[0] not in files:
            continue
        key = (ext[0], ext[1])
        e = fns.setdefault(key, {"file": files[ext[0]]["file"], "first": ext[1], "last": ext[2], "count": 0,
                                  "name": demangle(fn["name"]), "instances": 0})
        e["count"] += fn["count"]
        e["instances"] += 1
        e["last"] = max(e["last"], ext[2])
    unc_fns = sorted((e for e in fns.values() if e["count"] == 0), key=lambda e: e["first"] - e["last"])
    blocks = [dict(b, file=f["file"], crate=f["crate"]) for f in files.values() for b in f["blocks"]]
    blocks.sort(key=lambda b: -b["lines"])
    crates = {}
    for f in files.values():
        c = crates.setdefault(f["crate"], {k: 0 for k in ("lines", "lines_covered", "regions", "regions_covered", "functions", "functions_covered")})
        for k in c:
            c[k] += f[k]
    tot = {k: sum(c[k] for c in crates.values()) for k in ("lines", "lines_covered", "regions", "regions_covered", "functions", "functions_covered")}
    return {
        "totals": tot, "crates": crates,
        "files": sorted(({k: v for k, v in f.items() if k != "blocks"} for f in files.values()), key=lambda f: f["file"]),
        "uncovered_functions": [{"file": e["file"], "first": e["first"], "last": e["last"], "lines": e["last"] - e["first"] + 1,
                                 "name": e["name"], "instances": e["instances"]} for e in unc_fns[:top]],
        "uncovered_blocks": blocks[:top],
        "n_uncovered_functions": len(unc_fns), "n_functions": len(fns),
    }


def pct(a, b):
    return f"{100.0 * a / b:5.1f}%" if b else "  n/a "


def format_text(s, top=40):
    t = s["totals"]
    out = ["coverage of crates/*/src (tests excluded)",
           f"  lines     {t['lines_covered']:>7} / {t['lines']:<7} {pct(t['lines_covered'], t['lines'])}",
           f"  regions   {t['regions_covered']:>7} / {t['regions']:<7} {pct(t['regions_covered'], t['regions'])}",
           f"  functions {t['functions_covered']:>7} / {t['functions']:<7} {pct(t['functions_covered'], t['functions'])}",
           f"  uncovered source functions: {s['n_uncovered_functions']} of {s['n_functions']}", "", "per crate:"]
    for name, c in sorted(s["crates"].items()):
        out.append(f"  {name:<10} lines {pct(c['lines_covered'], c['lines'])} ({c['lines_covered']}/{c['lines']})  regions "
                   f"{pct(c['regions_covered'], c['regions'])}  functions {pct(c['functions_covered'], c['functions'])}")
    out += ["", f"per file (lines):"]
    for f in s["files"]:
        out.append(f"  {pct(f['lines_covered'], f['lines'])} {f['lines_covered']:>6}/{f['lines']:<6} {f['file']}")
    out += ["", f"largest uncovered functions (top {top}):"]
    for e in s["uncovered_functions"][:top]:
        out.append(f"  {e['lines']:>5} lines  {e['file']}:{e['first']}  {demangle(e['name'])}")
    out += ["", f"largest uncovered blocks (top {top}):"]
    for b in s["uncovered_blocks"][:top]:
        out.append(f"  {b['lines']:>5} lines  {b['file']}:{b['first']}-{b['last']}")
    return "\n".join(out) + "\n"


# ---------------------------------------------------------------- VM side
def llvm_bin(name):
    """llvm-cov / llvm-profdata of the active toolchain (rustup component llvm-tools)."""
    root = Path(os.environ.get("RUSTUP_HOME") or (ROOT / "tools" / "rust" / "rustup")).resolve()
    hits = glob.glob(str(root / "toolchains" / "*" / "lib" / "rustlib" / "*" / "bin" / name))
    if not hits:
        raise SystemExit(f"{name} not found under {root}: rustup component add llvm-tools")
    return hits[0]


def test_objects(target_dir):
    """Executables the tests ran: test binaries in deps/ and the workspace's own binaries in release/."""
    objs = []
    for d in ("release/deps", "release"):
        for p in sorted(glob.glob(str(Path(target_dir) / d / "*"))):
            q = Path(p)
            if (q.is_file() and os.access(p, os.X_OK) and q.suffix == "" and
                    (d == "release" or re.search(r"-[0-9a-f]{16}$", q.name))):
                objs.append(p)
    return objs


def cmd_analyse(a):
    prof = Path(a.prof)
    raws = sorted(glob.glob(str(prof / "*.profraw")))
    if not raws:
        raise SystemExit(f"no .profraw files in {prof}")
    merged = prof / "merged.profdata"
    print(f"[coverage] merging {len(raws)} profraw files ({sum(os.path.getsize(r) for r in raws) / 1e6:.0f} MB)", flush=True)
    subprocess.run([llvm_bin("llvm-profdata"), "merge", "-sparse", *raws, "-o", str(merged)], check=True)
    for r in raws:
        os.remove(r)
    objs = test_objects(a.target_dir)
    print(f"[coverage] {len(objs)} instrumented binaries; llvm-cov export", flush=True)
    cmd = [llvm_bin("llvm-cov"), "export", f"-instr-profile={merged}", f"--ignore-filename-regex={IGNORE}", objs[0]]
    for o in objs[1:]:
        cmd += ["-object", o]
    raw = Path(a.target_dir) / "cov-export.json"
    with open(raw, "w") as fh:
        subprocess.run(cmd, check=True, stdout=fh)
    print(f"[coverage] export {raw.stat().st_size / 1e6:.0f} MB; summarising", flush=True)
    with open(raw) as fh:
        export = json.load(fh)
    s = summarise(export)
    s["objects"] = len(objs)
    s["made"] = time.strftime("%Y-%m-%d %H:%M:%S")
    Path(a.out).parent.mkdir(parents=True, exist_ok=True)
    Path(a.out).write_text(json.dumps(s, indent=1))
    Path(a.out).with_suffix(".txt").write_text(format_text(s, 200))
    raw.unlink()
    print(format_text(s, 20))
    return 0


# ---------------------------------------------------------------- PC side
def cmd_run(a):
    sys.path.insert(0, str(HERE))
    import remote
    remote.disk_guard(a.vm, COVERAGE_NEED_GB, "coverage build + suite", a.force_disk)
    sha = remote.snapshot_commit()
    remote.sync(a.vm, [sha])
    name = remote.snapname_for_cwd()
    pk = " ".join(f"-p {p}" for p in (a.package or DEFAULT_PACKAGES))
    ks = "".join(f" -k {shlex.quote(k)}" for k in a.k)
    rep = f"coverage-{name}"
    keep = "1" if a.keep else "0"
    body = f"""TGT="$HOME/mcwt/target-{name}-cov"; PROF="$HOME/mcwt/cov-{name}"
rm -rf "$PROF"; mkdir -p "$PROF" "$HOME/mcwt/reports"
export MCR_NO_SCCACHE=1; unset RUSTC_WRAPPER
export RUSTFLAGS="-C instrument-coverage"
rc=0; arc=0
python3 -I tools/scripts/testpar.py --root "$PWD" --target-dir "$TGT" --report "$HOME/mcwt/reports/{rep}-tests.json" \\
  --profile release --no-doc {pk}{ks} --env "LLVM_PROFILE_FILE=$PROF/cov-%m.profraw" || rc=$?
echo "[coverage] testpar exit $rc (the coverage below is of what ran)"
unset RUSTFLAGS
python3 -I tools/scripts/coverage.py analyse --target-dir "$TGT" --prof "$PROF" --out "$HOME/mcwt/reports/{rep}.json" || arc=$?
rm -rf "$PROF"
[ "{keep}" = 1 ] || rm -rf "$TGT"
df -h "$HOME" | tail -1
exit $arc
"""
    job, rc = remote.run(a.vm, "coverage", name, sha, body)
    worktree_reports = remote.REPORTS
    worktree_reports.mkdir(parents=True, exist_ok=True)
    for ext in ("json", "txt"):
        remote.scp_from(a.vm, f"mcwt/reports/{rep}.{ext}", worktree_reports / f"{rep}-{a.vm}.{ext}")
    print(f"[coverage] summary: {worktree_reports / (rep + '-' + a.vm + '.json')} (exit {rc})")
    print(remote.disk_line(a.vm), flush=True)
    return rc


def cmd_show(a):
    s = json.loads(Path(a.file).read_text())
    sys.stdout.write(format_text(s, a.top))
    return 0


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("run")
    p.add_argument("--vm", default="civo", choices=("azure", "oracle", "aws", "gcp", "civo"))
    p.add_argument("-p", "--package", action="append")
    p.add_argument("-k", action="append", default=[])
    p.add_argument("--keep", action="store_true")
    p.add_argument("--force-disk", action="store_true")
    p.set_defaults(f=cmd_run)
    p = sub.add_parser("analyse")
    p.add_argument("--target-dir", required=True)
    p.add_argument("--prof", required=True)
    p.add_argument("--out", required=True)
    p.set_defaults(f=cmd_analyse)
    p = sub.add_parser("show")
    p.add_argument("file")
    p.add_argument("--top", type=int, default=40)
    p.set_defaults(f=cmd_show)
    a = ap.parse_args(argv)
    return a.f(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
