## D-pending: three vanilla glitches kept out on purpose (user decision, 2026-10-16)

**What.** The port does not reproduce three 1.6.4 glitches the user found in playtests, and the user decided to keep
the Rust behaviour: (1) powered-rail duplication (a powered rail placed while pistons pull rails breaks and drops twice in
vanilla), (2) fast piston on a redstone clock + block placement leaves ghost / duplicated blocks in vanilla, (3) a boat
placed on the ground and bumped sinks slightly, and entering it drops boat and player into the block.

**Why.** User preference ("I actually prefer the rust behavior"). This is an exception to CLAUDE.md rule 1
(bug-for-bug); it does not touch file compatibility (rule 3).

**How to apply.** Do not port these glitches. Work on them is limited to making sure the difference has no other
effect: no desync between a vanilla client and mc_serve, no crash, no divergence in the surrounding behaviour (soaks /
mutants on piston-rail, piston-placement and boat-collision interactions; QUEUE P14-P16). List them under accepted
deviations in docs/ref/CONVENTIONS.md when this note is folded into DECISIONS.md.
