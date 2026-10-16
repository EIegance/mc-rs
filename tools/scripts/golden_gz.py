#!/usr/bin/env python3
"""
golden_gz.py - compress large plain goldens to <name>.golden.gz to save disk (the VMs have 250 GB).

mc_golden reads either form (`load` and `Lines` take the plain file when it exists, else the .gz), and oracle.py removes a
stale .gz when it captures the plain file again. Each .gz is checked by decompressing it and comparing the SHA-256 with
the plain file's before the plain file is deleted. Goldens read directly by path (not through mc_golden) are skipped.

In a worktree the default DIR is its overlay (oracle/golden-overlay, golden_paths.py); compress the shared dir from the main
checkout, or pass it explicitly.

Usage: python -I tools/scripts/golden_gz.py [--min-mb 5] [--idle-min 15] [--dry-run] [DIR]
"""
import argparse
import gzip
import hashlib
import shutil
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
# read by path, not through mc_golden: crates/mc-net/tests/oracle_packets.rs and the gen_*.py table generators
DIRECT = {"packets.golden", "blocks.golden", "decorators.golden", "items.golden", "recipes.golden", "worldcmds2.golden"}


def sha256_stream(f):
    h = hashlib.sha256()
    for b in iter(lambda: f.read(1 << 22), b""):
        h.update(b)
    return h.hexdigest()


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("dir", nargs="?", default=str(golden_paths.write_dir(ROOT)),
                    help="default: this checkout's own golden dir (the overlay in a worktree, the shared dir in the main checkout)")
    ap.add_argument("--min-mb", type=float, default=5.0)
    ap.add_argument("--idle-min", type=float, default=15.0, help="skip files modified more recently (a capture may be writing)")
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args(argv)
    now = time.time()
    saved = 0
    for p in sorted(Path(a.dir).glob("*.golden")):
        st = p.stat()
        if p.name in DIRECT or st.st_size < a.min_mb * (1 << 20) or now - st.st_mtime < a.idle_min * 60:
            continue
        gz = p.with_name(p.name + ".gz")
        if a.dry_run:
            print(f"would compress {p.name} ({st.st_size >> 20} MB)")
            continue
        tmp = gz.with_name(gz.name + ".tmp")
        with open(p, "rb") as src, gzip.open(tmp, "wb", compresslevel=6) as dst:
            shutil.copyfileobj(src, dst, 1 << 22)
        with open(p, "rb") as f:
            want = sha256_stream(f)
        with gzip.open(tmp, "rb") as f:
            got = sha256_stream(f)
        if want != got or p.stat().st_mtime != st.st_mtime:
            tmp.unlink()
            print(f"SKIP {p.name}: changed while compressing or the check failed", file=sys.stderr)
            continue
        tmp.replace(gz)
        p.unlink()
        saved += st.st_size - gz.stat().st_size
        print(f"{p.name}: {st.st_size >> 20} MB -> {gz.stat().st_size >> 20} MB")
    print(f"[golden_gz] saved {saved / (1 << 30):.1f} GB")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
