# integ-b14 (A5-3, A5-4, A5-5, A5-2, A5-6, ui-polish, docs-1116)
- Merge conflict only in `vox/show.rs` (held-item set): both sides' ids kept (A5-5 295/296/391 + A5-4 297/320/350).
- INTEG note of A5-5: `vox_farm_act` Work::Harvest thins the yield by the village's production loss (`stores::thin`, hash of the cell and the day, no extra Random draw).
- A5-4 x A5-6: the gathering is `PHASE_PLAZA` when a meeting area exists; an elder (or a librarian on its reading day) keeps its seat at the bell (`vox_plaza_gather` returns None for `vox_gather_seat`, so the plain gather phase runs and it sits).
- Tests adjusted: the new-moon test accepts GATHER or PLAZA; the plaza spread test sets `hours.late-start 2000` (the nitwits' late start moved them to the meal).
- ext_vox keys 375 (only A5-6 added keys). COMPAT stays 38 (no branch changed a packet, id or world format). villages.dat: A5-3 added fields only, no version change.
