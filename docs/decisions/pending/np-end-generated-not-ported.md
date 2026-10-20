## D-pending: NP-end - docs/NOT_PORTED.md is generated; kept D sites are an allowlist; verify checks it

**What.** `docs/NOT_PORTED.md` is no longer hand-kept prose. `np_triage.py --write-not-ported` writes it (counts by area and
class, the open sites, the kept D sites with reasons). `tools/scripts/np_kept.txt` is the allowlist: one line per site family,
`file:message substring | reason | note`. A site matching it is "D (kept)"; every other game-path panic is "open".
`np_triage.py --check` fails when a game-path site is neither kept nor a row of NOT_PORTED.md, when a row or an allowlist line
matches nothing any more, or when the allowlist is malformed. verify.py runs it first (on the snapshot, no VM).
State at this commit: 160 game-path sites = 127 kept D + 33 open (6 of the open ones are feature diagnostics, F1).

**Why.** The hand-kept list had 252 rows, 75 of them stale (NOT_PORTED_PLAN section 1). Line numbers drift, so the check keys
on file + message: moving code does not break it, a new unlisted panic does. Harness (`crates/*/tests`) and client /
diagnostic text are excluded from the check (class "not game").

**Alternatives.** (a) A per-site line-number list: breaks on every edit above a site. (b) Marking D in the source with a
comment: 127 edits across 40 files, and the check would then need its own parser. (c) Counting sites per file: hides a
swap of one panic for another. Chosen: file + message substring. One allowlist line covers every matching site of that family (intended); an open
site is counted, so a second identical panic in the same file is refused.

**Evidence.** `python -I tools/scripts/test_np_triage.py`: 9 tests (allowlist parse and refusals, the match rule, the
markdown round trip with pipes, the lifecycle: missing file, moved lines, new panic, kept, ported away, stale entry).
`np_triage.py --check` on the worktree: `np-triage check OK: 160 game-path sites (33 open, all in docs/NOT_PORTED.md;
127 kept D)`. No Rust changed, so no test run or clippy.

**Caveats (read before trusting a D).**
- The 54 NP0 rule rows (`np0-rule`) were classified by message only (rules D1 "vanilla throws on malformed data", D2 "the
  object is gone"). They are kept on the NP0 plan's word, not audited one by one. The `D?` effort marks open sites the rule
  reads as defensive: `projectiles.rs:1049` is one (NP3 left it open).
- Open sites are compared by count per file + message, so a second identical open panic is refused. Kept families are not
  counted: a new panic with a kept message in a kept file passes (the reviewer sees the diff).
- Sites that NP1-NP8 left as "left" or never mentioned are open, not D: 33 rows, listed in NOT_PORTED.md.

**Not done.** `.claude/agents/porter.md` still says "Rows for docs/NOT_PORTED.md: list them in the report"; a porter should
now add an allowlist line (with a note) or leave the site open. Coordinator to decide.
