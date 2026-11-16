# Ledger setup screen (branch worktree-agent-abcaa8af14d95519d, 2026-11-15)

- No bell/banner rule: the old code only checked a bell (the banner never existed in code); `vox_ledger_valid` is now the room check alone (>= 40).
- "Inside a village" was never checked on the claim itself (only `vox_set_ledger` silently failed outside one, leaving a Consul with no recorded Ledger). The claim search now needs
  `vox_ledger_in_village` (vanilla village within 32 blocks of its radius, the rule `vox_village_at` uses). The status's "inside" is the same rule.
- Capability: a new feature channel `MCRS|Vox.Setup` (like `.Enter`) instead of relying on old clients ignoring an unknown kind, so older clients keep the chat line.
- Live update: the screen polls (SetupAsk, 20 ticks), the server answers at most every 5 ticks per player, within 16 blocks, only for a block that is a Ledger. No server-side watch state.
  A status marked `reply` only refreshes an open screen (a late answer after closing never reopens it).
- "Consul" row: tick only when a villager holds the Ledger (job set, unemployed or Consul). Unemployed villagers near but none claimed yet shows a cross with the count.
- COMPAT bumped 36 -> 37 (new channel and kinds); merge conflict with another builder's bump is trivial (take the higher).
