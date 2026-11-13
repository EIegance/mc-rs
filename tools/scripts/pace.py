#!/usr/bin/env python3
"""
pace.py - the hourly usage check in ONE output line (workflow review 2, 2026-11-10; rule: the /pace skill).

  python -I tools/scripts/pace.py USED_PCT [--reset ISO] [--rate R] [--target P --by ISO] [--now ISO] [--queue docs/QUEUE.md]

USED_PCT is the weekly "all models" usage now. The weekly limit resets Wed 03:00 UTC (= Tue 19:00 Pacific; the dated resets of
2026-10-21, 10-28, 11-04 are all Wednesdays). The truth is the usage API's `resetsAt` (mcp get_usage): pass it as --reset (any
ISO time, with or without Z / offset; a past value is rolled forward in whole weeks) and the weekday guess is not used.
Line = 99.9 - rate x hours_left, with rate = 99.9 / 168 %/h for a week that started at 0 % (--rate overrides:
(99.9 - used at week start) / hours of that week).
Burn target (an explicit user decision, e.g. "100 % by Friday night"): --target 100 --by 2026-11-14T06:00 draws the line from 0 % at
the week start to P % at that time (rate = P / hours between them); after it the line stays at P. Without --by the target replaces 99.9.
Prints `GO` (at or under the line: start the next item, up to two agents + Haikus) or `HOLD` (over it: exactly one agent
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


def parse_iso(text):
    """An ISO time as an aware UTC datetime (naive = UTC; `Z` and offsets accepted)."""
    d = datetime.datetime.fromisoformat(text.strip().replace("Z", "+00:00"))
    if d.tzinfo is None:
        return d.replace(tzinfo=datetime.timezone.utc)
    return d.astimezone(datetime.timezone.utc)


def next_reset(now, reset=None):
    """The next weekly reset strictly after `now`: `reset` (the API's resetsAt, rolled forward in whole weeks when it is in the
    past) or else the next Wednesday 03:00 UTC."""
    if reset is not None:
        d = reset
        if d <= now:
            d += datetime.timedelta(days=7 * ((now - d).days // 7 + 1))
            if d <= now:
                d += datetime.timedelta(days=7)
        return d
    d = now.replace(hour=3, minute=0, second=0, microsecond=0)
    d += datetime.timedelta(days=(2 - d.weekday()) % 7)  # Wednesday = 2
    if d <= now:
        d += datetime.timedelta(days=7)
    return d


def check(used, now, rate=None, reset=None, target=None, by=None):
    """(verdict, line %, hours left, rate %/h, margin %) - margin > 0 = under the line. `hours left` counts to the reset, or to `by`
    when a burn target with a deadline is given (then the line is `target` at `by` and 0 % at the week start, and `target` after it)."""
    end = next_reset(now, reset)
    goal = TARGET if target is None else target
    if by is not None:
        start = end - datetime.timedelta(days=7)
        window = max((by - start).total_seconds() / 3600.0, 1e-6)
        hours = max((by - now).total_seconds() / 3600.0, 0.0)
        rate = goal / window if rate is None else rate
    else:
        hours = (end - now).total_seconds() / 3600.0
        rate = goal / WEEK_H if rate is None else rate
    line = goal - rate * hours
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
    ap.add_argument("--reset", default=None, help="the usage API's resetsAt (ISO); default: next Wed 03:00 UTC")
    ap.add_argument("--target", type=float, default=None, help="burn target in %% (default 99.9)")
    ap.add_argument("--by", default=None, help="ISO time (UTC) at which --target is wanted (default: the reset)")
    ap.add_argument("--now", default=None, help="ISO time (UTC), for tests")
    ap.add_argument("--queue", default=str(ROOT / "docs" / "QUEUE.md"))
    a = ap.parse_args(argv)
    now = parse_iso(a.now) if a.now else datetime.datetime.now(datetime.timezone.utc)
    reset = parse_iso(a.reset) if a.reset else None
    by = parse_iso(a.by) if a.by else None
    if by is not None and a.target is None:
        ap.error("--by needs --target")
    verdict, line, hours, rate, margin = check(a.used, now, a.rate, reset, a.target, by)
    qp = Path(a.queue)
    todo = first_todo(qp.read_text(encoding="utf-8", errors="replace")) if qp.exists() else None
    adv = "start the next item" if verdict == "GO" else "exactly ONE agent, nothing new"
    print(f"{verdict}: weekly {a.used:.1f} % vs line {line:.1f} % ({'under' if margin >= 0 else 'over'} by {abs(margin):.1f}; "
          f"{hours:.1f} h to {'the target time' if by else 'reset'}, rate {rate:.3f} %/h) -> {adv}; next: {todo or 'no todo row'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
