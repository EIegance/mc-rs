## D-pending: SP13 (cheaper entity working copy) not landed: the share is below 2 % after SP4

**What.** Before implementing SP13 (`AttrMod.name` as `Arc`, cheaper `GoalSelector::clone_from`) the share was re-measured on
current main (`a1d40160`, `remote.py perf --vm aws --callgraph --rounds 2 --phases busy tnt crowd`, stacks in
`U:/mcwt/reports/perf-s-agent-a1eb1e06671239298-aws-stacks`, `perf_stacks.py incl`; inclusive percent of the tick thread's samples).

| phase | `entity_working_copy` | `PathMob::clone_from` | `LivingBase` | `ModList` (+`JString`) | `GoalSelector` | `Navigation` | `Entity::clone_from` |
|---|---|---|---|---|---|---|---|
| busy (2565 samples) | 5.15 | 3.31 | 1.44 | 0.74 | 0.78 | 0.27 | 1.33 |
| tnt (1239) | 3.23 | 1.05 | 0.56 | 0.40 (+0.16) | 0.16 | 0.08 | 1.69 |
| crowd (10685) | 6.30 | 4.89 | 2.51 | 1.37 (+0.43) | 0.89 | 0.29 | 1.10 |

The section 0.3 figures (14.0 / 13.5 / 5.1 %, `ModList` 3.8, `GoalSelector` 2.3) are gone: the whole working copy is now
3-6 %, and what SP13 targets (`ModList` + `GoalSelector`) is 1.5 % (busy), 0.6 % (tnt), 2.3 % (crowd). Removing even
60 % of that is 0.9 / 0.3 / 1.4 %: below the ~2 % rule and below what 8 interleaved rounds can resolve on the shared VM
(SP3 and SP14 ended the same way).

**Why not anyway.** `Arc<str>` names touch 34 construction sites and the `Send`-ness of `Entity` for the integrated
server, for <= 1 %. The rest of the copy (`Entity::clone_from` 1.1-1.7, `LivingBase` scalar fields 1.4-2.5) is a memcpy of
plain fields; only the "read view" split (who reads `entity_map[id]` during `id`'s tick) would remove it, and that is a
whole-engine audit, not an SP13.

**Alternatives.** `GoalSelector::clone_from` skipping equal goals (needs `Goal: PartialEq`; a compare costs about a
clone); `ModList` as a shared copy-on-write `Arc<Vec<AttrMod>>` (changes every mutator). Neither pays at these shares.

**Evidence.** The numbers above; no source change. SERVER_PERF.md 0.4 SP13 row can be marked "measured < 2 % after SP4".
