#!/usr/bin/env python3
"""
queue_archive.py - keeps docs/QUEUE.md to the open rows (workflow review 2, 2026-11-10).

Moves every table row whose status cell (the last cell, or the text right after the id) starts with landed / done / closed / dropped / superseded / merged /
shelved / no-go to docs/history/queue-YYYY-MM.md, VERBATIM (ids stay greppable: `grep -n PERF-FLIGHT docs/history/queue-*.md`).
Each moved row goes under a `### <section header>` heading of the archive; a section whose table has no row left after the move
goes over whole (its header and intro text), so QUEUE.md keeps no empty tables. Rows marked PARTLY, `todo`, `running`, notes and
bullets stay. Re-runnable: rows already in the archive file are not added twice.

  python -I tools/scripts/queue_archive.py [--dry-run] [--queue docs/QUEUE.md] [--out docs/history/queue-YYYY-MM.md]
"""
import argparse
import datetime
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CLOSED = re.compile(r"^\W*(landed|done|closed|dropped|superseded|merged|shelved|no-go|accepted|not reproduced|re-checked)\b", re.I)


def status_cell(line):
    """The last cell of a table row, or None for a line that is not a table row (or a header / separator row)."""
    if not line.startswith("|"):
        return None
    cells = [c.strip() for c in line.strip().rstrip("|").split("|")[1:]]
    if not cells or all(re.fullmatch(r":?-{3,}:?", c) for c in cells if c):
        return None
    return cells[-1]


def is_closed_row(line):
    """Closed = the last cell (the Status column) or the second cell (older tables: `| Q1 | landed abc. Was: ... |`) starts
    with a closing word."""
    s = status_cell(line)
    if s is None:
        return False
    second = [c.strip() for c in line.strip().rstrip("|").split("|")[1:]][1:2]
    return bool(CLOSED.match(s)) or any(CLOSED.match(c) for c in second)


def is_data_row(line):
    s = status_cell(line)
    return s is not None and s.lower() != "status"


def split_sections(lines):
    """[(header line or None, [lines])]: the text before the first `## ` heading is the section None."""
    out = [[None, []]]
    for ln in lines:
        if ln.startswith("## "):
            out.append([ln, []])
        else:
            out[-1][1].append(ln)
    return out


OPEN = re.compile(r"^\W*(todo|running|next|plan|spec|partly|low|later|waiting|queued)\b", re.I)


def is_open_row(line):
    s = status_cell(line)
    if s is None:
        return False
    cells = [c.strip() for c in line.strip().rstrip("|").split("|")[1:]]
    return bool(OPEN.match(s)) or any(OPEN.match(c) for c in cells[1:2])


def header_date(header):
    m = re.search(r"(20\d\d)-(\d\d)-(\d\d)", header or "")
    return datetime.date(int(m[1]), int(m[2]), int(m[3])) if m else None


def archive(text, existing="", today=None, stale_days=14):
    """(new queue text, archive text to append, number of rows moved). Pure: no file access. A dated section (`## ... 2026-10-21`)
    older than `stale_days` days (0 = never) whose table has no open row (todo / running / next / plan / spec / partly ...) goes
    over whole, even when some rows are not marked closed (an old playtest list: its leftovers are history, not work)."""
    seen = set(existing.split("\n"))
    today = today or datetime.date.today()
    kept, moved, n_moved = [], [], 0
    for header, body in split_sections(text.split("\n")):
        rows = [ln for ln in body if is_closed_row(ln)]
        data_left = [ln for ln in body if is_data_row(ln) and not is_closed_row(ln)]
        d = header_date(header)
        if stale_days and d and (today - d).days > stale_days \
                and not any(is_open_row(ln) for ln in body):
            data_left = []
            rows = [ln for ln in body if is_data_row(ln)] or [ln for ln in body if ln.strip()]
        if header is not None and rows and not data_left:
            # the whole table is closed: the section (header, intro, rows) goes over in one piece
            chunk = [header] + [ln for ln in body if ln.strip()]
            new = [ln for ln in chunk if ln not in seen or ln == header]
            moved.append(new)
            n_moved += len(rows)
            continue
        if rows:
            moved.append(["## " + (header[3:] if header else "(top)") + " (rows)"] + [ln for ln in rows if ln not in seen])
            n_moved += len(rows)
            body = [ln for ln in body if not is_closed_row(ln)]
        if header is not None:
            kept.append(header)
        kept.extend(body)
    out_text = "\n".join(kept)
    out_text = re.sub(r"\n{3,}", "\n\n", out_text)
    arch = []
    for chunk in moved:
        if any(ln not in seen for ln in chunk[1:]):
            arch.append("\n".join(chunk))
    return out_text, "\n\n".join(arch), n_moved


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--queue", default=str(ROOT / "docs" / "QUEUE.md"))
    ap.add_argument("--out", default=None, help="archive file (default docs/history/queue-<YYYY-MM>.md)")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--stale-days", type=int, default=14,
                    help="a dated section older than this with no open row goes over whole (0 = off; default 14)")
    a = ap.parse_args(argv)
    qp = Path(a.queue)
    today = datetime.date.today()
    op = Path(a.out) if a.out else ROOT / "docs" / "history" / f"queue-{today:%Y-%m}.md"
    text = qp.read_text(encoding="utf-8").replace("\r\n", "\n")
    existing = op.read_text(encoding="utf-8") if op.exists() else ""
    new_q, arch, n = archive(text, existing, today, a.stale_days)
    print(f"queue_archive: {n} closed rows moved; QUEUE.md {len(text.encode())} -> {len(new_q.encode())} bytes "
          f"(archive {op})")
    if a.dry_run or not arch:
        return 0
    head = "" if existing else f"# Queue archive {today:%Y-%m} (closed rows moved verbatim from docs/QUEUE.md by queue_archive.py)\n"
    block = f"\n\n<!-- archived {today.isoformat()} -->\n{arch}\n"
    op.parent.mkdir(parents=True, exist_ok=True)
    op.write_text((existing if existing else head) + block, encoding="utf-8")
    qp.write_text(new_q.rstrip("\n") + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
