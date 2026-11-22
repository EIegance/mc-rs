#!/usr/bin/env python3
"""
cross_build.py - build the Windows programs of the personal build ON THE LINUX VM and fetch the .exe files back.

The user's PC is for GPU work only (user 2026-11-06): no cargo runs there. package_personal.py's programs (client, launcher,
mc_serve, server manager, World Studio, installer) are cross-compiled on the GCP VM `mcrs-build` for `x86_64-pc-windows-gnu`
with llvm-mingw (UCRT; open source; no Microsoft SDK, no licence to accept: cargo-xwin is NOT used) in cargo's `dist`
profile, with the features package_personal.py ships. The result lands in target/cross/<profile>/ on the PC, and
`package_personal.py --cross --no-build` packs those.

  python -I tools/scripts/cross_build.py [--vm civo] [--rev REV] [--fast] [--keep-debug] [--no-sccache] [--no-icons] [--out DIR]
                                         [--pgo PROFILE.profdata | --no-pgo | --pgo-gen]

PGO (profile-guided optimisation, build-level performance; docs/decisions/pending/build-perf.md): `--pgo-gen` builds the instrumented client + server
(`-Cprofile-generate`) to target/cross/dist-pgogen/; tools/scripts/pgo_collect.py runs them through bench scenes on the PC and merges the .profraw files
on the VM into vendor-private/pgo/mc.profdata (never in git); every later build of the `dist` profile uses that file (`-Cprofile-use`) unless `--no-pgo`.

What it does:
  1. makes the commit to build (HEAD, or a temporary snapshot commit when the tree has uncommitted work; --rev picks another)
     and syncs it to the VM (remote.sync, the same git bundle path as every VM job);
  2. copies the user's icon art (.gib/icons: the user's own PNGs, no Mojang file) to ~/mcrs-icons on the VM, so the
     executables get their icons (MCRS_ICON_DIR; --no-icons builds without);
  3. one detached VM job: `cargo build --profile dist --target x86_64-pc-windows-gnu` with package_personal.build_cmd's
     packages and features, strips the DWARF debug info (the MSVC build keeps it in a .pdb that is never shipped; --keep-debug
     leaves it), checks that no executable imports a MinGW runtime DLL (only Windows system DLLs), writes SHA256SUMS;
  4. fetches the executables and CROSS_BUILD.txt (commit, profile, features, sizes) to target/cross/<profile>/.

Mojang files (client.jar, sounds) never go to the VM: the VM builds only our own source. Needs: the VM from docs/CLOUD.md
(`sudo apt-get install mingw-w64`; `rustup target add x86_64-pc-windows-gnu` in ~/mc-rs's tools/rust: see ensure_toolchain).
"""
import argparse
import hashlib
import json
import os
import shlex
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import remote  # noqa: E402
import worktree  # noqa: E402

ROOT = worktree.ROOT
TARGET = "x86_64-pc-windows-gnullvm"
# llvm-mingw (UCRT), unpacked in ~/llvm-mingw on the VM (open source, Apache-2.0 with the LLVM exception; no licence to accept). The
# programs must link the UCRT (api-ms-win-crt-*, like the MSVC build did), NOT msvcrt: the gnu target's math (sinf, cosf, powf ...)
# and memcpy come from MinGW's libmingwex / msvcrt and made 0.6.34 about 35 % slower than 0.6.33 on a farm scene (FPS-REGRESSION-0634).
LLVM_MINGW_URL = "https://github.com/mstorsjo/llvm-mingw/releases/download/20241119/llvm-mingw-20241119-ucrt-ubuntu-20.04-x86_64.tar.xz"
EXES = ("mc-client.exe", "mc-launcher.exe", "mc_serve.exe", "mc-server-manager.exe", "mc-world-studio.exe", "mc-installer.exe")
# the executable of each package (--only picks packages for a quicker experiment build)
PKG_EXE = {"client": "mc-client.exe", "launcher": "mc-launcher.exe", "mc-server": "mc_serve.exe", "server-manager": "mc-server-manager.exe",
           "world-studio": "mc-world-studio.exe", "installer": "mc-installer.exe"}
# the programs and features of the player build (package_personal.build_cmd's: one list, kept here so this script needs
# nothing from the PC's toolchain; package_personal imports them)
PACKAGES = ("client", "launcher", "mc-server", "server-manager", "world-studio", "installer")
FEATURES = ("mc-server/perf-layer", "client/perf-layer", "client/vulkan", "mc-server/mimalloc", "client/mimalloc")
# DLLs the programs must NOT import: the MinGW runtime (libgcc_s_seh-1, libstdc++-6, libwinpthread-1 ...). Every other import is a
# Windows system DLL (kernel32, bcryptprimitives, msvcrt, api-ms-win-*): nothing to ship next to the .exe files.
PGO_NAME = "mc.profdata"
# --pgo-gen: cc-rs turns `-Cprofile-generate` into clang's -fprofile-generate for the C code (zlib, mimalloc); that code is instrumented by clang 19 but linked
# with rustc's profile runtime (a newer LLVM, another record layout): __llvm_profile_instrument_target then crashed at start (access violation, 2026-11-13). Only Rust code is instrumented.
PGO_GEN_CFLAGS = " -fno-profile-generate -fno-profile-instr-generate"
PGO_VM_DIR = "$HOME/mcwt/pgo"  # the profile data on the VM, one file a content hash
# a mismatch warning per function that changed since the profile was recorded would drown the log (the function just gets no profile)
PGO_USE_FLAGS = "-Cprofile-use={path} -Cllvm-args=-no-pgo-warn-mismatch"
MINGW_DLL = r"^(lib.*|.*(gcc|stdc\+\+|pthread|mingw).*)\.dll$"


def out_dir(profile):
    """Where the fetched executables go on the PC (package_personal --cross reads them): target/cross/<profile>."""
    return ROOT / "target" / "cross" / profile


def pgo_default():
    """The profile data of the last collection (tools/scripts/pgo_collect.py merge): vendor-private/pgo/mc.profdata (never in git), or None."""
    for d in (ROOT / "vendor-private" / "pgo", worktree.main_root() / "vendor-private" / "pgo"):
        if (d / PGO_NAME).is_file():
            return d / PGO_NAME
    return None


def pgo_note(path):
    """The sidecar of a profile (JSON: the commit it was recorded at, the scenes), or {}."""
    p = Path(str(path) + ".json")
    try:
        return json.loads(p.read_text())
    except (OSError, ValueError):
        return {}


PGO_STALE_COMMITS = 200  # warn when the profile was recorded this many commits before the commit being built
RUSTC_KEYS = ("release:", "commit-hash:", "LLVM version:")  # the lines of `rustc -vV` that decide whether a profile's format is readable


def rustc_key(text):
    """The part of a `rustc -vV` text that matters for a profile (release, commit hash, LLVM version), or None when `text` has none of it."""
    lines = [l.strip() for l in (text or "").splitlines() if l.strip().startswith(RUSTC_KEYS)]
    return "\n".join(lines) or None


def vm_rustc(vm):
    """`rustc -vV` of the VM's toolchain (what the cross build uses), or None when the VM does not answer."""
    try:
        rc, out, _ = remote.ssh(vm, "cd ~/mc-rs && . tools/env.sh >/dev/null 2>&1; rustc -vV", check=False)
    except (SystemExit, OSError):
        return None
    return out.decode(errors="replace") if rc == 0 else None


def commits_since(commit, sha):
    """How many commits `sha` is ahead of `commit` (the profile's), or None when the history does not tell."""
    if not commit:
        return None
    try:
        return int(remote.git("rev-list", "--count", f"{commit}..{sha}"))
    except (SystemExit, ValueError, OSError, subprocess.CalledProcessError):
        return None


def pgo_check(note, vm_rustc_text, behind):
    """(use the profile?, warnings): a profile recorded with another rustc than the VM's is not used (the build would fail on the newer profdata
    format, or ignore it); a profile without a rustc record or an unreachable VM toolchain is used with a warning; an old profile only warns."""
    warns = []
    rec, now = rustc_key(note.get("rustc")), rustc_key(vm_rustc_text)
    if rec and now and rec != now:
        warns.append("the profile was merged with another rustc than the VM's (" + rec.replace("\n", ", ") + " vs " + now.replace("\n", ", ")
                     + "): building WITHOUT PGO; collect again (pgo_collect.py merge on this VM)")
        return False, warns
    if not rec:
        warns.append("the profile has no rustc record (merged before it was kept): its format is not checked")
    elif not now:
        warns.append("the VM's rustc could not be read: the profile's format is not checked")
    if behind is not None and behind > PGO_STALE_COMMITS:
        warns.append(f"the profile is {behind} commits older than this build (more than {PGO_STALE_COMMITS}): code since then runs without profile; collect again")
    return True, warns


def cargo_args(profile, packages=PACKAGES):
    """The cargo build arguments of the cross build (after `cargo build`)."""
    a = ["--profile", profile, "--target", TARGET]
    for p in packages:
        a += ["-p", p]
    # (MC_CROSS_EXTRA_FEATURES=client/memstat: an experiment build with a diagnostics feature; not for packaging)
    extra = [f for f in os.environ.get("MC_CROSS_EXTRA_FEATURES", "").split(",") if f]
    return a + ["--features", ",".join([*FEATURES, *extra])]


def icon_dir():
    """The icon art on the PC, like build-support/icon.rs finds it: <repo>/.gib/icons, else the main checkout's."""
    for d in (ROOT / ".gib" / "icons", worktree.main_root() / ".gib" / "icons"):
        if d.is_dir():
            return d
    return None


def job_body(snap, profile, keep_debug, icons, packages=PACKAGES, cflags_extra=""):
    """The bash of the VM job (runs in the snapshot, `. tools/env.sh` done by remote.SNAP_PREP)."""
    t = f"$HOME/mcwt/target-{snap}-cross"
    out = f"$HOME/mcwt/cross-out-{snap}/{profile}"
    cargs = " ".join(shlex.quote(x) for x in cargo_args(profile, packages))
    exes = " ".join(PKG_EXE[p] for p in packages)
    strip = "" if keep_debug else f'  x86_64-w64-mingw32-strip --strip-debug "$out/$e"\n'
    return f"""set -e
# a missing llvm-mingw / rust-std is a set-up step (docs/CLOUD.md), done once per VM
if [ ! -x "$HOME/llvm-mingw/bin/x86_64-w64-mingw32-clang" ]; then
  curl -sSL -m 600 -o "$HOME/llvm-mingw.tar.xz" {LLVM_MINGW_URL}
  (cd "$HOME" && tar xf llvm-mingw.tar.xz && rm -rf llvm-mingw && mv llvm-mingw-*-ucrt-ubuntu-*-x86_64 llvm-mingw && rm llvm-mingw.tar.xz)
fi
# libunwind statically (rust's gnullvm std links -lunwind: with the import library present the programs would need libunwind.dll)
rm -f "$HOME"/llvm-mingw/*-w64-mingw32/lib/libunwind.dll.a
export PATH="$HOME/llvm-mingw/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
# (zlib's UNALIGNED_OK, as .cargo/config.toml sets it for the other targets)
export CFLAGS_x86_64_pc_windows_gnullvm="-DUNALIGNED_OK{cflags_extra}"
export CC_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang CXX_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang++ AR_x86_64_pc_windows_gnullvm=llvm-ar
rustup target list --installed | grep -qx {TARGET} || rustup target add {TARGET}
{'export MCRS_ICON_DIR="$HOME/mcrs-icons"' if icons else 'unset MCRS_ICON_DIR'}
t="{t}"; out="{out}"
t0=$(date +%s)
cargo build {cargs} --target-dir "$t" 2>&1
echo "[cross] cargo build: $(( $(date +%s) - t0 )) s"
rm -rf "$out"; mkdir -p "$out"
src="$t/{TARGET}/{profile}"
for e in {exes}; do
  cp "$src/$e" "$out/$e"
{strip}done
# the imports of every program: Windows system DLLs only
bad=0
for e in {exes}; do
  dlls=$(x86_64-w64-mingw32-objdump -p "$out/$e" | sed -n 's/^\\s*DLL Name: //p' | tr 'A-Z' 'a-z' | sort -u)
  echo "[cross] $e imports: $(echo $dlls | tr '\\n' ' ')"
  for d in $dlls; do ! echo "$d" | grep -Eq '{MINGW_DLL}' || {{ echo "[cross] MINGW RUNTIME DLL: $d ($e)"; bad=1; }}; done
  # the UCRT, not msvcrt.dll (msvcrt's / MinGW's libm and memcpy: 0.6.34 was 35 % slower in the entity renderers, FPS-REGRESSION-0634)
  echo "$dlls" | grep -qx 'msvcrt.dll' && {{ echo "[cross] LINKS msvcrt.dll ($e): the UCRT is required"; bad=1; }}
  case "$e" in mc-client.exe|mc_serve.exe) echo "$dlls" | grep -q '^api-ms-win-crt-math' || {{ echo "[cross] no UCRT math import ($e)"; bad=1; }};; esac
done
(cd "$out" && sha256sum {exes} > SHA256SUMS && ls -l {exes})
[ $bad = 0 ] || {{ echo "[cross] FAILED: an executable imports a MinGW runtime DLL (link it statically)"; exit 1; }}
echo "[cross] OK"
"""


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def push_icons(vm):
    """The user's icon PNGs (own art, never committed) to ~/mcrs-icons on the VM; False when the PC has none."""
    d = icon_dir()
    if d is None:
        print("[cross] no .gib/icons on the PC: the executables get no icon")
        return False
    remote.ssh(vm, "mkdir -p ~/mcrs-icons")
    n = 0
    for f in sorted(d.glob("*.png")):
        remote.scp_to(vm, f, f"mcrs-icons/{f.name}")
        n += 1
    print(f"[cross] {n} icon PNGs -> {vm}:~/mcrs-icons")
    return n > 0


def fetch(vm, snap, profile, dest, sha, head, dirty, exes=EXES, extra=None):
    """Copies the program files, SHA256SUMS and a CROSS_BUILD.txt to `dest` (replaced), checks every sha256."""
    tmp = dest.with_name(dest.name + ".new")
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir(parents=True)
    for f in (*exes, "SHA256SUMS"):
        if not remote.scp_from(vm, f"mcwt/cross-out-{snap}/{profile}/{f}", tmp / f):
            raise SystemExit(f"[cross] could not fetch {f} from {vm}")
    sums = {}
    for ln in (tmp / "SHA256SUMS").read_text().splitlines():
        if ln.strip():
            digest, name = ln.split(None, 1)
            sums[name.strip().lstrip("*")] = digest
    for exe in exes:
        want = sums.get(exe)
        if want is None or sha256(tmp / exe) != want:
            raise SystemExit(f"[cross] {exe}: sha256 differs from the VM's SHA256SUMS (a broken transfer)")
    info = {"commit": sha, "head": head, "dirty": dirty, "version": (ROOT / "VERSION").read_text().strip(), "profile": profile, "target": TARGET, "vm": vm,
            "features": list(FEATURES), "built": time.strftime("%Y-%m-%d %H:%M:%S"),
            "files": {e: (tmp / e).stat().st_size for e in exes}, **(extra or {})}
    (tmp / "CROSS_BUILD.txt").write_text(json.dumps(info, indent=2) + "\n")
    for old in dest.glob("*") if dest.exists() else ():
        old.unlink()
    dest.mkdir(parents=True, exist_ok=True)
    for f in tmp.iterdir():
        f.replace(dest / f.name)
    tmp.rmdir()
    return info


def read_info(profile):
    """CROSS_BUILD.txt of a fetched build as a dict, or None."""
    p = out_dir(profile) / "CROSS_BUILD.txt"
    return json.loads(p.read_text()) if p.is_file() else None


def run(vm=remote.DEFAULT_VM, rev=None, fast=False, keep_debug=False, no_sccache=False, icons=True, dest=None, only=None, env_extra=None, tag="", pgo="auto", pgo_gen=False):
    """The whole cross build; returns (exit code, info dict or None). Experiments (FPS-GNULLVM-GAP): `only` = a subset of PACKAGES,
    `env_extra` = more job environment (RUSTFLAGS, CARGO_PROFILE_DIST_LTO ...), `tag` = a separate snapshot and target dir.
    `pgo` = a .profdata file on the PC to build with (-Cprofile-use), None = no profile, "auto" (the default, what package_personal.py gets) =
    vendor-private/pgo/mc.profdata when it exists, for the dist profile and when `env_extra` sets no RUSTFLAGS of its own; `pgo_gen` = the instrumented client + server (-Cprofile-generate)."""
    profile = "release" if fast else "dist"
    env_extra = dict(env_extra or {})
    extra_info = {}
    auto_pgo = pgo == "auto" and not (fast or pgo_gen or "RUSTFLAGS" in env_extra)
    if pgo == "auto":
        pgo = None if (fast or pgo_gen or "RUSTFLAGS" in env_extra) else pgo_default()
    if pgo_gen:
        if pgo:
            raise SystemExit("[cross] --pgo-gen and --pgo exclude each other")
        only = only or ["client", "mc-server"]  # (the instrumented programs are the two hot ones; the others are not worth a profile)
        tag = tag or "pgogen"
        dest = dest or out_dir(profile + "-pgogen")
        env_extra["RUSTFLAGS"] = (env_extra.get("RUSTFLAGS", "") + " -Cprofile-generate=pgo-raw").strip()  # (cc-rs wants a value; LLVM_PROFILE_FILE decides where the programs write)
        extra_info["pgo"] = "instrumented"
    head = remote.git("rev-parse", "HEAD")
    dirty = bool(remote.git("status", "--porcelain", "--untracked-files=no"))  # untracked files never go into the snapshot
    sha = remote.git("rev-parse", rev + "^{commit}") if rev else remote.snapshot_commit()
    if rev:
        dirty = False
    snap = remote.snapname_for_cwd() + "-x" + (f"-{tag}" if tag else "")
    packages = tuple(only) if only else PACKAGES
    exes = tuple(PKG_EXE[p] for p in packages)
    free = remote.free_bytes(vm)
    if free < 40 * remote.GB:
        raise SystemExit(f"[cross] {vm} has {free / remote.GB:.0f} GB free; the cross target dir needs about 30 GB: remote.py clean --vm {vm}")
    t0 = time.time()
    remote.sync(vm, [sha])
    have_icons = push_icons(vm) if icons else False
    if pgo is None and auto_pgo:
        print("[cross] WARNING: no PGO profile (vendor-private/pgo/mc.profdata): building without PGO", flush=True)
    if pgo:
        pgo = Path(pgo)
        if not pgo.is_file():
            raise SystemExit(f"[cross] no profile data at {pgo}: tools/scripts/pgo_collect.py (or --no-pgo)")
        note = pgo_note(pgo)
        use, warns = pgo_check(note, vm_rustc(vm), commits_since(note.get("commit"), sha))
        for w in warns:
            print(f"[cross] WARNING: {w}", flush=True)
        if not use:
            pgo = None
    if pgo:
        digest = sha256(pgo)[:16]
        remote.ssh(vm, "mkdir -p " + PGO_VM_DIR)
        remote.scp_to(vm, pgo, f"mcwt/pgo/{digest}.profdata")
        env_extra["RUSTFLAGS"] = (env_extra.get("RUSTFLAGS", "") + " " + PGO_USE_FLAGS.format(path=f"{PGO_VM_DIR}/{digest}.profdata")).strip()
        extra_info["pgo"] = {"profile": str(pgo), "sha256_16": digest, **note}
        print(f"[cross] PGO profile {pgo} ({digest}; recorded at {note.get('commit', '?')[:8]})", flush=True)
    env = {"MCR_NO_SCCACHE": "1"} if no_sccache else {}
    env.update(env_extra)
    job, rc = remote.run(vm, "cross", snap, sha, job_body(snap, profile, keep_debug, have_icons, packages, PGO_GEN_CFLAGS if pgo_gen else ""), env)
    if rc != 0:
        print(f"CROSS BUILD FAILED {sha[:8]} on {vm} after {time.time() - t0:.0f}s", flush=True)
        return rc, None
    build_s = time.time() - t0
    info = fetch(vm, snap, profile, dest or out_dir(profile), sha, head, dirty, exes, {"env": env_extra, **extra_info} if env_extra else None)
    print(f"CROSS BUILD OK {sha[:8]} ({profile}, {TARGET}) in {build_s:.0f}s on {vm}: {dest or out_dir(profile)}", flush=True)
    for e, n in info["files"].items():
        print(f"  {e:24s} {n / 1e6:7.1f} MB")
    return 0, info


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--vm", default=remote.DEFAULT_VM, choices=sorted(remote.VMS))
    ap.add_argument("--rev", help="build this commit instead of HEAD / the working tree")
    ap.add_argument("--fast", action="store_true", help="release profile instead of dist (no thin LTO): a much shorter build")
    ap.add_argument("--keep-debug", action="store_true", help="keep the DWARF debug info in the .exe files (much bigger)")
    ap.add_argument("--no-sccache", action="store_true", help="a cold build (MCR_NO_SCCACHE=1): for timing")
    ap.add_argument("--no-icons", action="store_true", help="do not copy .gib/icons to the VM: the programs get no icon")
    ap.add_argument("--out", type=Path, help="fetch to this directory instead of target/cross/<profile>")
    ap.add_argument("--only", help="comma-separated packages to build (client,mc-server ...): an experiment build, not for packaging")
    ap.add_argument("--env", action="append", default=[], metavar="K=V", help="more job environment (RUSTFLAGS=..., CARGO_PROFILE_DIST_LTO=fat); repeatable")
    ap.add_argument("--tag", default="", help="a separate snapshot + target dir on the VM (run experiment builds side by side)")
    ap.add_argument("--pgo", type=Path, metavar="PROFILE.profdata", help=f"build with this profile data (default: vendor-private/pgo/{PGO_NAME} when it exists, dist profile only)")
    ap.add_argument("--no-pgo", action="store_true", help="no profile data, even when vendor-private/pgo/mc.profdata exists")
    ap.add_argument("--pgo-gen", action="store_true", help="the instrumented client + mc_serve (-Cprofile-generate) to target/cross/dist-pgogen: for tools/scripts/pgo_collect.py")
    a = ap.parse_args(argv)
    only = [p for p in a.only.split(",") if p] if a.only else None
    for p in only or ():
        if p not in PKG_EXE:
            raise SystemExit(f"[cross] unknown package {p}: {', '.join(PKG_EXE)}")
    env_extra = dict(kv.split("=", 1) for kv in a.env)
    pgo = None if a.no_pgo else (a.pgo or "auto")
    rc, _ = run(a.vm, a.rev, a.fast, a.keep_debug, a.no_sccache, not a.no_icons, a.out, only, env_extra, a.tag, pgo, a.pgo_gen)
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
