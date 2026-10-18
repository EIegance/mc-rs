"""
buildver.py - the build version (VERSION at the repo root, docs/BUILDS.md) shared by the packagers.

Scheme `0.MINOR.PATCH`: MINOR = a milestone / playtest cycle (edit VERSION by hand to 0.N+1.0), PATCH = each build
handed to the user. VERSION holds the NEXT build's version: a packager names its zip with it, appends the build's row
to docs/BUILDS.md and then bumps PATCH in VERSION (`record_build`). The Rust launcher and client bake VERSION in at
compile time (crates/*/build.rs). Unit tests: python -I tools/scripts/test_build_version.py
"""
import datetime
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VERSION_FILE = ROOT / "VERSION"
BUILDS_FILE = ROOT / "docs" / "BUILDS.md"
_SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
KINDS = ("personal", "portable")


def parse(text):
    """(major, minor, patch) of a version string such as '0.6.1' (surrounding whitespace allowed)."""
    s = text.strip()
    m = _SEMVER.match(s)
    if not m:
        raise ValueError(f"not a version (expected 0.MINOR.PATCH): {text!r}")
    return tuple(int(x) for x in m.groups())


def format_version(parts):
    return "%d.%d.%d" % tuple(parts)


def normalise(text):
    """The canonical spelling of a version string; ValueError if it is not one."""
    return format_version(parse(text))


def bump_patch(version):
    """0.6.1 -> 0.6.2."""
    major, minor, patch = parse(version)
    return format_version((major, minor, patch + 1))


def read_version(path=VERSION_FILE):
    return normalise(Path(path).read_text(encoding="utf-8"))


def zip_name(kind, version, commit8):
    """mc164-rust-personal-v0.6.1-879323cf.zip (personal) or mc164-rust-v0.6.1-879323cf.zip (friend, kind 'portable')."""
    if kind == "personal":
        return f"mc164-rust-personal-v{version}-{commit8}.zip"
    if kind == "portable":
        return f"mc164-rust-v{version}-{commit8}.zip"
    raise ValueError(f"unknown build kind {kind!r}")


def utc_date(now=None):
    now = now or datetime.datetime.now(datetime.timezone.utc)
    return now.strftime("%Y-%m-%d")


def build_row(version, date, commit8, kind, highlights):
    """One docs/BUILDS.md table row; '|' inside the highlights would break the table, so it becomes '/'."""
    if kind not in KINDS:
        raise ValueError(f"build kind must be one of {KINDS}: {kind!r}")
    text = " ".join((highlights or "").split()).replace("|", "/") or "-"
    return f"| {version} | {date} | {commit8} | {kind} | {text} |"


def add_row(builds_text, row):
    """builds_text with `row` inserted after the last table row (the last line starting with '|')."""
    lines = builds_text.split("\n")
    last = None
    for i, line in enumerate(lines):
        if line.startswith("|"):
            last = i
    if last is None:
        raise ValueError("docs/BUILDS.md has no table to add the row to")
    lines.insert(last + 1, row)
    return "\n".join(lines)


def record_build(version, commit8, kind, highlights="", date=None, version_file=VERSION_FILE, builds_file=BUILDS_FILE):
    """After a build of `version` is made: append its row to docs/BUILDS.md and bump VERSION's PATCH.
    Returns the new VERSION (the next build's). Both files are left in the working tree (the coordinator commits)."""
    version = normalise(version)
    builds_file = Path(builds_file)
    row = build_row(version, date or utc_date(), commit8, kind, highlights)
    builds_file.write_text(add_row(builds_file.read_text(encoding="utf-8"), row), encoding="utf-8", newline="\n")
    nxt = bump_patch(version)
    Path(version_file).write_text(nxt + "\n", encoding="utf-8", newline="\n")
    return nxt
