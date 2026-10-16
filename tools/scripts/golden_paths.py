#!/usr/bin/env python3
"""
golden_paths.py - where the oracle goldens live, and the per-worktree overlay (one place for every script).

A worktree (an agent's checkout on the PC, a snapshot ~/mcwt/s-<name> on a VM) has `oracle/golden` linked to the shared
golden dir of the main checkout (worktree.py LINKS), so a recapture there used to change the goldens under everybody. Now:

  write dir   <root>/oracle/golden-overlay/   in a worktree (gitignored): captures, screen captures, golden_gz, MANIFEST
              <root>/oracle/golden/           in the main checkout (the shared dir itself)
  read        the overlay first, then the shared dir; a name is `x.golden` or `x.golden.gz` (plain wins within a dir)
  promote     land.py moves the overlay of each landed branch into the shared dir (PC and VMs): `promote()` below

The overlay is in use when `<root>/oracle/golden` is a link / junction (a linked worktree), or MCR_GOLDEN_OVERLAY=1; the
env var 0 switches it off (remote.py sets it for jobs started from the main checkout, whose captures go to the shared dir).
The Rust side (crates/mc-golden) has the same lookup: overlay dir first when it exists, then the shared dir.

stdlib only (it is also sent to the VMs): `python3 -I golden_paths.py promote OVERLAY SHARED` prints `PROMOTED <n> <bytes>`.
"""
import hashlib
import os
import shutil
import sys
from pathlib import Path

OVERLAY = "golden-overlay"
MANIFEST = "MANIFEST.sha256"
NESTED = {"screens"}  # dirs of per-scene dirs: promoted entry by entry
ENV = "MCR_GOLDEN_OVERLAY"
def repo_root_of(file):
    """The checkout root two levels above `file` (tools/scripts/golden_paths.py), or None when the file sits shallower: the
    VM's promote copies this file to /tmp/golden_paths.XXXXXX.py, where parents[2] does not exist (an import-time IndexError
    that broke every VM promotion). The explicit-path CLI / promote() never need the root."""
    parents = Path(file).resolve().parents
    return parents[2] if len(parents) > 2 else None


ROOT = repo_root_of(__file__)


def is_link(p):
    """A symlink or (Windows) junction, without following it."""
    p = str(p)
    if os.path.islink(p):
        return True
    try:
        return bool(os.lstat(p).st_file_attributes & 0x400)  # FILE_ATTRIBUTE_REPARSE_POINT (Windows only)
    except (OSError, AttributeError):
        return False


def _root(root):
    if root is None:
        raise SystemExit("golden_paths: this copy is not under tools/scripts/, so it has no checkout root; "
                         "use the explicit-path CLI (promote OVERLAY SHARED)")
    return Path(root)


def shared_dir(root=ROOT):
    return _root(root) / "oracle" / "golden"


def overlay_dir(root=ROOT):
    return _root(root) / "oracle" / OVERLAY


def overlay_active(root=ROOT, env=None):
    v = (os.environ if env is None else env).get(ENV, "")
    if v in ("0", "1"):
        return v == "1"
    return is_link(shared_dir(root))


def write_dir(root=ROOT, env=None):
    """Where captures go: the overlay in a worktree, the shared dir in the main checkout."""
    return overlay_dir(root) if overlay_active(root, env) else shared_dir(root)


def read_dirs(root=ROOT, env=None):
    """The dirs a golden is looked up in, in order: the overlay (when in use and present), then the shared dir."""
    out = [overlay_dir(root)] if overlay_active(root, env) and overlay_dir(root).is_dir() else []
    return out + [shared_dir(root)]


def find_in(dirs, name):
    """The first existing `name` or `name.gz` (a file or a dir) in `dirs`; plain wins within a dir. None when absent."""
    for d in dirs:
        for cand in (Path(d) / name, Path(d) / (name + ".gz")):
            if cand.exists():
                return cand
    return None


def find(name, root=ROOT, env=None):
    return find_in(read_dirs(root, env), name)


def find_or_shared(name, root=ROOT, env=None):
    """find(), else the shared dir's path for `name` (so a missing golden gives the usual 'cannot read' error)."""
    return find(name, root, env) or shared_dir(root) / name


def names(root=ROOT, env=None):
    """Logical golden file names over the read dirs (`x.golden` also for a lone `x.golden.gz`), sorted."""
    out = set()
    for d in read_dirs(root, env):
        if Path(d).is_dir():
            for p in Path(d).iterdir():
                if p.name.endswith(".golden"):
                    out.add(p.name)
                elif p.name.endswith(".golden.gz"):
                    out.add(p.name[:-3])
    return sorted(out)


def other_variant(name):
    """`x.golden` <-> `x.golden.gz` (None for any other file)."""
    if name.endswith(".golden"):
        return name + ".gz"
    if name.endswith(".golden.gz"):
        return name[:-3]
    return None


def sha256_file(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    return h.hexdigest()


def read_manifest(path):
    """{name: hash} of a MANIFEST.sha256 (`<hash>  <name>` lines), in file order."""
    out = {}
    try:
        for ln in Path(path).read_text().splitlines():
            h, _, n = ln.partition("  ")
            if h and n:
                out[n] = h
    except OSError:
        pass
    return out


def merge_manifest(path, entries, drop=()):
    """Rewrites the manifest at `path`: `entries` ({name: hash}) replace or are added, `drop` names are removed."""
    cur = read_manifest(path)
    for n in drop:
        cur.pop(n, None)
    cur.update(entries)
    with open(path, "w", newline="\n") as f:
        f.write("".join(f"{h}  {n}\n" for n, h in cur.items()))


def dir_bytes(d):
    """(files, bytes) under d, not following links."""
    n = total = 0
    for top, dirs, files in os.walk(d, followlinks=False):
        for f in files:
            try:
                total += os.lstat(os.path.join(top, f)).st_size
                n += 1
            except OSError:
                pass
    return n, total


def _move(src, dst):
    """src -> dst (a file or dir; dst is replaced): a rename, else (another filesystem) a copy next to dst then a rename."""
    src, dst = Path(src), Path(dst)
    try:
        os.replace(src, dst)
        return
    except OSError:
        if not src.exists():
            raise
    tmp = dst.with_name(".promote-" + dst.name)
    if tmp.is_dir():
        shutil.rmtree(tmp)
    elif tmp.exists():
        tmp.unlink()
    if src.is_dir():
        shutil.copytree(src, tmp)
        os.replace(tmp, dst)
        shutil.rmtree(src)
    else:
        shutil.copy2(src, tmp)
        os.replace(tmp, dst)
        src.unlink()


def promote(overlay, shared):
    """Moves everything in the overlay dir into the shared dir (a golden file replaces the same name there and removes its
    other `.gz` / plain variant; a dir such as screens/<scene> is replaced as a whole) and merges the overlay's manifest
    entries into the shared MANIFEST.sha256. Returns (promoted names, bytes, failed {name: error}); what fails (a file a
    test holds open on Windows) stays in the overlay."""
    overlay, shared = Path(overlay), Path(shared)
    if not overlay.is_dir() or is_link(overlay):
        return [], 0, {}
    shared.mkdir(parents=True, exist_ok=True)
    ov_manifest = read_manifest(overlay / MANIFEST)
    done, total, failed, entries, drop = [], 0, {}, {}, []
    for p in sorted(overlay.iterdir()):
        n = p.name
        if n == MANIFEST or n.endswith(".tmp") or n.startswith(".promote-"):
            continue
        if n in NESTED and p.is_dir() and not is_link(p):
            # a container of per-scene dirs (screens/<scene>): promote its entries one by one, never the container as a
            # whole (replacing it wiped every other scene's capture on 2026-10-16)
            sub_done, sub_total, sub_failed = promote(p, shared / n)
            done += [f"{n}/{x}" for x in sub_done]
            total += sub_total
            failed.update({f"{n}/{k}": v for k, v in sub_failed.items()})
            try:
                p.rmdir()
            except OSError:
                pass
            continue
        size = dir_bytes(p)[1] if p.is_dir() and not is_link(p) else p.stat().st_size
        try:
            if p.is_dir() and (shared / n).exists():
                old = shared / (".promote-old-" + n)
                if old.exists():
                    shutil.rmtree(old)
                os.replace(shared / n, old)
                try:
                    _move(p, shared / n)
                except OSError:
                    os.replace(old, shared / n)
                    raise
                shutil.rmtree(old, ignore_errors=True)
            else:
                _move(p, shared / n)
        except OSError as e:
            failed[n] = str(e)
            continue
        done.append(n)
        total += size
        v = other_variant(n)
        if v:
            (shared / v).unlink(missing_ok=True)
            drop.append(v)
            entries[n] = ov_manifest.get(n) or sha256_file(shared / n)
    if entries or drop:
        merge_manifest(shared / MANIFEST, entries, drop)
    if not failed:
        (overlay / MANIFEST).unlink(missing_ok=True)
        try:
            overlay.rmdir()
        except OSError:
            pass
    return done, total, failed


def main(argv):
    if len(argv) == 3 and argv[0] == "promote":
        done, total, failed = promote(argv[1], argv[2])
        for n, e in failed.items():
            print(f"FAILED {n}: {e}")
        print(f"PROMOTED {len(done)} {total}" + (": " + ", ".join(done[:20]) + (" ..." if len(done) > 20 else "") if done else ""))
        return 1 if failed else 0
    if len(argv) == 2 and argv[0] == "size":
        print("%d %d" % dir_bytes(argv[1]))
        return 0
    raise SystemExit("usage: golden_paths.py promote OVERLAY SHARED | size DIR")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
