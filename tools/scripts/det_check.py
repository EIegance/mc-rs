#!/usr/bin/env python3
"""
det_check.py - the cross-platform worldgen determinism check (docs/decisions/pending/worldgen-determinism-audit.md).

A Windows client must generate exactly what the Linux server generates. This builds the worldgen test binaries ON THE VM twice
(native Linux, and cross-built for x86_64-pc-windows-gnullvm with llvm-mingw / UCRT, like the player build), runs the Linux one there,
fetches the Windows .exe files and runs ONLY those on this PC (no cargo here, no Wine: Wine has its own math, not ucrtbase's), then
diffs the output lines of `worldgen_digest_print` (8 seeds x every config x 4 spots, plus the libm canaries) and runs the pinned
`worldgen_digest_is_pinned` and `worldgen_frozen` (128 rows, populated places included) on Windows too.

  python -I tools/scripts/det_check.py [--vm oracle] [--out D:/mc-offload/scratch/<agent id>/det] [--no-build]

Prints `DET OK` (every digest line equal, pinned and frozen tests pass on Windows) or `DET DIFF` with the differing lines. The
`canary std_libm` line is expected to differ when the two libms differ (that is the risk the generators avoid with mc_jvm::det_math);
the `canary det_math` line and every config line must be equal.
"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cross_build  # noqa: E402
import remote  # noqa: E402

TARGET = cross_build.TARGET
TESTS = ("worldgen_digest", "worldgen_frozen")


def job_body(snap):
    t = f"$HOME/mcwt/target-{snap}-det"
    out = f"$HOME/mcwt/cross-out-{snap}/det"
    tests = " ".join(f"--test {x}" for x in TESTS)
    return f"""set -e
if [ ! -x "$HOME/llvm-mingw/bin/x86_64-w64-mingw32-clang" ]; then echo "llvm-mingw missing: run cross_build.py once on this VM"; exit 1; fi
rm -f "$HOME"/llvm-mingw/*-w64-mingw32/lib/libunwind.dll.a
export PATH="$HOME/llvm-mingw/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
export CFLAGS_x86_64_pc_windows_gnullvm=-DUNALIGNED_OK
export CC_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang CXX_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang++ AR_x86_64_pc_windows_gnullvm=llvm-ar
rustup target list --installed | grep -qx {TARGET} || rustup target add {TARGET}
t="{t}"; out="{out}"
rm -rf "$out"; mkdir -p "$out"
cargo test --release --no-run --target {TARGET} -p mc-core {tests} --target-dir "$t" 2>&1
for n in {" ".join(TESTS)}; do
  e=$(ls -t "$t"/{TARGET}/release/deps/$n-*.exe | head -1)
  cp "$e" "$out/$n.exe"
done
cp "$(ls -t "$t"/{TARGET}/release/deps/mc_jvm-*.exe 2>/dev/null | head -1)" "$out/mc_jvm.exe" 2>/dev/null || true
DET_PRINT=1 cargo test --release -p mc-core --test worldgen_digest --target-dir "$t" -- --nocapture 2>&1 | tee "$out/linux-run.txt" | tail -8
grep -E '^(canary|[a-z0-9.+-]+ -?[0-9]+ [a-z]+ [0-9a-f]{{16}})' "$out/linux-run.txt" | sort > "$out/linux.txt"
(cd "$out" && sha256sum *.exe > SHA256SUMS)
echo "[det] OK"
"""


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--vm", default=remote.DEFAULT_VM, choices=sorted(remote.VMS))
    ap.add_argument("--out", type=Path, default=Path("D:/mc-offload/scratch/det"))
    ap.add_argument("--no-build", action="store_true", help="reuse the files already in --out")
    a = ap.parse_args(argv)
    out = a.out
    if not a.no_build:
        sha = remote.snapshot_commit()
        snap = remote.snapname_for_cwd() + "-det"
        remote.sync(a.vm, [sha])
        job, rc = remote.run(a.vm, "det", snap, sha, job_body(snap), {})
        if rc != 0:
            print("DET FAILED (the VM job)")
            return 1
        out.mkdir(parents=True, exist_ok=True)
        for f in ("linux.txt", "linux-run.txt", "SHA256SUMS", *(f"{n}.exe" for n in TESTS)):
            if not remote.scp_from(a.vm, f"mcwt/cross-out-{snap}/det/{f}", out / f):
                print(f"DET FAILED (could not fetch {f})")
                return 1
    # the Windows side: only the prebuilt test executables
    win = []
    for args, name in ((["--nocapture", "worldgen_digest_print"], "digest_print"), (["worldgen_digest_is_pinned"], "pinned")):
        r = subprocess.run([str(out / "worldgen_digest.exe"), *args], capture_output=True, text=True, timeout=3600, env={**os.environ, "DET_PRINT": "1"})
        (out / f"windows-{name}.txt").write_text(r.stdout + r.stderr, encoding="utf-8")
        print(f"[det] windows worldgen_digest {name}: exit {r.returncode}")
        if name == "digest_print":
            win = sorted(l.strip() for l in r.stdout.splitlines() if l.startswith("canary") or (len(l.split()) == 4 and len(l.split()[3]) == 16))
        elif r.returncode != 0:
            print(r.stdout[-2000:] + r.stderr[-2000:])
            print("DET DIFF (the pinned digest test fails on Windows)")
            return 1
    r = subprocess.run([str(out / "worldgen_frozen.exe")], capture_output=True, text=True, timeout=7200)
    (out / "windows-frozen.txt").write_text(r.stdout + r.stderr, encoding="utf-8")
    print(f"[det] windows worldgen_frozen: exit {r.returncode}")
    lin = sorted(l.strip() for l in (out / "linux.txt").read_text().splitlines() if l.strip())
    diff = [l for l in set(lin) ^ set(win) if not l.startswith("canary std_libm")]
    std = [l for l in set(lin) ^ set(win) if l.startswith("canary std_libm")]
    print(f"[det] {len(lin)} linux lines, {len(win)} windows lines; std libm canary {'DIFFERS' if std else 'equal'}: {sorted(std)}")
    if diff or r.returncode != 0 or not win:
        for l in sorted(diff)[:40]:
            print("  ", l)
        print("DET DIFF")
        return 1
    print("DET OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
