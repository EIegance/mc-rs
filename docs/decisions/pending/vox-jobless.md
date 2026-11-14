# VOX-JOBLESS (2026-11-13)

User decision (written into PLAN.md 1.1): all villagers spawn jobless with the default look, only a chance of a nitwit; they change clothes
when they get a job.

Choices made where the spec was silent:
- Nitwit chance = the existing `jobs.nitwit-one-in` (1 in 12, as in PLAN 1.1; modern's 1.14 chance for generated villagers is also about 1 in 12).
  Same chance for village generation, spawn eggs, breeding and cured zombies without a record.
- The nitwit has no texture of its own yet (no asset), so it looks like the generic villager (`Profession` 5). A texture later = a client
  switch on the overhaul's metadata 17 (prof 14).
- Appearance travels on the existing metadata 16 (`Profession` int = the VOX profession's family: 5 jobless, 0 farmer family ...), so old
  clients and the vanilla renderer show the 1.6.4 clothes without a new packet; no COMPAT bump. Fisherman / shepherd / fletcher show the
  farmer clothes, cartographer the librarian's, leatherworker the butcher's, until their placeholder textures exist.
- A job lost (workstation broken, unlocked) and a bandit's surrender return the look to 5.
- Villagers made before this change (saved, `/summon`, no record yet) are not touched: a record made on their first tick starts unemployed but
  they keep their vanilla clothes until they claim a job. Existing saved villagers keep their profession.
- A cured zombie villager that had a record keeps its profession (and the matching clothes); one without a record is jobless / nitwit.
- Overhaul off: no new code runs (the helper returns first; the vanilla random profession draws stay and are overwritten only with VOX on).
