#!/usr/bin/env python3
"""
pace.py - the hourly usage check in ONE output line (workflow review 2, 2026-11-10; rule: the /pace skill).

  python -I tools/scripts/pace.py USED_PCT [--rate R] [--now ISO] [--queue docs/QUEUE.md]

USED_PCT is the weekly "all models" usage now. The weekly limit resets Tue 03:00 UTC. Line = 99.9 - rate x hours_left, with
rate = 99.9 / 168 %/h for a week that started at 0 % (--rate overrides: (99.9 - used at week start) / hours of that week).
Prints `GO` (at or under the line: start the next item, up to three Sonnets + Haikus) or `HOLD` (over it: exactly one agent
running, nothing new), the numbers, and the first open `todo` row of docs/QUEUE.md (id + 120 chars) so the hourly turn needs no
QUEUE read and no skill load.
"""
import argparse
import datetime
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = 99.9
WEEK_H = 168.0


def next_reset(now):
    """The next Tuesday 03:00 UTC strictly after `now` (aware UTC datetime)."""
    d = now.replace(hour=3, minute=0, second=0, microsecond=0)
    d += datetime.timedelta(days=(1 - d.weekday()) % 7)  # Tuesday = 1
    if d <= now:
        d += datetime.timedelta(days=7)
    return d


def check(used, now, rate=None):
    """(verdict, line %, hours left, rate %/h, margin %) - margin > 0 = under the line."""
    hours = (next_reset(now) - now).total_seconds() / 3600.0
    rate = TARGET / WEEK_H if rate is None else rate
    line = TARGET - rate * hours
    return ("GO" if used <= line else "HOLD"), line, hours, rate, line - used


def first_todo(queue_text):
    """`ID: brief` of the first table row whose last cell starts with `todo`, or None."""
    for ln in queue_text.splitlines():
        if not ln.startswith("|"):
            continue
        cells = [c.strip() for c in ln.strip().rstrip("|").split("|")[1:]]
        if len(cells) >= 3 and re.match(r"^todo\b", cells[-1], re.I):
            return f"{cells[0]}: {cells[1][:120]}"
    return None


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("used", type=float)
    ap.add_argument("--rate", type=float, default=None)
    ap.add_argument("--now", default=None, help="ISO time (UTC), for tests")
    ap.add_argument("--queue", default=str(ROOT / "docs" / "QUEUE.md"))
    a = ap.parse_args(argv)
    now = datetime.datetime.fromisoformat(a.now).replace(tzinfo=datetime.timezone.utc) if a.now else \
        datetime.datetime.now(datetime.timezone.utc)
    verdict, line, hours, rate, margin = check(a.used, now, a.rate)
    qp = Path(a.queue)
    todo = first_todo(qp.read_text(encoding="utf-8", errors="replace")) if qp.exists() else None
    adv = "start the next item" if verdict == "GO" else "exactly ONE agent, nothing new"
    print(f"{verdict}: weekly {a.used:.1f} % vs line {line:.1f} % ({'under' if margin >= 0 else 'over'} by {abs(margin):.1f}; "
          f"{hours:.1f} h to reset, rate {rate:.3f} %/h) -> {adv}; next: {todo or 'no todo row'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
