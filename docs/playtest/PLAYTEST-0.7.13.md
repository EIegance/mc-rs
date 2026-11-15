# Playtest 0.7.13

What's new since 0.7.12. Nothing below has been played yet; tick what works and note what doesn't.
Your 0.7.12 checklist (`PLAYTEST-0.7.12.md`) still counts for everything older.

## Your server first (MinecraftU)
- [ ] The server starts on 0.7.13 with your content pack active; the log shows no worldgen hash or frontier warning.
- [ ] Walk from old land into new land: the terrain blends (no walls or cliffs at the border).
- [ ] Sonar: your `server.properties` has no `sonar-block` key, so it is still ON in this build (the fix comes next build). Add `sonar-block=false` if you want it off now.
- [ ] Log timestamps: hover a log line in the Server Manager for its time, and toggle the clock column.

## Network (new: network IO threads, default ON)
- [ ] Join your server from your PC and from a second PC/friend; play 10+ minutes: no disconnects, no rubber-banding.
- [ ] Stop the server with players online: everyone gets the stop message, and the server exits within a few seconds.
- [ ] Open to LAN from single player and let a friend join, then leave: no hang when you quit the world.
- [ ] (If something feels off) turn Network IO threads OFF in the server settings and compare.

## Server Manager fixes
- [ ] Click Start twice fast (or start from a second Manager window): the second start is refused, and the running server keeps saving.
- [ ] Start a world restore or upgrade: Start is greyed out until it finishes.
- [ ] Delete world while that world's server runs: refused.
- [ ] Stop or close the Manager during a backup: the backup finishes or is cleanly cancelled.

## Villagers (alpha 3 + alpha 4 start)
- [ ] The village heart block (gold stand-in look for now; its real look and name are still open) rings: gather by day, alarm at night.
- [ ] Villagers walk long distances (35+ blocks) to work, home and the heart block.
- [ ] Villagers sleep lying in beds at night; their schedules are spread out (not all moving at the same tick).
- [ ] Patrols go out at night, and morale drops after two nights with no kills.
- [ ] Work effects and the village-entry title show.
- [ ] Ledger, "why unhappy": open it and check the Happiness breakdown (Needs / Safety / Leisure, one line per input with have/want).
- [ ] Fairness: a player who isn't a member rings the heart block in a village with a Ledger, and it only plays the sound. Your spawn bed is never taken by a villager.

## Blocks and items
- [ ] Grindstone: place it facing each of the 4 ways; the top lines up with the front every time.
- [ ] Breed two dyed sheep (with the modern colour-mix backport on): the lamb's colour follows that world's setting.
- [ ] Zoom out a map at a crafting table: the preview matches the map you get.

## Performance (measure if you like: F3+R flight record)
- [ ] Fly around at RD 16-32 with LODs: smooth, no hitches when distant terrain loads (LOD quick wins: less frame-thread work).
- [ ] GPU-resident terrain pass lists: same picture, a bit less main-thread time.
- [ ] Big mob farms: the dense entity table should keep frame times steady.

## LOD look
- [ ] LOD ambient occlusion: distant hills and forests have soft shading (follows Smooth Lighting, on by default).

## Known, fixed in the next build (don't report these)
- Client LOD cache rebuilt after every dimension trip; freezes on Overworld<->End travel.
- Client crashes on a minecart with a custom block, a potion with custom effects, an odd horse variant.
- Fallback holes on rollback / older clients; worldgen blend edge cases (tall -> short packs, pack removal); Studio publish replacing earlier content.
- Sonar default (above).
