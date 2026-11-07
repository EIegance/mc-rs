#!/usr/bin/env python3
"""
nightly_install.py - installs the unattended nightly gate on the Azure VM (QUEUE HZW-5), from the PC. It copies
tools/scripts/nightly.py to ~/mcwt/nightly/nightly.py there and sets the VM's crontab line for 09:00 UTC. Idempotent: the
line is marked `# mcrs-nightly` and is replaced in place, never duplicated; a run that changes nothing writes nothing.
Run it again after changing nightly.py (it re-copies the file). The VM's clock must be UTC (checked).

  python -I tools/scripts/nightly_install.py [--vm azure] [--time 09:00] [--dry-run] [--uninstall]

  --dry-run    print the crontab that would be written, copy nothing
  --uninstall  remove the line (the copied files stay)
  --time HH:MM the UTC start (default 09:00)
"""
import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import remote  # noqa: E402  (ssh / scp_to: the PC's plumbing for the VMs)

SCRIPT = Path(__file__).resolve().parent / "nightly.py"
MARK = "# mcrs-nightly"
VM_DIR = "mcwt/nightly"  # relative to the VM user's home (scp and the crontab line both use it)
DEFAULT_TIME = "09:00"


def cron_line(hhmm=DEFAULT_TIME):
    """The crontab line for a UTC time HH:MM."""
    try:
        h, m = (int(x) for x in hhmm.split(":"))
    except ValueError:
        raise SystemExit(f"[nightly_install] --time must be HH:MM, got {hhmm!r}")
    if not (0 <= h < 24 and 0 <= m < 60):
        raise SystemExit(f"[nightly_install] --time out of range: {hhmm!r}")
    return (f"{m} {h} * * * python3 -I $HOME/{VM_DIR}/nightly.py >> $HOME/{VM_DIR}/cron.log 2>&1 {MARK}")


def merge_crontab(existing, line):
    """The crontab text with the marked line set to `line`: replaced where the first marked line stood (the other marked
    lines are dropped), appended when there is none. The text ends with one newline; equal input gives equal output."""
    out, placed = [], False
    for ln in existing.splitlines():
        if MARK in ln:
            if not placed:
                out.append(line)
                placed = True
            continue
        out.append(ln)
    if not placed:
        out.append(line)
    return "\n".join(out).rstrip("\n") + "\n"


def normal_crontab(text):
    """The text as merge_crontab writes it (one trailing newline; empty stays empty)."""
    return (text.rstrip("\n") + "\n") if text.strip() else ""


def remove_crontab(existing):
    """The crontab text without the marked lines (empty text when nothing else is left)."""
    kept = [ln for ln in existing.splitlines() if MARK not in ln]
    return ("\n".join(kept).rstrip("\n") + "\n") if kept else ""


def read_crontab(vm):
    _, out, _ = remote.ssh(vm, "crontab -l 2>/dev/null || true")
    return out.decode("utf-8", "replace")


def write_crontab(vm, text):
    remote.ssh(vm, "crontab -", stdin=text.encode("utf-8"))


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--vm", choices=sorted(remote.VMS), default=remote.DEFAULT_VM)
    ap.add_argument("--time", default=DEFAULT_TIME)
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--uninstall", action="store_true")
    a = ap.parse_args(argv)
    line = cron_line(a.time)
    existing = read_crontab(a.vm)
    if a.uninstall:
        new = remove_crontab(existing)
        if a.dry_run:
            print(new or "(empty crontab)", end="")
        elif new != existing:
            write_crontab(a.vm, new)
            print(f"[nightly_install] {a.vm}: nightly line removed")
        else:
            print(f"[nightly_install] {a.vm}: no nightly line to remove")
        return 0
    if a.dry_run:
        print(merge_crontab(existing, line), end="")
        return 0
    _, date, _ = remote.ssh(a.vm, "date +%Z")
    if date.decode().strip() != "UTC":
        raise SystemExit(f"[nightly_install] {a.vm} clock is not UTC ({date.decode().strip()}): the line would fire at the wrong time")
    _, cron, _ = remote.ssh(a.vm, "systemctl is-active cron || true")
    if cron.decode().strip() != "active":
        raise SystemExit(f"[nightly_install] cron is not active on {a.vm}")
    remote.ssh(a.vm, f"mkdir -p ~/{VM_DIR}")
    remote.scp_to(a.vm, SCRIPT, f"{VM_DIR}/nightly.py")
    new = merge_crontab(existing, line)
    if new != normal_crontab(existing):
        write_crontab(a.vm, new)
        print(f"[nightly_install] {a.vm}: crontab set: {line}")
    else:
        print(f"[nightly_install] {a.vm}: crontab already has the line (unchanged)")
    print(f"[nightly_install] {a.vm}: {VM_DIR}/nightly.py updated; check: remote.py nightly --vm {a.vm}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
