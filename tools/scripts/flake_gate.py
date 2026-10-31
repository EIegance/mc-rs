#!/usr/bin/env python3
"""
flake_gate.py - the pure parts of the flake gate of preland.py (preland runs the VM jobs; this only reads text).

A `#[test]` fn that is NEW or CHANGED on the branch (missing from the merge base, or its body differs from it) runs
FLAKE_REPEAT times on the VM (testpar --repeat). Any run that fails fails the preland with a line
`FLAKY: <test> passed k/N`. A body is compared with its whitespace collapsed, so a re-indent is not a change.

tools/flaky_tests.txt lists the known-flaky tests (wall-clock timing, fixed ports), one per line:
    crate/test_name  # reason, date
The reason is required: a line without one is rejected (ValueError). A listed test that fails, in the main run or in the
gate, is re-run once, alone: if it passes, the failure is printed `RETRIED` and does not fail the preland.

Test names are testpar's (`crate/binary::test`, e.g. `mc-core/wg_t2_graph::a_cave_graph_costs_about_what_the_recipe_costs`).
A list entry may give the test as `binary::test`, `binary::module::test` or just `test` (any binary of the crate).
Run: python -I tools/scripts/test_flake_gate.py
"""
import re
from pathlib import Path

FLAKE_REPEAT = 3
FLAKY_FILE = "tools/flaky_tests.txt"

TEST_ATTR = re.compile(r"#\[test\]")
FN_NAME = re.compile(r"\bfn\s+(\w+)\s*(?:<[^>{]*>)?\s*\(")
# a `[testpar] <status> <secs>s <MB>MB <profile> <name>` line of testpar (status: ok, FAIL, FAIL (timeout))
RESULT = re.compile(r"\[testpar\] (ok|FAIL.*?)\s+\d+\.\d+s\s+\d+MB\s+\S+\s+(\S+)")
FAILED_HEADER = re.compile(r"^=== FAILED \S+ (.*) \(", re.M)


def test_fns(text):
    """{name: body} of the `#[test]` fns of a Rust source text. A body runs from the fn's opening brace to the matching close,
    whitespace collapsed. Braces inside a string or comment are counted too: a rare unbalanced one ends the body early, so
    less text is compared (never a false failure)."""
    out = {}
    for m in TEST_ATTR.finditer(text or ""):
        f = FN_NAME.search(text, m.end())
        if not f:
            continue
        start = text.find("{", f.end())
        if start < 0:
            continue
        depth, i = 0, start
        while i < len(text):
            if text[i] == "{":
                depth += 1
            elif text[i] == "}":
                depth -= 1
                if depth == 0:
                    break
            i += 1
        out[f.group(1)] = " ".join(text[start:i + 1].split())
    return out


def changed_names(now, base):
    """The names of the `#[test]` fns of `now` (the file's text now) that are new, or whose body differs from `base` (its text
    at the merge base; None or "" when the file is new). Sorted."""
    old = test_fns(base or "")
    return sorted(n for n, body in test_fns(now or "").items() if old.get(n) != body)


def load_flaky(text):
    """The known-flaky entries of a tools/flaky_tests.txt text: [{"crate", "test", "reason", "line"}]. Blank lines and `#`
    comment lines are skipped. A line without a reason, or without `crate/test`, raises ValueError (with its line number)."""
    out = []
    for no, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        name, sep, reason = line.partition("#")
        name, reason = name.strip(), reason.strip()
        if not sep or not reason:
            raise ValueError(f"line {no}: {line!r} has no reason (write `crate/test_name  # reason, date`)")
        crate, slash, test = name.partition("/")
        if not slash or not crate or not test or " " in name:
            raise ValueError(f"line {no}: {name!r} is not crate/test_name")
        out.append({"crate": crate, "test": test, "reason": reason, "line": no})
    return out


def load_flaky_file(root):
    """load(text) of <root>/tools/flaky_tests.txt; [] when the file is absent."""
    p = Path(root, *FLAKY_FILE.split("/"))
    return load_flaky(p.read_text(encoding="utf-8")) if p.is_file() else []


def split_full(full):
    """`crate/binary::test` -> ("crate", "binary::test")."""
    crate, _, tail = full.partition("/")
    return crate, tail


def test_name(full):
    """The test's own fn name: the last `::` part of a testpar name."""
    return split_full(full)[1].rsplit("::", 1)[-1]


def flaky_reason(entries, full):
    """The reason of the known-flaky entry that names the testpar test `full`, or None."""
    crate, tail = split_full(full)
    for e in entries:
        rest = e["test"]
        if e["crate"] != crate:
            continue
        if rest == tail or ("::" in tail and rest == tail.split("::", 1)[1]) \
                or ("::" not in rest and rest == tail.rsplit("::", 1)[-1]):
            return e["reason"]
    return None


def run_results(text):
    """[(full name, passed)] of the `[testpar]` result lines of a testpar log. A `--repeat` run's `name#i` counts as `name`."""
    return [(m.group(2).rsplit("#", 1)[0], m.group(1) == "ok") for m in RESULT.finditer(text or "")]


def failed_names(text):
    """The names of the failed tests of a testpar log (its `=== FAILED <profile> <name> (<log>)` headers)."""
    return [m.group(1) for m in FAILED_HEADER.finditer(text or "")]


def gate_counts(results, changed):
    """{full name: (passed, runs)} of the changed tests in `results` (run_results lines). `changed` is [(crate, fn name)]:
    a result counts when its crate and test name are both in it (a `-k ::name` selector also runs same-named tests of other
    binaries, which are left out here)."""
    keys = set(changed)
    counts = {}
    for full, ok in results:
        if (split_full(full)[0], test_name(full)) not in keys:
            continue
        p, r = counts.get(full, (0, 0))
        counts[full] = (p + int(ok), r + 1)
    return counts


def gate_problems(counts, changed, repeat=FLAKE_REPEAT):
    """(bad, short, not_run) of a gate's counts: `bad` {name: (passed, runs)} with a failed run; `short` {name: (passed, runs)}
    run fewer than `repeat` times with no failure; `not_run` [(crate, fn name)] that no line names."""
    bad = {n: c for n, c in counts.items() if c[0] < c[1]}
    short = {n: c for n, c in counts.items() if c[1] < repeat and n not in bad}
    seen = {(split_full(n)[0], test_name(n)) for n in counts}
    return bad, short, [k for k in sorted(set(changed)) if k not in seen]
