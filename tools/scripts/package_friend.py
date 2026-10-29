"""
package_friend.py - a zip of the Rust port's binaries to give to a friend (docs/HOSTING.md).

  python -I tools/scripts/package_friend.py [--no-build] [--no-bump] [--highlights "one line"] [--target-dir DIR] [--out DIR]

Builds `cargo build --release -p client -p launcher -p mc-server -p server-manager` (skipped with --no-build), then writes
dist/mc164-rust-v<version>-<commit8>.zip (version: VERSION at the repo root) with one folder holding mc-launcher.exe,
mc-client.exe, mc_serve.exe, mc-server-manager.exe, README.txt (from tools/friend/README.txt) and VERSION (the version and git commit).
After the zip is written its row is appended to docs/BUILDS.md and VERSION's PATCH is bumped (left in the working
tree for the coordinator to commit); --no-bump skips both (test builds).

The zip never carries Mojang material: no vendor-private/, reference/, oracle/golden/, assets/, jars, class files,
sounds, textures or screenshots. `forbidden_entries` checks every entry of the finished zip, and the packaging fails
(and the zip is deleted) if anything matches. The friend uses their own 1.6.4 game files (README.txt).
"""
import argparse
import datetime
import os
import subprocess
import sys
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import buildver  # noqa: E402
import update_sign  # noqa: E402
EXE = ".exe" if os.name == "nt" else ""
# (published name, cargo binary name)
BINARIES = (("mc-launcher" + EXE, "mc-launcher"), ("mc-client" + EXE, "mc-client"), ("mc_serve" + EXE, "mc_serve"),
            ("mc-server-manager" + EXE, "mc-server-manager"))
PACKAGES = ("client", "launcher", "mc-server", "server-manager")
README = ROOT / "tools" / "friend" / "README.txt"
TOP = "mc164-rust"

# Path components that are Mojang material, generated from it, or the owner's private data (case-insensitive).
FORBIDDEN_DIRS = {
    "vendor-private": "Mojang game files",
    "reference": "decompiled Mojang sources",
    "golden": "oracle golden data (recorded from Mojang's jars)",
    "golden-overlay": "a worktree's own oracle golden data",
    "assets": "Mojang assets",
    "libraries": "Mojang launcher libraries",
    "natives": "LWJGL natives from Mojang's download",
    "versions": "Mojang version files",
    ".minecraft": "a Minecraft install",
    "run": "the owner's game folders",
    "saves": "the owner's worlds",
    "world-rs": "the owner's server world",
    "screenshots": "screenshots",
}
# File extensions that must never ship.
FORBIDDEN_EXTS = {
    ".jar": "a jar", ".class": "Java class files", ".ogg": "sounds", ".mus": "music", ".png": "an image (textures or a screenshot)",
    ".jpg": "an image", ".jpeg": "an image", ".bmp": "an image", ".mca": "world regions", ".mcr": "world regions",
    ".dat": "world data", ".lang": "Mojang language files", ".mcmeta": "resource-pack metadata", ".zip": "a nested archive",
}
# File names that are Mojang's (version JSON, asset index).
FORBIDDEN_NAMES = {"1.6.4.json": "Mojang's version JSON", "legacy.json": "Mojang's asset index", "client.jar": "the client jar",
                   "server.jar": "the server jar", "minecraft_server.1.6.4.jar": "the server jar"}


def forbidden_entries(names):
    """[(entry, reason)] for every zip entry name that is or holds forbidden material. Names use / or \\."""
    bad = []
    for name in names:
        parts = [p for p in PurePosixPath(name.replace("\\", "/")).parts if p not in ("", "/")]
        lower = [p.lower() for p in parts]
        reason = None
        for p in lower:
            if p in FORBIDDEN_DIRS:
                reason = FORBIDDEN_DIRS[p]
                break
        if reason is None and "oracle" in lower:
            reason = "oracle data"
        if reason is None and lower:
            leaf = lower[-1]
            if leaf in FORBIDDEN_NAMES:
                reason = FORBIDDEN_NAMES[leaf]
            else:
                ext = os.path.splitext(leaf)[1]
                if ext in FORBIDDEN_EXTS:
                    reason = FORBIDDEN_EXTS[ext]
        if reason is not None:
            bad.append((name, reason))
    return bad


def check_zip(path):
    """The forbidden entries of a finished zip (see forbidden_entries)."""
    with zipfile.ZipFile(path) as z:
        return forbidden_entries(z.namelist())


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def version_text(version):
    commit = git("rev-parse", "HEAD")
    dirty = bool(git("status", "--porcelain", "--untracked-files=no"))
    when = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    return (f"version {version}\n"
            f"commit {commit}{' (with uncommitted changes)' if dirty else ''}\n"
            f"describe {git('describe', '--always', '--dirty')}\n"
            f"packaged {when}\n")


def cargo_env():
    """The project-local Rust toolchain (tools/rust, also the main checkout's from a worktree) if there is one."""
    env = dict(os.environ)
    roots = [ROOT]
    try:
        roots.append((ROOT / git("rev-parse", "--git-common-dir")).resolve().parent)
    except (subprocess.CalledProcessError, OSError):
        pass
    for r in roots:
        rust = r / "tools" / "rust"
        cargo = rust / "cargo" / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
        if cargo.exists():
            env["RUSTUP_HOME"] = str(rust / "rustup")
            env["CARGO_HOME"] = str(rust / "cargo")
            env["PATH"] = os.pathsep.join([str(cargo.parent), env.get("PATH", "")])
            sc = rust / "sccache" / ("sccache.exe" if os.name == "nt" else "sccache")
            if sc.exists() and os.environ.get("MCR_NO_SCCACHE") != "1":
                env["RUSTC_WRAPPER"] = str(sc)
                env.setdefault("SCCACHE_DIR", "U:/mcwt/sccache" if os.name == "nt" else "/tmp/mcwt-sccache")
            return env, str(cargo)
    return env, "cargo"


# The player builds ship the performance layer (user, 2026-10-15; docs/PERF.md): same packets and files as the
# default build, work on worker threads; MC_PERF_LAYER=0 turns it off at run time.
PERF_LAYER = ["--features", "mc-server/perf-layer,client/perf-layer"]


def build(target_dir):
    env, cargo = cargo_env()
    cmd = [cargo, "build", "--release", *[x for p in PACKAGES for x in ("-p", p)], *PERF_LAYER]
    if target_dir:
        cmd += ["--target-dir", str(target_dir)]
    print("[package]", " ".join(cmd), flush=True)
    subprocess.run(cmd, cwd=ROOT, env=env, check=True)


def make_zip(out_zip, binaries, readme_text, version, bundle=None, bundle_version=None):
    """Writes the zip (binaries: {published name: path}) under the folder TOP, then checks it; on a forbidden entry the
    zip is deleted and SystemExit raised. `bundle`: the signed client update (SRV-UPDATE), stored as updates/client-<bundle_version>.mcu next
    to the exes, where mc_serve of that install finds it."""
    out_zip.parent.mkdir(parents=True, exist_ok=True)
    tmp = out_zip.with_suffix(".zip.tmp")
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, path in binaries.items():
            z.write(path, f"{TOP}/{name}")
        if bundle is not None:
            z.write(bundle, f"{TOP}/{update_sign.in_zip_name(bundle_version)}")
        z.writestr(f"{TOP}/README.txt", readme_text.replace("\r\n", "\n").replace("\n", "\r\n"))
        z.writestr(f"{TOP}/VERSION", version)
    bad = check_zip(tmp)
    if bad:
        tmp.unlink()
        lines = "\n".join(f"  {n}: {why}" for n, why in bad)
        raise SystemExit(f"[package] REFUSED: the zip would contain forbidden material:\n{lines}")
    os.replace(tmp, out_zip)
    return out_zip


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--no-build", action="store_true", help="package the existing release binaries")
    ap.add_argument("--target-dir", type=Path, help="cargo's target directory (default ROOT/target)")
    ap.add_argument("--out", type=Path, default=ROOT / "dist", help="output directory (default dist/)")
    ap.add_argument("--no-bump", action="store_true", help="test build: no docs/BUILDS.md row, VERSION stays")
    ap.add_argument("--highlights", default="", help="the docs/BUILDS.md highlights line for this build")
    a = ap.parse_args(argv)
    version = buildver.read_version()
    if not a.no_build:
        build(a.target_dir)
    release = (a.target_dir or ROOT / "target") / "release"
    binaries = {}
    for published, built in BINARIES:
        p = release / (built + EXE)
        if not p.is_file():
            raise SystemExit(f"[package] missing {p} - build it (drop --no-build)")
        binaries[published] = p
    short = git("rev-parse", "--short=8", "HEAD")
    # the signed client update (SRV-UPDATE): the client and the launcher only; it goes INSIDE the zip, where mc_serve of that install offers it by itself
    bundle, bundle_problem = update_sign.package_bundle(a.out, version, short,
                                                        {k: v for k, v in binaries.items() if k in ("mc-client" + EXE, "mc-launcher" + EXE)}, label="package")
    out = make_zip(a.out / buildver.zip_name("portable", version, short), binaries, README.read_text(encoding="utf-8"),
                   version_text(version), bundle, version)
    with zipfile.ZipFile(out) as z:
        for info in z.infolist():
            print(f"  {info.file_size:>12,}  {info.filename}")
    print(f"[package] OK {out} ({out.stat().st_size:,} bytes; v{version})")
    if a.no_bump:
        print(f"[package] --no-bump: VERSION and docs/BUILDS.md unchanged (v{version})")
    else:
        nxt = buildver.record_build(version, short, "portable", a.highlights)
        print(f"[package] recorded v{version} in docs/BUILDS.md (highlights: {a.highlights or '-'}); VERSION is now {nxt}")
        print("[package] REMINDER for the coordinator: commit VERSION and docs/BUILDS.md (fill in the new row's highlights)")
    if bundle_problem:
        # the zip is made, but a build without its signed update would leave every player on it unable to update: fail loudly
        print(f"[package] FAILED (the zip is written): {bundle_problem}", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main())
