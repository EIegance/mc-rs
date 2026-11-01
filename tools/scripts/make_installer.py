#!/usr/bin/env python3
"""
make_installer.py - the setup programs of Minecraft 1.6.4 RS (INST-4), made from the finished suite folder dist/suite-<version>-<commit8>/.

- offline installer  dist/Minecraft-1.6.4-RS-Setup-<version>.exe       mc-installer.exe + a zip of the suite folder + a 32-byte trailer
- web setup          dist/Minecraft-1.6.4-RS-WebSetup-<version>.exe    mc-installer.exe itself (it downloads the suite from the update host);
                     also copied to <suite folder>/setup.exe, which the Server Manager's "Publish" puts in its store for /setup.exe

Trailer (crates/installer/src/payload.rs): MAGIC (16 bytes) | zip offset (u64 LE) | zip length (u64 LE). The zip holds manifest.json,
manifest.sig and files/<sha256>; nothing in it is trusted by the installer (signature and every hash are checked there).
The offline installer contains Mojang files (like the personal zip): personal use only, never share.

Usage: python -I tools/scripts/make_installer.py <mc-installer.exe> <suite folder> <version> [--dist DIR]
"""
import argparse
import shutil
import struct
import sys
import tempfile
import zipfile
from pathlib import Path

MAGIC = b"MCRS-SUITE-PAY\x01\0"
assert len(MAGIC) == 16


def offline_name(version):
    return f"Minecraft-1.6.4-RS-Setup-{version}.exe"


def web_name(version):
    return f"Minecraft-1.6.4-RS-WebSetup-{version}.exe"


def _zip_suite(suite_dir, zip_path):
    suite_dir = Path(suite_dir)
    names = ["manifest.json", "manifest.sig"]
    for n in names:
        if not (suite_dir / n).is_file():
            raise SystemExit(f"make_installer: {suite_dir / n} is missing (is this a suite folder?)")
    blobs = sorted(p for p in (suite_dir / "files").iterdir() if p.is_file())
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as z:
        for n in names:
            z.write(suite_dir / n, n)
        for b in blobs:
            z.write(b, f"files/{b.name}")
    return len(blobs)


def build_offline(setup_exe, suite_dir, out):
    """setup_exe + zip + trailer -> out. Returns the number of blobs packed."""
    setup_exe, out = Path(setup_exe), Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        zp = Path(tmp) / "suite.zip"
        n = _zip_suite(suite_dir, zp)
        offset = setup_exe.stat().st_size
        length = zp.stat().st_size
        part = out.with_suffix(".exe.part")
        with open(part, "wb") as dst:
            with open(setup_exe, "rb") as f:
                shutil.copyfileobj(f, dst, 1 << 20)
            with open(zp, "rb") as f:
                shutil.copyfileobj(f, dst, 1 << 20)
            dst.write(MAGIC + struct.pack("<QQ", offset, length))
        part.replace(out)
    return n


def read_trailer(exe):
    """(offset, length) of the appended zip, or None (a web setup)."""
    with open(exe, "rb") as f:
        f.seek(0, 2)
        size = f.tell()
        if size < 32:
            return None
        f.seek(size - 32)
        t = f.read(32)
    if t[:16] != MAGIC:
        return None
    offset, length = struct.unpack("<QQ", t[16:])
    return (offset, length) if length > 0 and offset + length == size - 32 else None


def package_installers(setup_exe, suite_dir, version, dist, label="personal"):
    """Writes the offline installer and the web setup (and suite_dir/setup.exe). Returns (offline path, web path, problem or None)."""
    setup_exe, suite_dir, dist = Path(setup_exe), Path(suite_dir), Path(dist)
    if not setup_exe.is_file():
        problem = f"NO INSTALLER: {setup_exe} was not built (cargo build -p installer)."
        print(f"[{label}] {problem}", file=sys.stderr)
        return None, None, problem
    dist.mkdir(parents=True, exist_ok=True)
    web = dist / web_name(version)
    shutil.copyfile(setup_exe, web)
    shutil.copyfile(setup_exe, suite_dir / "setup.exe")
    off = dist / offline_name(version)
    n = build_offline(setup_exe, suite_dir, off)
    print(f"[{label}] {off} ({off.stat().st_size // (1 << 20)} MB, {n} files) - the offline installer, personal use only, do not share")
    print(f"[{label}] {web} ({web.stat().st_size // (1 << 10)} KB) - the web setup (also {suite_dir / 'setup.exe'} for the Server Manager)")
    return off, web, None


def selftest():
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        exe = d / "mc-installer.exe"
        exe.write_bytes(b"MZ the setup program")
        suite = d / "suite"
        (suite / "files").mkdir(parents=True)
        (suite / "manifest.json").write_bytes(b"{}")
        (suite / "manifest.sig").write_bytes(b"s" * 64)
        (suite / "files" / ("a" * 64)).write_bytes(b"blob" * 1000)
        off, web, problem = package_installers(exe, suite, "9.9.9", d / "dist")
        assert problem is None
        assert web.read_bytes() == exe.read_bytes() and (suite / "setup.exe").read_bytes() == exe.read_bytes()
        assert read_trailer(web) is None, "the web setup has no package"
        t = read_trailer(off)
        assert t is not None and t[0] == exe.stat().st_size, t
        with open(off, "rb") as f:
            assert f.read(t[0]) == exe.read_bytes()
        with zipfile.ZipFile(off) as z:  # (Python finds the zip behind the program, like the Rust reader does through its trailer)
            assert sorted(z.namelist()) == ["files/" + "a" * 64, "manifest.json", "manifest.sig"], z.namelist()
            assert z.read("files/" + "a" * 64) == b"blob" * 1000
    print("selftest OK")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("exe", nargs="?")
    ap.add_argument("suite", nargs="?")
    ap.add_argument("version", nargs="?")
    ap.add_argument("--dist", default="dist")
    ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args(argv)
    if a.selftest:
        selftest()
        return 0
    if not (a.exe and a.suite and a.version):
        ap.error("exe, suite folder and version are required")
    _, _, problem = package_installers(a.exe, a.suite, a.version, a.dist, label="installer")
    return 3 if problem else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
