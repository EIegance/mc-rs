# vox-fix2 (people and guards, audit 2026-11-18)
- G1: a guard's arrow flies through every player except the guard's own attack target (a Ledger member is passed even as target). The aggressor list is not consulted: a listed aggressor is only hit while it is the guard's target.
- G2: `ally_in_line` is gone from `use_bow` (arrows pass villagers and golems); a guard keeps a swapped weapon `archers::WEAPON_HOLD` = 60 ticks (a lost kit still forces the sword at once).
- K1: children take the event pick (puddles, feast, vigil, alarm bed); only PHASE_EVENT / PHASE_SLEEP, never a birth visit.
- K2: trade-XP level 5 offers the MASTER moment. K3: a missed meal counts only when the last meal try is on or after the previous evaluation day.
- M1: defender discounts / due moments further out than a fresh one can be are dropped. G3: the after-fight watch is PHASE_POST. G4: goal stop frees the villager's field claims.
- Not done: nothing of the list left.
