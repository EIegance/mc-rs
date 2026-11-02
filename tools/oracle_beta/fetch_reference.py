#!/usr/bin/env python3
"""
WG-BETA-0: build the deobfuscated Beta 1.7.3 reference (read-only, never committed) from Mojang's own jar.

  fetch      piston-meta version manifest -> b1.7.3.json -> downloads.client.url (sha1 checked) -> <ref>/jars/client.jar
             (Mojang's manifest lists NO server jar for b1.7.3; the client jar holds the whole generator and World code.)
  mappings   Ornithe feather b1.7.3-client+build.26, the mergedv2 jar (tiny v2: official -> intermediary -> named). Feather is
             licensed CC0-1.0 (OrnitheMC/feather-mappings LICENSE).
  remap      tiny-remapper (the repo's tools/bin copy), official -> named -> <ref>/jars/client-named.jar
  decompile  Vineflower -> <ref>/src/ (for reading only)

<ref> defaults to <repo>/reference/beta173 (git-ignored, with *.jar / *.class); Mojang code is never committed.
Only Mojang hosts and maven.ornithemc.net are contacted. Idempotent: finished stages are skipped.

    python -I tools/oracle_beta/fetch_reference.py [--ref DIR] [--tools DIR] [--java JAVA17] [--java8 JAVA8]
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VERSION = "b1.7.3"
MANIFEST_URL = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
ORNITHE = "https://maven.ornithemc.net/releases/net/ornithemc"
FEATHER_BUILD = 26
ALLOWED_HOSTS = {"piston-meta.mojang.com", "piston-data.mojang.com", "launcher.mojang.com", "maven.ornithemc.net"}
TIMEOUT = 120


def log(msg):
    print(f"[beta173] {msg}", flush=True)


def sha1_of(path):
    h = hashlib.sha1()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def get(url):
    host = urllib.parse.urlparse(url).hostname
    if host not in ALLOWED_HOSTS:
        raise SystemExit(f"refusing to contact {host}")
    with urllib.request.urlopen(url, timeout=TIMEOUT) as r:
        return r.read()


def download(url, dest, sha1=None):
    dest = Path(dest)
    if dest.exists() and (sha1 is None or sha1_of(dest) == sha1):
        return dest
    dest.parent.mkdir(parents=True, exist_ok=True)
    data = get(url)
    tmp = dest.with_suffix(dest.suffix + ".part")
    tmp.write_bytes(data)
    if sha1 is not None and sha1_of(tmp) != sha1:
        tmp.unlink()
        raise SystemExit(f"SHA-1 mismatch for {url}")
    os.replace(tmp, dest)
    return dest


def maven_verified(url, dest):
    sha1 = get(url + ".sha1").decode().split()[0].strip()
    return download(url, dest, sha1)


def run(java, *args):
    cmd = [str(java), *map(str, args)]
    log("$ " + " ".join(cmd))
    subprocess.run(cmd, check=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ref", default=str(ROOT / "reference" / "beta173"))
    ap.add_argument("--tools", default=str(ROOT / "tools" / "bin"))
    ap.add_argument("--java", default=os.environ.get("MCR_TOOL_JAVA") or shutil.which("java"))
    ap.add_argument("--java8", default=None, help="unused; reserved")
    a = ap.parse_args()
    ref, tools = Path(a.ref), Path(a.tools)
    if not a.java:
        raise SystemExit("no Java 17+ (use --java or MCR_TOOL_JAVA)")
    jars = ref / "jars"
    jars.mkdir(parents=True, exist_ok=True)

    # fetch
    client = jars / "client.jar"
    if not client.exists():
        listing = json.loads(get(MANIFEST_URL))
        ent = next(v for v in listing["versions"] if v["id"] == VERSION)
        vj_bytes = get(ent["url"])
        if hashlib.sha1(vj_bytes).hexdigest() != ent["sha1"]:
            raise SystemExit("version json sha1 mismatch")
        vj = json.loads(vj_bytes)
        (jars / f"{VERSION}.json").write_bytes(vj_bytes)
        info = vj["downloads"]["client"]
        log(f"downloading {VERSION} client.jar ({info['size']} bytes)")
        download(info["url"], client, info["sha1"])
    log(f"client.jar sha1 {sha1_of(client)}")

    # mappings
    fea = maven_verified(f"{ORNITHE}/feather/{VERSION}-client%2Bbuild.{FEATHER_BUILD}/feather-{VERSION}-client%2Bbuild.{FEATHER_BUILD}-mergedv2.jar",
                         jars / f"feather-mergedv2-build{FEATHER_BUILD}.jar")
    tiny = jars / "feather-merged.tiny"
    if not tiny.exists():
        with zipfile.ZipFile(fea) as z:
            tiny.write_bytes(z.read("mappings/mappings.tiny"))
    log("mapping header: " + tiny.read_text(encoding="utf-8").splitlines()[0])

    # remap official -> named
    named = jars / "client-named.jar"
    if not named.exists():
        run(a.java, "-jar", tools / "tiny-remapper-0.14.1-fat.jar", client, named, tiny, "official", "named",
            "--renameinvalidlocals", "--rebuildsourcefilenames")

    # decompile
    src = ref / "src"
    if not src.exists() or not any(src.rglob("*.java")):
        src.mkdir(parents=True, exist_ok=True)
        run(a.java, "-Xmx3G", "-jar", tools / "vineflower-1.12.0.jar", "--decompile-generics=1", "--remove-bridge=1",
            "--remove-synthetic=1", "--ascii-strings=1", "--indent-string=    ", "--log-level=warn", named, src)
    log(f"{sum(1 for _ in src.rglob('*.java'))} java files in {src}")


if __name__ == "__main__":
    sys.exit(main())
