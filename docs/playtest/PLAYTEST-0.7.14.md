# Playtest 0.7.14

What's new since 0.7.13. Nothing below has been played yet. Older checklists still count for older features.

## Before you play (important)
- **Leads:** don't save, quit or leave the area while holding a mob on a lead on your server. A bug (every entity had the same all-zero ID) can crash the server on reload. It's fixed, but the fix comes in the next build.
- **Sonar:** a `server.properties` without `sonar-block` now means OFF (your decision).
- **Ruins:** Surface/Deep Ruins are no longer server options. Turn them on per worldgen in World Studio. New chunks on MinecraftU won't get ruins until a pack enables them.
- **LOD cache:** the LOD cache format changed, so your distant terrain rebuilds once.

## Your playtest notes (from 0.7.13)
- [ ] `/locate` shows a green clickable [Teleport].
- [ ] `/gamerule doWeatherCycle false` stops the weather changing.
- [ ] F3 shows a day counter that `/time set` doesn't change and that only counts while the world runs.
- [ ] Tab completes commands instantly.
- [ ] Render distance: the slider goes to 80; the label says why when it's capped ("32 chunks (Extended View off)" / "N chunks (server max)").
- [ ] Spectator mode: no block outline, no mining or placing.
- [ ] Dynamic lights below 100 %: brighter right at the source, same reach as 50 %.
- [ ] Server Manager: extension settings in collapsible groups with search; changed settings are marked.

## Villagers
- [ ] **Bell:** hangs under a block, under a fence or on a fence's side; on the ground it does nothing; existing bells were migrated (hanging ones keep working).
- [ ] **Work:** slower, bursty arm swings with pauses; quieter, less frequent sounds; items in the hands, not the mouth.
- [ ] **Looks:** unemployed villagers wear the plain farmer robe; only nitwits are green.
- [ ] **Sleep:** villagers lie the right way up along the bed, head on the pillow, and are silent.
- [ ] **Ledger setup:** right-clicking a Ledger that isn't set up opens a screen showing each requirement (inside a village, room size n/40, Consul); no bell distance rule.
- [ ] **Moments:** a level-up shows a puff and chime; a birth brings a wedding show at the next gather and a neighbour visit; the Ledger has a History tab.
- [ ] **Daily life:** in rain villagers go home, and thunder cancels the gathering; trades carry their goods; friends chat and walk home together; children wave before the guards march.
- [ ] **Fairness:** a stranger's ring in a Ledger village is only a sound, and your spawn bed is never taken.
- [ ] **Big towns:** no hitch at dawn or at the evening gather (the town tick work is about 22 % lower).

## Fixes from today's audits (spot checks)
- [ ] A minecart showing a custom block, a potion with custom effects, or a horse with an odd variant no longer crashes the client.
- [ ] Signs, heads and spawners keep their contents after joining your server.
- [ ] Respawning near your bed after dying on a horse/boat doesn't put you back on it.
- [ ] Unplugging/replugging a headset keeps voice chat working; Save and Quit doesn't freeze.
- [ ] World Studio: closing asks about unsaved content pages; publishing a pack keeps earlier loot/entities.
- [ ] Pack swaps: no walls at the frontier; the Deep under old chunks doesn't change.
- [ ] Distant terrain: follows custom fog; no dark unlit areas; seedgen LODs build on servers and on custom world types; removed towers disappear from the far LOD.
- [ ] Server Manager: starting a running server twice is refused; Start is disabled during a restore.

## Performance (measure if you like)
- [ ] World generation feels faster (terrain noise -21 % instructions).
- [ ] Distant terrain planning: less frame-thread work.
