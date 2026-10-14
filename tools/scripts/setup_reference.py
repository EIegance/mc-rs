#!/usr/bin/env python3
"""
Phase 0: build the deobfuscated 1.6.4 reference from the user's own Mojang downloads.

Pipeline (each stage is idempotent and verifies checksums):
  fetch     Mojang version JSON, client.jar, server.jar, libraries, natives, legacy assets
            -> vendor-private/1.6.4/
  mappings  Ornithe feather names (gen2, Tiny v2) plus raven exceptions, sparrow generic signatures
            and nests inner-class data -> vendor-private/mappings/
  tools     tiny-remapper, Vineflower, Ornithe nester/exceptor, signature-changer -> tools/bin/
  remap     official jar -> +Exceptions/Signature attributes -> named -> +InnerClasses (nests)
            -> package-private/protected widened to public (see AccessWidener.java)
            -> reference/jars/{side}-named.jar
  decompile Vineflower over net/minecraft/** only -> reference/src-pristine/{client,server}/, then
            copy to reference/src/ and apply hand-fix patches from vendor-private/patches/
  compile   javac 8 (source/target 1.7; originals are 1.6) -> reference/build/{client,server}/classes/
  verify    bytecode checks (remap round-trip, widening, recompiled vs original against an accepted baseline)

No game code is changed. The named jars differ from the originals only in names, in metadata
attributes (Exceptions, Signature, InnerClasses/EnclosingMethod) that the obfuscator stripped and that
the JVM does not use for execution, and in access flags widened to keep the original single-package
linkage working across the new packages. Run the `verify` stage to check that per-method bytecode still matches.

Usage:  python -I tools/scripts/setup_reference.py [stage ...]   (no args = all stages)
        python -I tools/scripts/setup_reference.py diffpatches     (save edits in reference/src as patches)
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VENDOR = ROOT / "vendor-private"
GAME = VENDOR / "1.6.4"
LIBS = GAME / "libraries"
NATIVES = GAME / "natives"
ASSETS = GAME / "assets"
MAPPINGS = VENDOR / "mappings"
TOOLS_BIN = ROOT / "tools" / "bin"
REF = ROOT / "reference"
JDK8 = ROOT / "tools" / "jdk" / "zulu8"

VERSION_JSON_URL = ("https://piston-meta.mojang.com/v1/packages/"
                    "b71bae449192fbbe1582ff32fb3765edf0b9b0a8/1.6.4.json")
VERSION_JSON_SHA1 = "b71bae449192fbbe1582ff32fb3765edf0b9b0a8"

ORNITHE = "https://maven.ornithemc.net/releases/net/ornithemc"
FEATHER_BUILD = "1.6.4+build.2"
MAPPING_FILES = {
    # official -> intermediary
    "calamus-intermediary-gen2-1.6.4-v2.jar":
        f"{ORNITHE}/calamus-intermediary-gen2/1.6.4/calamus-intermediary-gen2-1.6.4-v2.jar",
    # official -> intermediary -> named
    f"feather-gen2-{FEATHER_BUILD}-mergedv2.jar":
        f"{ORNITHE}/feather-gen2/{FEATHER_BUILD}/feather-gen2-{FEATHER_BUILD}-mergedv2.jar",
}
# Metadata patches keyed on official names: (jar name, url, file inside jar, extracted name)
PATCH_DATA = {
    "excs": ("raven-1.6.4+build.1.jar", f"{ORNITHE}/raven/1.6.4+build.1/raven-1.6.4+build.1.jar",
             "exceptions/mappings.excs", "raven-1.6.4.excs"),
    "sigs": ("sparrow-1.6.4+build.1.jar", f"{ORNITHE}/sparrow/1.6.4+build.1/sparrow-1.6.4+build.1.jar",
             "signatures/mappings.sigs", "sparrow-1.6.4.sigs"),
    "nests": ("nests-1.6.4+build.3.jar", f"{ORNITHE}/nests/1.6.4+build.3/nests-1.6.4+build.3.jar",
              "nests/mappings.nest", "nests-1.6.4.nest"),
}

TINY_REMAPPER = ("tiny-remapper-0.14.1-fat.jar",
                 "https://maven.fabricmc.net/net/fabricmc/tiny-remapper/0.14.1/tiny-remapper-0.14.1-fat.jar")
VINEFLOWER = ("vineflower-1.12.0.jar",
              "https://repo1.maven.org/maven2/org/vineflower/vineflower/1.12.0/vineflower-1.12.0.jar")
NESTER = ("nester-1.5.0.jar", f"{ORNITHE}/nester/1.5.0/nester-1.5.0.jar")
EXCEPTOR = ("exceptor-1.1.0.jar", f"{ORNITHE}/exceptor/1.1.0/exceptor-1.1.0.jar")
SIGCHANGER = ("signature-changer-1.0.0.jar", "https://maven.ornithemc.net/releases/io/github/gaming32/"
              "signature-changer/1.0.0/signature-changer-1.0.0.jar")
ARGPARSE4J = ("argparse4j-0.9.0.jar",
              "https://repo1.maven.org/maven2/net/sourceforge/argparse4j/argparse4j/0.9.0/argparse4j-0.9.0.jar")
ALL_TOOLS = (TINY_REMAPPER, VINEFLOWER, NESTER, EXCEPTOR, SIGCHANGER, ARGPARSE4J)

SIDES = ("client", "server")


# ---------------------------------------------------------------- helpers

def log(msg):
    print(f"[setup] {msg}", flush=True)


def sha1_of(path):
    h = hashlib.sha1()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


# a stalled server (the Ornithe maven sometimes stops answering) fails the stage instead of hanging it; rerun it
URL_TIMEOUT = 120


def download(url, dest, sha1=None):
    """Download url to dest unless it already exists with the right sha1."""
    dest = Path(dest)
    if dest.exists() and (sha1 is None or sha1_of(dest) == sha1):
        return dest
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(dest.suffix + ".part")
    with urllib.request.urlopen(url, timeout=URL_TIMEOUT) as r, open(tmp, "wb") as f:
        shutil.copyfileobj(r, f)
    if sha1 is not None:
        got = sha1_of(tmp)
        if got != sha1:
            tmp.unlink()
            raise SystemExit(f"SHA-1 mismatch for {url}: expected {sha1}, got {got}")
    os.replace(tmp, dest)
    return dest


def download_maven_verified(url, dest):
    """Maven artifacts publish a .sha1 next to the file; verify against it."""
    with urllib.request.urlopen(url + ".sha1", timeout=URL_TIMEOUT) as r:
        sha1 = r.read().decode().split()[0].strip()
    return download(url, dest, sha1)


def rules_allow(rules):
    """Mojang library rules, evaluated for Windows (OS version never matches the osx-10.5 rule)."""
    if not rules:
        return True
    allowed = False
    for rule in rules:
        os_rule = rule.get("os")
        if os_rule is None or (os_rule.get("name") == "windows" and "version" not in os_rule):
            allowed = rule["action"] == "allow"
    return allowed


def clear_dir(path):
    """Delete a directory tree. On Windows a directory that is some process's cwd cannot be removed;
    its files are still deleted and the (empty) directory is left in place."""
    for root, dirs, files in os.walk(path, topdown=False):
        for f in files:
            os.unlink(os.path.join(root, f))
        for d in dirs:
            try:
                os.rmdir(os.path.join(root, d))
            except OSError:
                pass
    try:
        os.rmdir(path)
    except OSError:
        pass


def version_json():
    path = download(VERSION_JSON_URL, GAME / "1.6.4.json", VERSION_JSON_SHA1)
    return json.loads(path.read_text())


def java(jdk, *args, **kw):
    exe = jdk / "bin" / ("java.exe" if os.name == "nt" else "java") if jdk is not None else tool_java()
    cmd = [str(exe), *map(str, args)]
    log("$ " + " ".join(cmd))
    subprocess.run(cmd, check=True, **kw)


def tool_java():
    """Java 17+ for build tools (Vineflower needs 17). MCR_TOOL_JAVA overrides; else `java` on PATH.
    The game itself is always compiled and run with JDK 8."""
    exe = os.environ.get("MCR_TOOL_JAVA") or shutil.which("java")
    if not exe:
        raise SystemExit("No Java 17+ found for build tools: set MCR_TOOL_JAVA to a java executable")
    out = subprocess.run([exe, "-version"], capture_output=True, text=True).stderr
    major = out.split('"')[1].split(".")[0] if '"' in out else "0"
    if int(major) < 17:
        raise SystemExit(f"{exe} is Java {major}; build tools need 17+ (set MCR_TOOL_JAVA)")
    return exe


def library_jars():
    """Classpath jars (no natives) in version-JSON order."""
    jars = []
    for lib in version_json()["libraries"]:
        if rules_allow(lib.get("rules")) and "natives" not in lib:
            jars.append(LIBS / lib["downloads"]["artifact"]["path"])
    return jars


# ---------------------------------------------------------------- stages

def stage_fetch():
    vj = version_json()
    for side in SIDES:
        d = vj["downloads"][side]
        log(f"{side}.jar")
        download(d["url"], GAME / f"{side}.jar", d["sha1"])

    for lib in vj["libraries"]:
        if not rules_allow(lib.get("rules")):
            continue
        dl = lib["downloads"]
        if "artifact" in dl:
            a = dl["artifact"]
            download(a["url"], LIBS / a["path"], a["sha1"])
        if "natives" in lib:
            c = dl["classifiers"][lib["natives"]["windows"]]
            jar = download(c["url"], LIBS / c["path"], c["sha1"])
            excludes = tuple(lib.get("extract", {}).get("exclude", []))
            NATIVES.mkdir(parents=True, exist_ok=True)
            with zipfile.ZipFile(jar) as z:
                for name in z.namelist():
                    if not name.endswith("/") and not name.startswith(excludes):
                        (NATIVES / name).parent.mkdir(parents=True, exist_ok=True)
                        (NATIVES / name).write_bytes(z.read(name))
    log(f"libraries ok ({len(library_jars())} jars), natives -> {NATIVES}")

    # Legacy assets: 1.6.4 reads a flat directory tree, which launchers build as assets/virtual/legacy.
    ai = vj["assetIndex"]
    index = json.loads(download(ai["url"], ASSETS / "indexes" / "legacy.json", ai["sha1"]).read_text())
    virtual = ASSETS / "virtual" / "legacy"
    objects = index["objects"]
    for i, (name, obj) in enumerate(sorted(objects.items()), 1):
        h = obj["hash"]
        blob = download(f"https://resources.download.minecraft.net/{h[:2]}/{h}",
                        ASSETS / "objects" / h[:2] / h, h)
        target = virtual / name
        if not target.exists():
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(blob, target)
        if i % 250 == 0 or i == len(objects):
            log(f"assets {i}/{len(objects)}")


def stage_mappings():
    for name, url in MAPPING_FILES.items():
        jar = download_maven_verified(url, MAPPINGS / name)
        with zipfile.ZipFile(jar) as z:
            (MAPPINGS / (jar.stem + ".tiny")).write_bytes(z.read("mappings/mappings.tiny"))
    for jar_name, url, inner, out_name in PATCH_DATA.values():
        jar = download_maven_verified(url, MAPPINGS / jar_name)
        with zipfile.ZipFile(jar) as z:
            (MAPPINGS / out_name).write_bytes(z.read(inner))
    fix_sigs(MAPPINGS / PATCH_DATA["sigs"][3])
    log(f"mappings -> {MAPPINGS}")


# sparrow 1.6.4+build.1 refers to a few classes by stale feather names instead of official names.
SIGS_FIXUPS = {
    "net/minecraft/world/saved/SavedData": "all",
    "net/minecraft/entity/XpOrbEntity": "oa",
    "net/minecraft/client/resource/metadata/TextureResourceMetadata": "bkw",
}


def fix_sigs(path):
    text = path.read_text()
    for stale, official in SIGS_FIXUPS.items():
        text = text.replace(f"L{stale};", f"L{official};").replace(f"L{stale}<", f"L{official}<")
    path.write_text(text)
    # Every class a signature mentions must exist (official names, or the few unobfuscated ones).
    import re
    official = set(read_tiny(feather_tiny())[0])
    jar_classes = set()
    for side in SIDES:
        with zipfile.ZipFile(GAME / f"{side}.jar") as z:
            jar_classes |= {n[:-6] for n in z.namelist() if n.endswith(".class")}
    unknown = {c for c in re.findall(r"L([\w/$]+)[;<]", text)
               if ("/" not in c or c.startswith("net/minecraft/")) and c not in official and c not in jar_classes}
    if unknown:
        raise SystemExit(f"sigs file references unknown classes (add to SIGS_FIXUPS): {sorted(unknown)}")


def stage_tools():
    for name, url in ALL_TOOLS:
        download_maven_verified(url, TOOLS_BIN / name)
    log(f"tools -> {TOOLS_BIN}")


def feather_tiny():
    return MAPPINGS / f"feather-gen2-{FEATHER_BUILD}-mergedv2.tiny"


def tool_cp(*tools):
    # The tiny-remapper fat jar bundles ASM, which the Ornithe tools need but do not declare.
    return os.pathsep.join(str(TOOLS_BIN / t[0]) for t in (*tools, TINY_REMAPPER))


def read_tiny(path, src="official", dst="named"):
    """Parse Tiny v2 into ({cls: cls}, {(cls, name, desc): name}) keyed on the src namespace."""
    classes, methods = {}, {}
    with open(path, encoding="utf-8") as f:
        header = f.readline().rstrip("\n").split("\t")
        ns = header[3:]
        si, di = ns.index(src), ns.index(dst)
        owner = None
        for line in f:
            p = line.rstrip("\n").split("\t")
            if p[0] == "c":
                owner = p[1 + si]
                classes[owner] = p[1 + di] or owner
            elif len(p) > 1 and p[0] == "" and p[1] == "m" and owner is not None:
                # \tm\t<desc in first namespace>\t<names...>
                if si != 0:
                    raise ValueError("method descriptors are only keyed on the first namespace")
                methods[(owner, p[3 + si], p[2])] = p[3 + di] or p[3 + si]
    return classes, methods


def remap_desc(desc, classes):
    out, i = [], 0
    while i < len(desc):
        c = desc[i]
        if c == "L":
            j = desc.index(";", i)
            out.append("L" + classes.get(desc[i + 1:j], desc[i + 1:j]) + ";")
            i = j + 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def translate_nests(src, dst):
    """Rewrite an official-namespace nests file into the named namespace.

    Columns: class, enclosing class, enclosing method name, enclosing method desc, inner name, access.
    The inner name is an index for anonymous/local classes (kept as is) or an obfuscated simple name.
    Feather names member classes Outer__Inner, so the named simple name is the part after the last "__"."""
    classes, methods = read_tiny(feather_tiny())
    lines = []
    for raw in src.read_text().splitlines():
        if not raw.strip():
            continue
        cls, outer, mname, mdesc, inner, access = raw.split("\t")
        if mname:
            mname = methods.get((outer, mname, mdesc), mname)
            mdesc = remap_desc(mdesc, classes)
        named_cls = classes.get(cls, cls)
        if inner and not inner.isdigit():
            inner = named_cls.rsplit("__", 1)[1] if "__" in named_cls else named_cls.rsplit("/", 1)[-1]
        lines.append("\t".join((named_cls, classes.get(outer, outer), mname, mdesc, inner, access)))
    dst.write_text("\n".join(lines) + "\n")


def stage_remap():
    out = REF / "jars"
    out.mkdir(parents=True, exist_ok=True)
    excs, sigs, nests = (MAPPINGS / PATCH_DATA[k][3] for k in ("excs", "sigs", "nests"))
    named_nests = out / "nests-named.nest"
    translate_nests(nests, named_nests)
    for side in SIDES:
        patched = out / f"{side}-official-patched.jar"
        flat = out / f"{side}-named-flat.jar"
        dst = out / f"{side}-named.jar"
        for p in (patched, flat, dst):
            if p.exists():
                p.unlink()
        # 1. Restore stripped metadata on the official jar (in place on a copy).
        shutil.copyfile(GAME / f"{side}.jar", patched)
        java(None, "-cp", tool_cp(EXCEPTOR), "net.ornithemc.exceptor.Main", "apply", patched, excs)
        java(None, "-cp", tool_cp(SIGCHANGER, ARGPARSE4J),
             "io.github.gaming32.signaturechanger.cli.SignatureChangerCli", "apply", sigs, patched)
        # 2. official -> named. tiny-remapper: <input> <output> <mappings> <from> <to> [classpath...]
        java(JDK8, "-jar", TOOLS_BIN / TINY_REMAPPER[0],
             patched, flat, feather_tiny(), "official", "named",
             *library_jars(), "--renameinvalidlocals", "--rebuildsourcefilenames")
        # 3. Nest inner/anonymous classes (adds InnerClasses/EnclosingMethod, renames Outer__X -> Outer$X).
        nested = out / f"{side}-named-nested.jar"
        if nested.exists():
            nested.unlink()
        java(None, "-cp", tool_cp(NESTER), "net.ornithemc.nester.Main", "--nestJar", flat, nested, named_nests)
        # 4. Widen package-private/protected to public: classes now span packages (see AccessWidener).
        java(JDK8, "-cp", bytecode_tools_cp(), "AccessWidener", nested, dst, "net/minecraft/")


def stage_decompile():
    for side in SIDES:
        named = REF / "jars" / f"{side}-named.jar"
        mc_only = REF / "jars" / f"{side}-named-mc.jar"
        res_dir = REF / "resources" / side
        # The server jar bundles its libraries; decompile only Minecraft code. Non-class, non-META-INF
        # entries are kept as resources (the few bundled-library resources are harmless).
        if res_dir.exists():
            clear_dir(res_dir)
        with zipfile.ZipFile(named) as zin, zipfile.ZipFile(mc_only, "w", zipfile.ZIP_DEFLATED) as zout:
            for info in zin.infolist():
                if info.is_dir():
                    continue
                if info.filename.endswith(".class"):
                    if info.filename.startswith("net/minecraft/"):
                        zout.writestr(info, zin.read(info))
                elif not info.filename.startswith("META-INF/"):
                    target = res_dir / info.filename
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(zin.read(info))
        pristine = REF / "src-pristine" / side
        if pristine.exists():
            clear_dir(pristine)
        pristine.mkdir(parents=True, exist_ok=True)
        libs = [f"-e={p}" for p in library_jars()]
        # Pattern matching / switch expressions are off: the output must compile as Java 7.
        java(None, "-Xmx3G", "-jar", TOOLS_BIN / VINEFLOWER[0],
             "--decompile-generics=1", "--remove-bridge=1", "--remove-synthetic=1",
             "--ascii-strings=1", "--indent-string=    ", "--log-level=warn",
             "--verify-merges=1", "--include-classpath=1", "--explicit-generics=1",
             "--pattern-matching=0", "--decompile-switch-expressions=0",
             *libs, mc_only, pristine)
        n = sum(1 for _ in pristine.rglob("*.java"))
        log(f"{side}: {n} java files -> {pristine}")
        src = REF / "src" / side
        if src.exists():
            clear_dir(src)
        shutil.copytree(pristine, src, dirs_exist_ok=True)
        applied = apply_patches(PATCHES / side, src)
        log(f"{side}: applied {applied} patches -> {src}")


# ---------------------------------------------------------------- source patches
# Decompiled sources need small hand fixes to recompile. Edit reference/src/<side>, then run the
# `diffpatches` stage to store one unified diff per changed file under PATCHES/<side>/. Patches hold
# fragments of decompiled code, so they live in gitignored vendor-private/ (CLAUDE.md rule 3).

PATCHES = VENDOR / "patches"


def _read_lines(path):
    with open(path, encoding="utf-8", newline="") as f:
        return f.read().splitlines(keepends=True)


def stage_diffpatches():
    import difflib
    for side in SIDES:
        pristine, src, out = REF / "src-pristine" / side, REF / "src" / side, PATCHES / side
        if out.exists():
            clear_dir(out)
        count = 0
        for f in sorted(src.rglob("*.java")):
            rel = f.relative_to(src).as_posix()
            orig = pristine / rel
            a = _read_lines(orig) if orig.exists() else []
            b = _read_lines(f)
            if a == b:
                continue
            diff = list(difflib.unified_diff(a, b, f"a/{rel}", f"b/{rel}", n=3))
            target = out / (rel + ".patch")
            target.parent.mkdir(parents=True, exist_ok=True)
            with open(target, "w", encoding="utf-8", newline="") as fh:
                for line in diff:
                    fh.write(line if line.endswith("\n") else line + "\n\\ No newline at end of file\n")
            count += 1
        for f in sorted(pristine.rglob("*.java")):
            if not (src / f.relative_to(pristine)).exists():
                raise SystemExit(f"{side}: {f.relative_to(pristine)} was deleted; patches cannot express that")
        log(f"{side}: {count} patches -> {out}")


def apply_patches(patch_dir, src):
    """Apply unified diffs written by stage_diffpatches. Context must match exactly."""
    if not patch_dir.exists():
        return 0
    count = 0
    for p in sorted(patch_dir.rglob("*.patch")):
        rel = p.relative_to(patch_dir).as_posix()[:-len(".patch")]
        target = src / rel
        old = _read_lines(target) if target.exists() else []
        new, pos = [], 0
        lines = _read_lines(p)
        i = 2  # skip ---/+++ headers
        while i < len(lines):
            header = lines[i]
            if not header.startswith("@@"):
                raise SystemExit(f"{p}: malformed hunk header {header!r}")
            start = int(header.split()[1].split(",")[0][1:])
            start = max(start - 1, 0) if ",0" not in header.split()[1] else start
            new.extend(old[pos:start])
            pos = start
            i += 1
            while i < len(lines) and not lines[i].startswith("@@"):
                tag, body = lines[i][0], lines[i][1:]
                if i + 1 < len(lines) and lines[i + 1].startswith("\\ No newline"):
                    body = body.rstrip("\n")
                    i += 1
                if tag in " -":
                    if pos >= len(old) or old[pos] != body:
                        raise SystemExit(f"{p}: context mismatch at line {pos + 1} of {rel}")
                    pos += 1
                if tag in " +":
                    if tag == "+":
                        new.append(body)
                    else:
                        new.append(old[pos - 1])
                i += 1
        new.extend(old[pos:])
        target.parent.mkdir(parents=True, exist_ok=True)
        with open(target, "w", encoding="utf-8", newline="") as fh:
            fh.writelines(new)
        count += 1
    return count


def stage_compile():
    """Recompile the decompiled sources with JDK 8. Source/target 1.7, not 1.6 like the originals:
    Vineflower emits diamond operators. 1.7 keeps pre-Java-8 generic inference (see DECISIONS.md)."""
    javac = JDK8 / "bin" / ("javac.exe" if os.name == "nt" else "javac")
    cp = os.pathsep.join(map(str, library_jars()))
    failed = []
    for side in SIDES:
        src = REF / "src" / side
        out = REF / "build" / side / "classes"
        if out.exists():
            clear_dir(out)
        out.mkdir(parents=True, exist_ok=True)
        argfile = REF / "build" / side / "sources.txt"
        argfile.write_text("\n".join('"' + str(f).replace("\\", "/") + '"' for f in sorted(src.rglob("*.java"))))
        log_file = REF / "build" / side / "javac.log"
        cmd = [str(javac), "-source", "1.7", "-target", "1.7", "-encoding", "UTF-8", "-nowarn",
               "-Xlint:-options", "-proc:none", "-Xmaxerrs", "100000", "-J-Xmx3G",
               "-cp", cp, "-d", str(out), f"@{argfile}"]
        log(f"javac {side} -> {out} (log: {log_file})")
        with open(log_file, "w") as lf:
            rc = subprocess.run(cmd, stdout=lf, stderr=subprocess.STDOUT).returncode
        errors = sum(1 for line in open(log_file) if ": error:" in line)
        log(f"{side}: javac exit {rc}, {errors} errors")
        if rc != 0:
            failed.append(side)
    if failed:
        raise SystemExit(f"compile failed for: {', '.join(failed)}")


def bytecode_tools_cp():
    """Compile tools/bytecode-tools (our ASM helpers) with JDK 8; return their classpath."""
    src_dir = ROOT / "tools" / "bytecode-tools" / "src"
    out_dir = ROOT / "tools" / "bytecode-tools" / "build"
    out_dir.mkdir(parents=True, exist_ok=True)
    javac = JDK8 / "bin" / ("javac.exe" if os.name == "nt" else "javac")
    asm = TOOLS_BIN / TINY_REMAPPER[0]
    subprocess.run([str(javac), "-nowarn", "-cp", str(asm), "-d", str(out_dir),
                    *map(str, src_dir.glob("*.java"))], check=True)
    return os.pathsep.join((str(out_dir), str(asm)))


def stage_verify():
    """1. remap round-trip: named-flat -> official must equal Mojang's jar instruction for instruction.
       2. access widening: named vs named-nested must differ only in access flags.
       3. recompiled classes vs the named jar: report how far decompile+recompile is from identical."""
    cp = bytecode_tools_cp()
    asm = TOOLS_BIN / TINY_REMAPPER[0]
    reports = REF / "verify"
    reports.mkdir(parents=True, exist_ok=True)
    ok = True
    for side in SIDES:
        back = REF / "jars" / f"{side}-roundtrip-official.jar"
        if back.exists():
            back.unlink()
        java(JDK8, "-jar", asm, REF / "jars" / f"{side}-named-flat.jar", back, feather_tiny(),
             "named", "official", *library_jars())
        log(f"{side}: remap round-trip vs original (all classes)")
        rc = subprocess.run([str(JDK8 / "bin" / "java"), "-cp", cp, "BytecodeDiff", str(GAME / f"{side}.jar"),
                             str(back), "", str(reports / f"{side}-roundtrip.txt")]).returncode
        if rc != 0:
            ok = False
            log(f"{side}: ROUND-TRIP MISMATCH, see {reports / f'{side}-roundtrip.txt'}")
        log(f"{side}: access widening changed nothing but access flags")
        rc = subprocess.run([str(JDK8 / "bin" / "java"), "-cp", cp, "BytecodeDiff", "--ignore-access",
                             str(REF / "jars" / f"{side}-named-nested.jar"), str(REF / "jars" / f"{side}-named.jar"),
                             "", str(reports / f"{side}-widen.txt")]).returncode
        if rc != 0:
            ok = False
            log(f"{side}: WIDENING CHANGED MORE THAN ACCESS, see {reports / f'{side}-widen.txt'}")
        classes = REF / "build" / side / "classes"
        if not classes.exists():
            ok = False
            log(f"{side}: no compiled classes; run the compile stage")
            continue
        log(f"{side}: recompiled vs named original (net/minecraft/)")
        report = reports / f"{side}-recompiled.txt"
        subprocess.run([str(JDK8 / "bin" / "java"), "-cp", cp, "BytecodeDiff",
                        str(REF / "jars" / f"{side}-named.jar"), str(classes), "net/minecraft/", str(report)])
        new = recompiled_findings(report) - read_baseline(side)
        if new:
            ok = False
            log(f"{side}: {len(new)} NEW differences vs the accepted baseline (review, then `acceptverify`):")
            for line in sorted(new)[:40]:
                log("    " + line)
    if not ok:
        raise SystemExit("verify failed")


# Accepted recompiled-vs-original differences. Holds only deobfuscated (feather) names, kept beside the patches.
BASELINE = VENDOR / "verify-baseline"
GATED = ("OPS ", "MISSING ", "EXTRA ", "FIELDS ", "FIELDREF ")


def recompiled_findings(report):
    """Gated findings from a BytecodeDiff report. Flow-only diffs are not gated (DECISIONS D9)."""
    with open(report, encoding="utf-8") as f:
        return {line.rstrip("\n") for line in f if line.startswith(GATED)}


def read_baseline(side):
    path = BASELINE / f"{side}.txt"
    return set(path.read_text(encoding="utf-8").splitlines()) if path.exists() else set()


def stage_acceptverify():
    """Record the current recompiled findings as the accepted baseline. Only after reviewing every new entry."""
    BASELINE.mkdir(parents=True, exist_ok=True)
    for side in SIDES:
        findings = recompiled_findings(REF / "verify" / f"{side}-recompiled.txt")
        added = findings - read_baseline(side)
        (BASELINE / f"{side}.txt").write_text("\n".join(sorted(findings)) + "\n", encoding="utf-8")
        log(f"{side}: baseline = {len(findings)} findings ({len(added)} newly accepted)")


STAGES = {
    "fetch": stage_fetch,
    "mappings": stage_mappings,
    "tools": stage_tools,
    "remap": stage_remap,
    "decompile": stage_decompile,
    "compile": stage_compile,
    "verify": stage_verify,
}
# Not part of the default run: save hand edits in reference/src as patches; accept reviewed verify findings.
EXTRA_STAGES = {"diffpatches": stage_diffpatches, "acceptverify": stage_acceptverify}


def main(argv):
    if not (JDK8 / "bin").exists():
        raise SystemExit(f"JDK 8 not found at {JDK8}")
    stages = {**STAGES, **EXTRA_STAGES}
    selected = argv or list(STAGES)
    for name in selected:
        if name not in stages:
            raise SystemExit(f"unknown stage {name!r}; choose from {', '.join(stages)}")
    for name in selected:
        log(f"=== {name} ===")
        stages[name]()
    log("done")


if __name__ == "__main__":
    main(sys.argv[1:])
