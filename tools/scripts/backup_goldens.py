#!/usr/bin/env python3
"""
backup_goldens.py - keep a second copy of the oracle goldens on another disk, and pull the VMs' goldens that the PC lacks.

Golden data is 27 GB on the PC (oracle/golden, gitignored) and more on the cloud VMs, whose credits end. This script
never deletes anything, never commits anything and never follows symlinks or junctions inside a golden directory.

Modes
  (default)        mirror the PC golden dir (--golden, default: the main checkout's oracle/golden) to --dest
                   (default D:/mc-golden-backup/pc). Only new or changed files are copied (source size + mtime
                   against MANIFEST.txt). Plain `*.golden` files outside golden_gz.DIRECT are stored gzipped as
                   `<name>.golden.gz` (mode "gzip"); everything else is copied byte for byte (mode "copy").
  --restore        copy the backup in --dest back into --golden. A target whose mtime is newer than the backed-up
                   mtime is refused unless --force; identical targets are skipped; restored files get the
                   backed-up mtime so the next mirror sees them as unchanged.
  --vm aws|gcp|oracle  list the VM's goldens (ssh, remote.py's VMS / REPO) and pull, into D:/mc-golden-backup/<vm>, only
                   the files whose logical name or size is not in the PC's golden set. Transport: a tar stream over
                   ssh (no rsync needed; rsync is not installed in Git Bash here).

MANIFEST.txt (tab-separated, one line per file, in the destination dir)
  name  stored  mode  size  mtime  sha256
  name    path of the file relative to the golden dir (the source's own name, forward slashes)
  stored  file name inside the destination dir (name + ".gz" for mode gzip)
  mode    "copy": stored bytes are the file; "gzip": stored is the gzip of the file (gunzip to restore)
  size    source size in bytes (for a source .gz: its own size)
  mtime   source mtime in whole seconds (for VM pulls: the VM's mtime)
  sha256  SHA-256 of the file content (the bytes a restore must produce)

Usage
  python -I tools/scripts/backup_goldens.py [--golden DIR] [--dest DIR] [--min-mb N] [--dry-run]
  python -I tools/scripts/backup_goldens.py --restore [--golden DIR] [--dest DIR] [--force] [--dry-run]
  python -I tools/scripts/backup_goldens.py --vm aws|gcp|oracle [--dest DIR] [--dry-run]
"""
import argparse
import gzip
import hashlib
import io
import json
import os
import shlex
import stat
import struct
import subprocess
import sys
import tarfile
import time
from pathlib import Path, PurePosixPath

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_gz  # noqa: E402  (DIRECT: goldens read by path, kept plain; sha256_stream)
import remote  # noqa: E402  (VMS, REPO, _ssh_base, _opts: the same ssh plumbing as remote.py)
import worktree  # noqa: E402  (main_root: the main checkout, also when run from a worktree)

DEFAULT_DEST = "D:/mc-golden-backup/pc"
MANIFEST = "MANIFEST.txt"
TMP_SUFFIX = ".backup-tmp"
REPARSE_POINT = 0x400  # FILE_ATTRIBUTE_REPARSE_POINT (junctions, symlinks on Windows)
VM_BATCH = 50  # files per ssh/tar call


# ---------------------------------------------------------------- listing (also run on the VM, see remote_listing)
def listing(root):
    """Regular files under `root`, recursively, never following symlinks or junctions inside it.

    Returns a sorted list of dicts: raw (relative posix path), name (raw without a trailing .gz), size (the content
    size: for a .gz, the gzip ISIZE trailer), rawsize (bytes on disk), mtime (whole seconds). Names ending in .tmp
    (in-flight writes, and this script's own temp files) are left out. This function is self-contained (stdlib only)
    because remote_listing() ships its source to the VM.
    """
    import os
    import stat
    import struct

    out = []
    stack = [root]
    while stack:
        d = stack.pop()
        for e in os.scandir(d):
            st = os.lstat(e.path)
            if stat.S_ISLNK(st.st_mode) or getattr(st, "st_file_attributes", 0) & 0x400:
                continue
            if stat.S_ISDIR(st.st_mode):
                stack.append(e.path)
                continue
            if not stat.S_ISREG(st.st_mode):
                continue
            raw = os.path.relpath(e.path, root).replace(os.sep, "/")
            if raw.endswith(".tmp"):
                continue
            size = st.st_size
            name = raw
            if raw.endswith(".gz"):
                name = raw[:-3]
                size = -1
                if st.st_size >= 4:
                    with open(e.path, "rb") as f:
                        f.seek(-4, 2)
                        size = struct.unpack("<I", f.read(4))[0]
            out.append({"raw": raw, "name": name, "size": size, "rawsize": st.st_size, "mtime": int(st.st_mtime)})
    out.sort(key=lambda d: (d["name"], d["raw"]))
    return out


def remote_listing(vm):
    """The VM's golden listing (listing() run by python3 on the VM, script sent over ssh stdin)."""
    import inspect

    script = "import os, stat, struct, json\n" + inspect.getsource(listing) + (
        "\nprint(json.dumps(listing(os.path.expanduser('~/%s/oracle/golden'))))\n" % remote.REPO)
    rc, out, err = remote.ssh(vm, "python3 -I -", stdin=script.encode(), check=False)
    if rc != 0:
        raise SystemExit(f"[backup] listing {vm} failed ({rc}): {err[-1500:].decode(errors='replace')}")
    return json.loads(out.decode())


def differing(remote_entries, local_entries):
    """VM entries whose logical name is missing on the PC or whose logical size differs (the files to pull).

    When the PC has both a plain and a gz copy of a name, the plain one's size is the one compared.
    """
    have = {}
    for e in local_entries:
        have.setdefault(e["name"], set()).add(e["size"])
    return [e for e in remote_entries if e["size"] not in have.get(e["name"], ())]


# ---------------------------------------------------------------- helpers
def safe_rel(name):
    """A manifest name must be a plain relative path (no drive, no '..', no absolute)."""
    p = PurePosixPath(name)
    if (not name or p.is_absolute() or "\\" in name or any(part in ("", ".", "..") for part in name.split("/"))):
        raise ValueError(f"unsafe name in manifest: {name!r}")
    return Path(*p.parts)


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    return h.hexdigest()


def read_manifest(dest):
    entries = {}
    p = dest / MANIFEST
    if not p.is_file():
        return entries
    for line in p.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        name, stored, mode, size, mtime, sha = line.split("\t")
        entries[name] = {"name": name, "stored": stored, "mode": mode, "size": int(size), "mtime": int(mtime),
                         "sha256": sha}
    return entries


def write_manifest(dest, entries):
    dest.mkdir(parents=True, exist_ok=True)
    lines = ["# backup_goldens manifest v1: name, stored, mode (copy|gzip), size, mtime, sha256",
             "# mode copy: stored is the file; gzip: stored is gzip of the file (gunzip to restore)"]
    for name in sorted(entries):
        e = entries[name]
        lines.append(f"{e['name']}\t{e['stored']}\t{e['mode']}\t{e['size']}\t{e['mtime']}\t{e['sha256']}")
    tmp = dest / (MANIFEST + TMP_SUFFIX)
    tmp.write_text("\n".join(lines) + "\n", encoding="utf-8")
    os.replace(tmp, dest / MANIFEST)


def gzip_target_ok(raw, size, min_mb):
    return raw.endswith(".golden") and raw.rsplit("/", 1)[-1] not in golden_gz.DIRECT and size >= min_mb * (1 << 20)


def human(n):
    return f"{n / (1 << 30):.2f} GB" if n >= 1 << 30 else f"{n / (1 << 20):.1f} MB"


# ---------------------------------------------------------------- mirror (PC -> backup)
def plan_mirror(golden, dest, min_mb):
    """(to_copy, unchanged): to_copy is a list of (entry, mode, stored) for the files that need a copy."""
    man = read_manifest(dest)
    to_copy, unchanged = [], []
    for e in listing(golden):
        raw = e["raw"]
        mode = "gzip" if gzip_target_ok(raw, e["rawsize"], min_mb) else "copy"
        stored = raw + ".gz" if mode == "gzip" else raw
        old = man.get(raw)
        if (old and old["size"] == e["rawsize"] and old["mtime"] == e["mtime"] and old["stored"] == stored
                and (dest / safe_rel(stored)).is_file()):
            unchanged.append(raw)
        else:
            to_copy.append((e, mode, stored))
    return to_copy, unchanged


def copy_one(src, mode, stored, dest, raw, rawsize, mtime):
    """Copy/gzip one source file into dest with a verified temp file. Returns the manifest entry, or None if the source
    changed while it was read (the temp file is then discarded)."""
    target = dest / safe_rel(stored)
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + TMP_SUFFIX)
    h = hashlib.sha256()
    if mode == "gzip":
        with open(src, "rb") as f, gzip.open(tmp, "wb", compresslevel=6) as g:
            for b in iter(lambda: f.read(1 << 22), b""):
                h.update(b)
                g.write(b)
        with gzip.open(tmp, "rb") as f:
            got = hashlib.sha256()
            for b in iter(lambda: f.read(1 << 22), b""):
                got.update(b)
        ok = got.hexdigest() == h.hexdigest()
    else:
        with open(src, "rb") as f, open(tmp, "wb") as g:
            for b in iter(lambda: f.read(1 << 22), b""):
                h.update(b)
                g.write(b)
        ok = sha256_file(tmp) == h.hexdigest()
    st = os.stat(src)
    if not ok or st.st_size != rawsize or int(st.st_mtime) != mtime:
        tmp.unlink()
        print(f"[backup] SKIP {raw}: changed while copying or the check failed", file=sys.stderr)
        return None
    os.replace(tmp, target)
    return {"name": raw, "stored": stored, "mode": mode, "size": rawsize, "mtime": mtime, "sha256": h.hexdigest()}


def mirror(golden, dest, min_mb, dry_run):
    if not golden.is_dir():
        raise SystemExit(f"[backup] no golden dir at {golden}")
    to_copy, unchanged = plan_mirror(golden, dest, min_mb)
    total = sum(e["rawsize"] for e, _, _ in to_copy)
    print(f"[backup] {golden} -> {dest}: {len(to_copy)} to copy ({human(total)}), {len(unchanged)} unchanged")
    if dry_run:
        for e, mode, stored in to_copy[:40]:
            print(f"  would copy {e['raw']} -> {stored} ({mode}, {e['rawsize']} bytes)")
        return 0
    dest.mkdir(parents=True, exist_ok=True)
    man = read_manifest(dest)
    failed = 0
    for i, (e, mode, stored) in enumerate(to_copy, 1):
        try:
            ent = copy_one(golden / safe_rel(e["raw"]), mode, stored, dest, e["raw"], e["rawsize"], e["mtime"])
        except FileNotFoundError:
            # deleted since the listing (a capture replacing its golden, a porter's .bak): skip, the next run sees it
            ent = None
        if ent is None:
            failed += 1
            continue
        man[ent["name"]] = ent
        if i % 50 == 0:
            write_manifest(dest, man)
            print(f"[backup] {i}/{len(to_copy)}", flush=True)
    write_manifest(dest, man)
    print(f"[backup] done: {len(to_copy) - failed} copied, {failed} skipped (changed while copying)")
    return 1 if failed else 0


# ---------------------------------------------------------------- restore (backup -> PC)
def restore(golden, dest, force, dry_run):
    man = read_manifest(dest)
    if not man:
        raise SystemExit(f"[backup] no {MANIFEST} in {dest}")
    counts = {"restored": 0, "identical": 0, "refused": 0, "error": 0}
    for name in sorted(man):
        e = man[name]
        target = golden / safe_rel(name)
        if target.is_file():
            if sha256_file(target) == e["sha256"]:
                counts["identical"] += 1
                continue
            if int(target.stat().st_mtime) > e["mtime"] and not force:
                print(f"[backup] REFUSE {name}: local file is newer than the backup (use --force)", file=sys.stderr)
                counts["refused"] += 1
                continue
        if dry_run:
            print(f"  would restore {name} ({e['mode']}, {e['size']} bytes)")
            counts["restored"] += 1
            continue
        if restore_one(dest, e, target):
            counts["restored"] += 1
        else:
            counts["error"] += 1
    print("[backup] restore: " + ", ".join(f"{k} {v}" for k, v in counts.items()))
    return 1 if counts["refused"] or counts["error"] else 0


def restore_one(dest, e, target):
    src = dest / safe_rel(e["stored"])
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + TMP_SUFFIX)
    h = hashlib.sha256()
    opener = gzip.open if e["mode"] == "gzip" else open
    with opener(src, "rb") as f, open(tmp, "wb") as g:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
            g.write(b)
    if h.hexdigest() != e["sha256"]:
        tmp.unlink()
        print(f"[backup] ERROR {e['name']}: restored bytes do not match the manifest sha256", file=sys.stderr)
        return False
    os.utime(tmp, (e["mtime"], e["mtime"]))
    os.replace(tmp, target)
    return True


# ---------------------------------------------------------------- VM pull
def pull_from_stream(fileobj, wanted, dest):
    """Extract the members named in `wanted` ({raw name: expected size}) from a tar stream into dest.

    Only plain files whose names are wanted and whose sizes match are written (the VM may have changed a file since the
    listing). Returns {raw name: manifest entry} for the files written.
    """
    got = {}
    with tarfile.open(fileobj=fileobj, mode="r|") as tf:
        for m in tf:
            if not m.isfile():
                continue
            name = m.name
            if name not in wanted:
                print(f"[backup] ignored unexpected member {m.name!r}", file=sys.stderr)
                continue
            if m.size != wanted[name]:
                print(f"[backup] SKIP {name}: size changed on the VM since the listing", file=sys.stderr)
                continue
            target = dest / safe_rel(name)
            target.parent.mkdir(parents=True, exist_ok=True)
            tmp = target.with_name(target.name + TMP_SUFFIX)
            src = tf.extractfile(m)
            h = hashlib.sha256()
            with open(tmp, "wb") as g:
                for b in iter(lambda: src.read(1 << 22), b""):
                    h.update(b)
                    g.write(b)
            os.replace(tmp, target)
            got[name] = {"name": name, "stored": name, "mode": "copy", "size": m.size, "mtime": int(m.mtime),
                         "sha256": h.hexdigest()}
    return got


def pull_vm(vm, golden, dest, dry_run):
    remote_entries = remote_listing(vm)
    local_entries = listing(golden)
    todo = differing(remote_entries, local_entries)
    total = sum(e["rawsize"] for e in todo)
    print(f"[backup] {vm}: {len(remote_entries)} files on the VM, {len(todo)} differ from the PC ({human(total)})")
    for e in todo[:40]:
        print(f"  {e['raw']} ({e['rawsize']} bytes)")
    if dry_run:
        return 0
    dest.mkdir(parents=True, exist_ok=True)
    man = read_manifest(dest)
    key, dest_host = remote._ssh_base(vm)
    base = f"~/{remote.REPO}/oracle/golden"
    got_total = 0
    for i in range(0, len(todo), VM_BATCH):
        batch = todo[i:i + VM_BATCH]
        names = " ".join(shlex.quote(e["raw"]) for e in batch)
        cmd = f"cd {base} && tar -cf - -- {names}"
        p = subprocess.Popen(["ssh", *remote._opts(key), dest_host, cmd], stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE)
        got = pull_from_stream(p.stdout, {e["raw"]: e["rawsize"] for e in batch}, dest)
        p.stdout.close()
        err = p.stderr.read().decode(errors="replace")
        if p.wait() != 0:
            raise SystemExit(f"[backup] tar over ssh failed for {vm}: {err[-1500:]}")
        for name, ent in got.items():
            man[name] = ent
            got_total += ent["size"]
        write_manifest(dest, man)
        print(f"[backup] {vm}: {min(i + VM_BATCH, len(todo))}/{len(todo)} files", flush=True)
    print(f"[backup] {vm}: pulled {len(todo)} files ({human(got_total)}) into {dest}")
    return 0


# ---------------------------------------------------------------- CLI
def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--vm", choices=sorted(remote.VMS), help="pull this VM's goldens that the PC lacks")
    ap.add_argument("--golden", help="the PC golden dir (default: the main checkout's oracle/golden)")
    ap.add_argument("--dest", help=f"backup dir (default {DEFAULT_DEST}; for --vm: D:/mc-golden-backup/<vm>)")
    ap.add_argument("--restore", action="store_true", help="copy the backup back into the golden dir")
    ap.add_argument("--force", action="store_true", help="with --restore: overwrite local files newer than the backup")
    ap.add_argument("--min-mb", type=float, default=0.0,
                    help="gzip plain .golden files at least this big (default 0: all of them)")
    ap.add_argument("--dry-run", action="store_true", help="list what would be copied, touch nothing")
    a = ap.parse_args(argv)
    if a.vm and a.restore:
        ap.error("--vm and --restore do not combine")
    golden = Path(a.golden) if a.golden else worktree.main_root() / "oracle" / "golden"
    if a.vm:
        dest = Path(a.dest) if a.dest else Path("D:/mc-golden-backup") / a.vm
        return pull_vm(a.vm, golden, dest, a.dry_run)
    dest = Path(a.dest) if a.dest else Path(DEFAULT_DEST)
    if a.restore:
        return restore(golden, dest, a.force, a.dry_run)
    return mirror(golden, dest, a.min_mb, a.dry_run)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
