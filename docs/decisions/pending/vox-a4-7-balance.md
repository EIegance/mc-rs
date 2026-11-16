# A4-7 balance report: decisions

- The report test is not `#[ignore]` but env-gated (`BALANCE_REPORT=1`, no-op otherwise): testpar / remote.py test have no `--ignored` pass-through (same as the dawn bench).
- The fixture has no farms, so levels do not move in the report; level rates are not judged (BALANCE.md says so).
- Commit trailer: Claude Sonnet 5.5 (the real model), not the Opus 5.5 line of the brief.
