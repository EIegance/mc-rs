# flake-lodsvc: lod_service_tests answered `Same` for a node whose import was still running

Cause: the LOD service answers a wanted node whose region is not imported yet only after `WAIT_TICKS` (1200) ticks, from what the store holds
(an empty column = `Same` for version 0). That is a deliberate server rule (a tick is 50 ms there). The tests tick every 2 ms, so on a loaded
VM (disk + CPU contention, a land check) the import of the save needs more than 1200 test ticks and the first `ask` got `Same`, not the column.
Not a server bug: no ordering/priority starvation (reads go coarse first, the one node is read as soon as its region is ready).

Fix (tests only): `ask` first ticks until the service is idle (`settle`: one tick so the import is planned, then until `lod_idle()`), then
asks. `ask_now` is the old behaviour. Checks are unchanged.

Repro on ovh: 40 scenarios in parallel with 24 fsync-writer + 24 CPU-hog threads: before 6/40 got no column, after 0/40 (the same run).
