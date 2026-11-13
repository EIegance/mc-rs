# Batch 3b review fixes (sonar, seedgen LOD, sort-assist)

Decisions made without the user (closest to the review and the brief):

1. **Sonar default is OFF** (coordinator decision 2026-11-13): the client view SN-3 is not built, so the block would be a craftable
   item that burns redstone and plays a ping sound with nothing to see. `sonar_block` default `on` -> `off` (registry, ExtOptions,
   SETTINGS.md). **When SN-3 lands the default becomes the user's choice again** (`docs/extensions/spawn-sonar/PLAN.md` says so too).
2. **Old clients never meet the Sonar id.** The capability signal is the client listing `MCRS|Sonar` in its `REGISTER` (this client always
   lists it: it knows the block). A client without it is sent a note block (`strip_block`/`strip_stack`) in block changes (53, 52, 242, 243),
   chunk data (51, 56, 240, the far ring included), slot / window contents (103, 104), equipment (5), entity metadata (40), the hand item
   of an added player (20) and the break effect (61). Rewrite is at `Net::send_encoded` (one place). Never a kick. Only while the server's
   `sonar` switch is on: with it off the bytes are vanilla, so a world that keeps Sonars after the switch went off and is joined by an
   old client is NOT covered (strip routine for that is the owner's, like Custom Art's).
3. A client that registers late (the REGISTER may follow the first chunks) is sent the Sonars it holds and its inventory again. The
   chunk packets of a holder that has an unregistered client are compressed inline, not on the deferred workers (one encoding cannot
   serve both kinds).
4. This client lists `MCRS|Sonar` although SN-3 (the ping view) is not built: it receives the ping messages and ignores them. Only
   with the extension on, so no byte with the default.
5. **Scan cost**: a constant budget of 24 000 cell reads per tick (a quarter to one ms), 12 000 bin updates, 2 messages; a ping over a
   big loaded area takes tens of seconds. Pockets (at most 6000 fine bins, up to 32 k coarse) are built in one tick. Messages are 500
   blobs (6 KB) / 1500 pockets at most. Not measured on a GPU-less VM; the numbers are counted in the tests (cells per tick).
6. Seedgen LOD: the save read, the config hash and the generator build run on helper threads; retired sources and starts are joined by
   the cache's close. A panic in the sampler loses its node only.
7. `sort-assist` is now `sort_assist` (World Rules, default on, NextWorld) with the dedicated key `sort-assist` unchanged.

Not done (low rows): 8 (sonar::active reset on joining a remote server), 10 (put_node lock hold), 11 (legacy launcher
`vk_solid_split=false` migration), 12 (`dmd_search_off` budget restore).
