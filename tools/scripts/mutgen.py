#!/usr/bin/env python3
"""
mutgen.py - mutants from a commit's diff, mechanically (no agent tokens): for every added Rust line outside tests, the
usual one-token slips - a comparison flipped (`<` / `<=`, `>` / `>=`, `==` / `!=`), `&&` / `||` swapped, an integer
literal +1, a float literal's last digit +1, `+` / `-` swapped, `true` / `false`, a `!` dropped, a call statement
deleted. Each mutant's `old` is the whole line (grown by its neighbours until it is unique in the file).

Usage:
  python -I tools/scripts/mutgen.py REV [-o tests/mutants/D112_shear.py] [--max 40] [--path crates/mc-core/src/...]
  python -I tools/scripts/mutgen.py LABEL --files --path crates/mc-core/src/world/pistons.rs [--path ...] -o tests/mutants/x.py --max 200
  (--files: every line of the --path files is a candidate, not a commit's added lines)
  (REV: the slice's commit; the diff is REV^..REV; the mutants apply to the current files, so run it at that commit)

Prints the output path and the count; review the list (drop equivalent ones, add ordering / Random mutants by hand).
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

COMPARE = [(" <= ", " < "), (" >= ", " > "), (" < ", " <= "), (" > ", " >= "), (" == ", " != "), (" != ", " == ")]
LOGIC = [(" && ", " || "), (" || ", " && ")]
ARITH = [(" += ", " -= "), (" -= ", " += "), (" + ", " - "), (" - ", " + ")]
INT = re.compile(r"(?<![\w.])(\d+)(?![\w.])")
FLOAT = re.compile(r"(?<![\w.])(\d+\.\d*[1-9]\d*|\d+\.\d+)(f32|f64)?(?![\w])")
SKIP = re.compile(r"^\s*(//|use |pub use |mod |#\[|fn |pub fn |pub\(crate\) fn |pub\(super\) fn |impl |\}|\{|let \w+: |const |static |pub const |pub static )")
# struct fields and enum variants with fields (`name: Type,` / `Variant { a: T },`): mutating them does not compile
DECL = re.compile(r"^\s*(pub(\([a-z]+\))? )?(\w+: [\w&\[(<]|[A-Z]\w* \{ \w+: )")


def in_string(code, pos):
    """Whether position pos of the line is inside a string literal (an odd number of unescaped quotes before it)."""
    return len(re.findall(r'(?<!\\)"', code[:pos])) % 2 == 1


def added_lines(rev, paths):
    diff = subprocess.run(["git", "diff", "-U0", f"{rev}^", rev, "--", *(paths or ["crates"])], cwd=ROOT,
                          capture_output=True, text=True, encoding="utf-8").stdout
    out, path, line = [], None, 0
    for l in diff.splitlines():
        if l.startswith("+++ "):
            path = l[6:] if l.startswith("+++ b/") else None
        elif l.startswith("@@"):
            line = int(re.search(r"\+(\d+)", l).group(1))
        elif l.startswith("+") and path:
            if path.endswith(".rs") and "/tests/" not in path:
                out.append((path, line, l[1:]))
            line += 1
    return out


def file_lines(paths):
    """Every line of the given files as if it had been added (a mutation run over whole files, not a commit's diff)."""
    out = []
    for path in paths:
        text = (ROOT / path).read_text(encoding="utf-8").replace("\r\n", "\n").split("\n")
        # (the `#[cfg(test)]` module at the end of a file is skipped)
        end = next((k for k, l in enumerate(text) if l.startswith("#[cfg(test)]")), len(text))
        out.extend((path, k + 1, l) for k, l in enumerate(text[:end]))
    return out


def variants(text):
    code = text.split("//")[0]
    found = []
    for table in (COMPARE, LOGIC):
        for a, b in table:
            if a in code:
                found.append(code.replace(a, b, 1))
                break
    m = FLOAT.search(code)
    if m and in_string(code, m.start()):
        m = None
    if m:
        num = m.group(1)
        digits = num.rstrip("0")
        if digits.endswith("."):
            digits = num  # 40.0: bump the 0 (40.1), not drop it (40. is the same number)
        bumped = digits[:-1] + str((int(digits[-1]) + 1) % 10)
        found.append(code[: m.start(1)] + bumped + code[m.end(1):])
    else:
        m = next((x for x in INT.finditer(code) if not in_string(code, x.start())), None)
        if m and not re.search(r"\[\s*$", code[: m.start()]):
            found.append(code[: m.start()] + str(int(m.group(1)) + 1) + code[m.end():])
    for a, b in ARITH:
        if a in code and not found:
            found.append(code.replace(a, b, 1))
            break
    for a, b in (("true", "false"), ("false", "true")):
        if re.search(rf"\b{a}\b", code):
            found.append(re.sub(rf"\b{a}\b", b, code, count=1))
            break
    if re.search(r"(if|&&|\|\|)\s+!\w", code):
        found.append(re.sub(r"(if|&&|\|\|)(\s+)!(\w)", r"\1\2\3", code, count=1))
    s = code.strip()
    if s.endswith(";") and "(" in s and not s.startswith(("let ", "return", "assert", "panic", "unreachable")):
        found.append(code[: len(code) - len(code.lstrip())] + "// (mutant: deleted)")
    seen, res = set(), []
    for f in found:
        if f != code and f not in seen:
            seen.add(f)
            res.append(f + text[len(code):])
    return res


def unique_snippet(lines, idx):
    """The smallest window of whole lines around idx (the line itself first) that occurs once in the file."""
    content = "\n".join(lines)
    for before, after in ((0, 0), (0, 1), (1, 0), (1, 1), (0, 2), (2, 0), (2, 2)):
        lo, hi = max(0, idx - before), min(len(lines), idx + after + 1)
        snip = "\n".join(lines[lo:hi])
        if content.count(snip) == 1:
            return lo, hi
    return None


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("rev")
    ap.add_argument("-o")
    ap.add_argument("--max", type=int, default=40)
    ap.add_argument("--path", action="append")
    ap.add_argument("--files", action="store_true", help="mutate every line of the --path files (REV is only a label)")
    a = ap.parse_args(argv)
    rev = subprocess.run(["git", "rev-parse", "--short", a.rev], cwd=ROOT, capture_output=True, text=True).stdout.strip() or a.rev
    cands = []
    files = {}
    for path, lineno, text in (file_lines(a.path) if a.files else added_lines(a.rev, a.path)):
        if not text.strip() or SKIP.match(text) or DECL.match(text):
            continue
        if path not in files:
            files[path] = (ROOT / path).read_text(encoding="utf-8").replace("\r\n", "\n").split("\n")
        lines = files[path]
        idx = lineno - 1
        if idx >= len(lines) or lines[idx] != text:
            continue  # the file changed since REV
        win = unique_snippet(lines, idx)
        if not win:
            continue
        lo, hi = win
        for v in variants(text)[:2]:
            old = "\n".join(lines[lo:hi])
            new = "\n".join(lines[lo:idx] + [v] + lines[idx + 1: hi])
            cands.append((path, lineno, old, new))
    # spread over the diff: every k-th when there are too many
    if len(cands) > a.max:
        step = len(cands) / a.max
        cands = [cands[int(k * step)] for k in range(a.max)]
    out = Path(a.o) if a.o else ROOT / "tests" / "mutants" / f"gen_{rev}.py"
    body = [f'"""Mutants generated by tools/scripts/mutgen.py from {rev}^..{rev} (review: drop equivalent ones)."""', "MUTS = ["]
    for path, lineno, old, new in cands:
        body.append(f"    # {path}:{lineno}")
        body.append(f"    ({path!r}, {old!r}, {new!r}),")
    body.append("]")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(body) + "\n", encoding="utf-8")
    print(f"[mutgen] {len(cands)} mutants -> {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
