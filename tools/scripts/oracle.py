#!/usr/bin/env python3
"""
Regenerate oracle golden data from the original game code (Phase 1).

The probe (oracle/java/src) runs against the *named* client jar: Mojang's bytecode with deobfuscated names,
verified instruction-identical to the original jar by `setup_reference.py verify`. Golden files go to the
gitignored oracle/golden/ together with a manifest of SHA-256 hashes.

Usage:
  python -I tools/scripts/oracle.py                 capture all suites, twice, and require identical output
  python -I tools/scripts/oracle.py random noise    only these suites
"""
import hashlib
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import setup_reference as s  # noqa: E402

ORACLE = s.ROOT / "oracle"
SRC = ORACLE / "java" / "src"
BUILD = ORACLE / "build"
GOLDEN = ORACLE / "golden"
NAMED = s.REF / "jars" / "client-named.jar"


def log(msg):
    print(f"[oracle] {msg}", flush=True)


def compile_probe():
    if not NAMED.exists():
        raise SystemExit(f"{NAMED} missing: run tools/scripts/setup_reference.py first")
    s.clear_dir(BUILD)
    BUILD.mkdir(parents=True, exist_ok=True)
    cp = os.pathsep.join([str(NAMED), *map(str, s.library_jars())])
    srcs = [str(p) for p in SRC.rglob("*.java")]
    subprocess.run([str(s.JDK8 / "bin" / "javac"), "-encoding", "UTF-8", "-nowarn", "-cp", cp,
                    "-d", str(BUILD), *srcs], check=True)
    return os.pathsep.join([str(BUILD), cp])


def capture(cp, out_dir, suites):
    out_dir.mkdir(parents=True, exist_ok=True)
    # Replace only the suites being captured (all of them when none are named).
    for p in out_dir.glob("*.golden"):
        if not suites or p.stem in suites:
            p.unlink()
    subprocess.run([str(s.JDK8 / "bin" / "java"), "-Xmx2G", "-cp", cp, "oracle.Probe", str(out_dir), *suites],
                   check=True, stdout=subprocess.DEVNULL)
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(out_dir.glob("*.golden"))
            if not suites or p.stem in suites}


def main(argv):
    cp = compile_probe()
    first = capture(cp, GOLDEN, argv)
    second = capture(cp, BUILD / "rerun", argv)
    bad = [n for n in first if first[n] != second.get(n)]
    if bad:
        raise SystemExit(f"NON-DETERMINISTIC golden output: {bad}")
    manifest = GOLDEN / "MANIFEST.sha256"
    every = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(GOLDEN.glob("*.golden"))}
    manifest.write_text("".join(f"{h}  {n}\n" for n, h in every.items()))
    for n, h in first.items():
        log(f"{n}: {(GOLDEN / n).stat().st_size:>10} bytes  sha256 {h[:16]}...  deterministic")


if __name__ == "__main__":
    main(sys.argv[1:])
