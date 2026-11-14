## D-pending: references that outlive the world (witch target, village goals)

What: (P1) `witch_ranged_attack` reads the target's velocity / health / effects with `entity_or_ghost`, like `target_body` does:
`ProjectileAttackGoal` keeps its own target, so a witch throws at an object that left the world (a cow/golem removed
after the goal started) instead of panicking "a witch attacking None". (P2) `World::removed_monster` (filled in `note_removed`,
trimmed with `removed_positions`): a villager killed by an attacker whose ghost was evicted still stops the village mating if
the attacker was a monster. Evicted references no longer panic: `village_nearest_attacker` uses `removed_positions` (skips an
unknown one); a followed golem that is gone ends the goal; a mate / flee target / customer uses `removed_positions` +
`removed_eyes`, an unknown position is out of reach (infinite distance, no look/move); breeding with an unknown mate skips
the mate's age change (nothing else sees that object).
Why: parity-read-villages findings V1 (crash in regular play) and V2 (rare crash after >1536 burials).
Alternatives: keep panics (crash a server); keep all ghosts forever (unbounded memory).
Evidence: oracle `worldwitchgone` (oracle/java/server-src/oracle/ScenarioWitchgone.java, mc-server/tests/oracle_witchgone.rs):
a witch told to attack a cow, the cow removed at tick 30, 200 ticks identical; with the fix reverted the test panics with the
old message. Unit tests in mc-core `world/parity_gone_tests.rs` (11 pass). Test harness: new `atarget` record in mob_run.
Open: `removed_monster` is not carried across dimensions with `foreign_removed_of`; a ghost-less monster that crossed would
count as no monster (deep edge). FormCaravan `expect("the entity")` (vox) not touched.
