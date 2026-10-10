"""Bisect which recompiled top-level class causes GL errors, by mixing recompiled classes into the named jar.

A top-level class always moves together with its nested/anonymous classes (their numbering differs between
builds). Each trial: build hybrid classes dir, launch client into the running server, count GL errors.
Usage: bisect_gl.py [package-prefix]   (needs a running recompiled server logging to run/server.log)
"""
import os
import re
import shutil
import subprocess
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import setup_reference as s  # noqa: E402

SCRATCH = ROOT / "run" / "bisect"
NAMED = s.REF / "jars" / "client-named.jar"
RECOMP = s.REF / "build" / "client" / "classes"
SERVER_LOG = ROOT / "run" / "server.log"  # pass the running server's log
prefix = sys.argv[1] if len(sys.argv) > 1 else "net/minecraft/"

named_classes = {}
with zipfile.ZipFile(NAMED) as z:
    for n in z.namelist():
        if n.endswith(".class"):
            named_classes[n] = z.read(n)
recomp_classes = {p.relative_to(RECOMP).as_posix(): p.read_bytes() for p in RECOMP.rglob("*.class")}


def top(name):
    return name.split("$", 1)[0].removesuffix(".class")


tops = sorted({top(n) for n in recomp_classes if n.startswith(prefix)})
print(f"{len(tops)} candidate top-level classes under {prefix}", flush=True)
trial_no = 0


def trial(swap):
    """Return number of GL errors with the given top-level classes taken from the recompiled build."""
    global trial_no
    trial_no += 1
    swap = set(swap)
    d = SCRATCH / "classes"
    if d.exists():
        shutil.rmtree(d)
    for n, b in named_classes.items():
        if top(n) in swap:
            continue
        (d / n).parent.mkdir(parents=True, exist_ok=True)
        (d / n).write_bytes(b)
    for n, b in recomp_classes.items():
        if top(n) in swap:
            (d / n).parent.mkdir(parents=True, exist_ok=True)
            (d / n).write_bytes(b)
    user = f"Bisect{trial_no}"
    game_dir = ROOT / "run" / "client-bisect"
    game_dir.mkdir(parents=True, exist_ok=True)
    log = SCRATCH / f"trial{trial_no}.log"
    cp = os.pathsep.join([str(d), str(s.REF / "resources" / "client"), *map(str, s.library_jars())])
    cmd = [str(s.JDK8 / "bin" / "java.exe"), "-Xmx1G", f"-Djava.library.path={s.NATIVES}", "-cp", cp,
           "net.minecraft.client.main.Main", "--username", user, "--session", "-", "--version", "1.6.4",
           "--gameDir", str(game_dir), "--assetsDir", str(s.ASSETS / "virtual" / "legacy"),
           "--server", "localhost", "--port", "25565"]
    with open(log, "w") as lf:
        proc = subprocess.Popen(cmd, stdout=lf, stderr=subprocess.STDOUT, cwd=game_dir)
    joined = False
    for _ in range(120):
        time.sleep(1)
        if f"{user} joined the game" in SERVER_LOG.read_text(errors="replace"):
            joined = True
            break
        if proc.poll() is not None:
            break
    if joined:
        time.sleep(12)
    proc.kill()
    proc.wait()
    errors = log.read_text(errors="replace").count("GL ERROR")
    crashed = "Exception in thread" in log.read_text(errors="replace") or not joined
    print(f"trial {trial_no}: {len(swap)} recompiled classes -> {errors} GL errors"
          f"{' (DID NOT JOIN / CRASHED)' if crashed else ''}", flush=True)
    return errors, crashed


SCRATCH.mkdir(exist_ok=True)
base, _ = trial([])
full, _ = trial(tops)
if base != 0 or full == 0:
    sys.exit(f"cannot bisect: baseline {base} errors, full recompiled {full} errors")
cands = tops
while len(cands) > 1:
    half = cands[: len(cands) // 2]
    errors, crashed = trial(half)
    if crashed:
        sys.exit(f"trial crashed; remaining candidates: {cands}")
    cands = half if errors > 0 else cands[len(cands) // 2:]
print("CULPRIT:", cands[0])
