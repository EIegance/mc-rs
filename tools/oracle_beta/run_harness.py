#!/usr/bin/env python3
"""
WG-BETA-0: run the Beta 1.7.3 generator harness (tools/oracle_beta/src/Beta173Harness.java) and write the goldens.

The harness is compiled against the NAMED jar (reference/beta173/jars/client-named.jar), remapped back to official names with
tiny-remapper and run against Mojang's ORIGINAL client.jar (the method of oracle/, DECISIONS D30), twice, in separate JVMs; the
two outputs must be byte-identical (the determinism check) before the goldens are stored. The goldens (9 files, ~25 MB: 3 seeds x
raw / populated / light, 8 x 8 chunks around the origin) go to oracle/golden/beta173/ with a MANIFEST.sha256; they are
git-ignored Mojang-derived data that stays on the machine that made them (never copied off a VM, never committed).

    python -I tools/oracle_beta/run_harness.py [--ref DIR] [--tools DIR] [--jdk17 DIR] [--jdk8 DIR] [--golden DIR]
                                               [--work DIR] [--seeds 42,8675309,-4172144997902289642] [--no-store]
Prints one line per file (sha256) and, last, `BETA173 GOLDENS OK` (or `BETA173 GOLDENS FAILED: ...`).
"""
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
DEFAULT_SEEDS = "42,8675309,-4172144997902289642"


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run(cmd, **kw):
    print("$ " + " ".join(map(str, cmd)), flush=True)
    subprocess.run([str(c) for c in cmd], check=True, **kw)


def exe(jdk, name):
    return Path(jdk) / "bin" / (name + (".exe" if os.name == "nt" else ""))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ref", default=str(ROOT / "reference" / "beta173"))
    ap.add_argument("--tools", default=str(ROOT / "tools" / "bin"))
    ap.add_argument("--jdk17", default=str(ROOT / "tools" / "jdk" / "zulu17"))
    ap.add_argument("--jdk8", default=str(ROOT / "tools" / "jdk" / "zulu8"))
    ap.add_argument("--golden", default=str(ROOT / "oracle" / "golden" / "beta173"))
    ap.add_argument("--work", default=str(ROOT / "oracle" / "build" / "beta173"))
    ap.add_argument("--seeds", default=DEFAULT_SEEDS)
    ap.add_argument("--no-store", action="store_true", help="only the determinism check, store nothing")
    a = ap.parse_args()
    ref, work = Path(a.ref), Path(a.work)
    client, named = ref / "jars" / "client.jar", ref / "jars" / "client-named.jar"
    tiny = ref / "jars" / "feather-merged.tiny"
    for p in (client, named, tiny):
        if not p.exists():
            print(f"BETA173 GOLDENS FAILED: {p} missing (run tools/oracle_beta/fetch_reference.py)")
            return 1
    seeds = a.seeds.split(",")
    if work.exists():
        shutil.rmtree(work)
    classes = work / "classes"
    classes.mkdir(parents=True)

    # compile against the named jar, jar it, remap named -> official
    run([exe(a.jdk8, "javac"), "-nowarn", "-source", "1.7", "-target", "1.7", "-cp", named, "-d", classes,
         HERE / "src" / "Beta173Harness.java"])
    named_jar, off_jar = work / "harness-named.jar", work / "harness-official.jar"
    run([exe(a.jdk8, "jar"), "cf", named_jar, "-C", classes, "."])
    run([exe(a.jdk17, "java"), "-jar", Path(a.tools) / "tiny-remapper-0.14.1-fat.jar", named_jar, off_jar, tiny, "named", "official",
         named])

    # two runs against the ORIGINAL jar
    outs = []
    for n in ("a", "b"):
        out = work / f"run-{n}"
        run([exe(a.jdk8, "java"), "-Xmx2G", "-cp", os.pathsep.join([str(client), str(off_jar)]), "Beta173Harness", out, *seeds])
        outs.append(out)
    files = sorted(p.name for p in outs[0].iterdir())
    if files != sorted(p.name for p in outs[1].iterdir()) or len(files) != 3 * len(seeds):
        print(f"BETA173 GOLDENS FAILED: file lists differ or wrong count: {files}")
        return 1
    lines = []
    for f in files:
        ha, hb = sha256(outs[0] / f), sha256(outs[1] / f)
        if ha != hb:
            print(f"BETA173 GOLDENS FAILED: {f} differs between two runs ({ha} vs {hb})")
            return 1
        lines.append(f"{ha}  {f}")
        print(f"{ha}  {f}  {(outs[0] / f).stat().st_size} bytes")
    if not a.no_store:
        gold = Path(a.golden)
        gold.mkdir(parents=True, exist_ok=True)
        for f in files:
            shutil.copyfile(outs[0] / f, gold / f)
        (gold / "MANIFEST.sha256").write_text("\n".join(lines) + "\n")
        print(f"stored in {gold}")
    print("BETA173 GOLDENS OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
