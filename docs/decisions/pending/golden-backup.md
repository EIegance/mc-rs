## D-pending: golden data backup and VM pull (`tools/scripts/backup_goldens.py`)

**What.** A script that keeps a second copy of `oracle/golden` (27 GB on the PC) on another disk, and pulls the cloud VMs'
goldens that the PC lacks. Default PC backup dir `D:/mc-golden-backup/pc`; VM dir `D:/mc-golden-backup/<vm>`.
- Mirror: only new or changed files (source size and whole-second mtime against `MANIFEST.txt`). Plain `*.golden` files
  outside `golden_gz.DIRECT` are stored as `<name>.golden.gz` (mode `gzip`), every other file byte for byte (mode `copy`).
  Each copy is verified by reading it back (gzip: decompressed) against the source SHA-256, and the source must not change
  while it is read. Nothing is deleted.
- `--restore`: copies back into the golden dir; identical files are skipped; a local file newer than the backed-up mtime is
  refused unless `--force`; restored files get the backed-up mtime.
- `--vm gcp|oracle`: lists the VM's goldens with the same listing code (run by `python3 -I` on the VM over ssh stdin) and
  pulls only the files whose logical name (without `.gz`) or size is missing on the PC. Logical size of a `.gz` is the gzip
  ISIZE trailer, so a gzipped VM copy compares with the PC's plain copy.

**Why.** Review 2.6 / item 8: the goldens have no backup, the VMs' credits end within a week, and the Linux goldens and the
GCP push gate depend on the VMs. The text goldens are gzipped on the backup disk to save space (ratio not measured yet).

**Alternatives.** rsync over ssh (not installed in Git Bash here; would need cygpath translation for D:): not used.
Tar stream over the existing ssh plumbing (`remote.py` VMS / REPO / `_opts`) was chosen: it needs nothing new, and the
extraction is checked against the listed sizes. Compressing all goldens in place (golden_gz.py) was rejected: the PC
copy must stay plain for the tests that read goldens directly.
Symlinks and junctions inside a golden dir are skipped, never followed; the default source is the main checkout's
`oracle/golden` even when run from a worktree (whose `oracle/golden` is a junction).

**Evidence.** `python -I tools/scripts/test_backup_goldens.py`: 12 tests (junction and gzip listing, mirror idempotence,
change detection, dry run writes nothing, restore round trip, newer-file refusal, corrupt backup detected, unsafe manifest
names refused, the VM tar stream takes only wanted and size-matching members, differing() by name and size). Dry runs on
the real data only (no writes): PC mirror lists 2372 files (26.55 GB) to copy; `--vm gcp --dry-run` lists 342 VM files,
40 differing (307.5 MB).

**Open.** Not run yet, as the brief asked: the full PC mirror (26.5 GB to D:), the VM pulls, and a restore on the real
data. The oracle VM dry run is not done.
