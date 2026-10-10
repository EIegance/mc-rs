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
SERVER_NAMED = s.REF / "jars" / "server-named.jar"
SERVER_SRC = ORACLE / "java" / "server-src"

# Whole-world suites: the original dedicated server generates + populates its spawn area (no ticking), see
# oracle/java/server-src/oracle/ServerProbe.java. Offline mode, loopback only, ephemeral port (never online auth).
WORLDS = {
    "worlddefault": {"level-seed": "42", "level-type": "DEFAULT"},
    "worldlarge": {"level-seed": "-6214737271302233462", "level-type": "LARGEBIOMES"},
    # light engine script on the live ServerWorld after spawn generation (LightProbe)
    "worldlight": {"level-seed": "42", "level-type": "DEFAULT", "mode": "light"},
    # single worldgen features placed on the live ServerWorld (FeatureProbe)
    "worldfeatures": {"level-seed": "42", "level-type": "DEFAULT", "mode": "features"},
}
SERVER_PROPERTIES = {
    "online-mode": "false", "server-ip": "127.0.0.1", "server-port": "0", "snooper-enabled": "false",
    "enable-query": "false", "enable-rcon": "false", "generate-structures": "true",
}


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


def compile_server_probe():
    if not SERVER_NAMED.exists():
        raise SystemExit(f"{SERVER_NAMED} missing: run tools/scripts/setup_reference.py first")
    out = BUILD / "server"
    s.clear_dir(out)
    out.mkdir(parents=True, exist_ok=True)
    srcs = [str(p) for p in SERVER_SRC.rglob("*.java")]
    subprocess.run([str(s.JDK8 / "bin" / "javac"), "-encoding", "UTF-8", "-nowarn", "-cp", str(SERVER_NAMED),
                    "-d", str(out), *srcs], check=True)
    return os.pathsep.join([str(out), str(SERVER_NAMED)])


def capture_world(cp, out_dir, suite):
    """Runs the server probe in a fresh directory; returns the golden file's sha256."""
    work = BUILD / "worlds" / f"{suite}-{out_dir.name}"
    s.clear_dir(work)
    work.mkdir(parents=True, exist_ok=True)
    props = {**SERVER_PROPERTIES, **{k: v for k, v in WORLDS[suite].items() if k != "mode"}}
    (work / "server.properties").write_text("".join(f"{k}={v}" + chr(10) for k, v in props.items()), encoding="latin-1")
    out_dir.mkdir(parents=True, exist_ok=True)
    golden = (out_dir / f"{suite}.golden").resolve()
    mode = [WORLDS[suite]["mode"]] if "mode" in WORLDS[suite] else []
    subprocess.run([str(s.JDK8 / "bin" / "java"), "-Xmx2G", "-cp", cp, "oracle.ServerProbe", str(golden), *mode],
                   cwd=work, check=True, stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
    return hashlib.sha256(golden.read_bytes()).hexdigest()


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
    worlds = [a for a in argv if a in WORLDS]
    others = [a for a in argv if a not in WORLDS]
    first, second = {}, {}
    if others or not argv:
        cp = compile_probe()
        first.update(capture(cp, GOLDEN, others))
        second.update(capture(cp, BUILD / "rerun", others))
    if worlds or not argv:
        scp = compile_server_probe()
        for w in (worlds or list(WORLDS)):
            first[f"{w}.golden"] = capture_world(scp, GOLDEN, w)
            second[f"{w}.golden"] = capture_world(scp, BUILD / "rerun", w)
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
