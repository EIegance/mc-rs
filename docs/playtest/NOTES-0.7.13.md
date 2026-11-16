# Playtest notes 0.7.13 (user, 2026-11-15 ~16:20) - open items tracked in docs/QUEUE.md PLAYTEST-1115

## Misc
- M1 Native RD up to 80: the user can't find the option (landed under "extended view distance"); make it findable/obvious.
- M2 /locate: offer a green clickable "teleport" in the result.
- M3 Server Manager: the server extensions options tab is cluttered -> drop-down groups / better organisation.
- M4 Gamerule to halt weather (modern doWeatherCycle).
- M5 Day counter: /time set must not reset the world's day counter; better: a separate, accurate day counter that only counts while the world ticks (players online), not changed by commands.
- M6 Spectator mode shows the block selection overlay and lets you mine like survival (see answer: bug or wanted).
- M7 Tab completion of commands has a slight delay; make it instant.
- M8 Dynamic lights below 100 %: not just dimmer - exponential curve: nearest block brighter than the 50 % mode, same falloff distance as 50 %, blend the modes mathematically.

## LODs (user: look first, optimise later, within reason)
- L1 Distant terrain ignores custom fog curves.
- L2 Seam between LOD and real terrain is very clear, especially over water (LK-7 seams branch held, pending PC shots).
- L3 Seedgen doesn't populate (no trees, no population).
- L4 Clients don't build seedgen LODs on servers.
- L5 Voxy-like detail: Voxy renders distant full-block detail only when the client zooms in; after the first zoom the full detail is cached and loads at once next time. Ours loads everything as full blocks.
- L6 Gradual tiers between near and far LODs; study how Voxy makes it look so good.
- L7 Resolving the blocky voxels (refine) is slow: new fast GPU algorithm; prioritise nearest chunks.
- L8 Dark unlit areas bug still in distant terrain (and in the game: the relight fix doesn't seem to work and should be on by default).
- L9 Grass / grass imposters in LOD chunks (until very far).
- L10 Colour-matched grain textures instead of full textures in some far cases (looks good, faster).
- L11 Shading and AO between nearer and farther LODs are not gradual (sand screenshots: sudden steps).
- L12 Seedgen LODs not built on some custom world types (e.g. Wonders).
- Screenshots: thin dark horizontal line across water at the LOD/real seam; light-blue outline at shallow-water/real borders; dark gaps at sand terraces.

## Villagers
- V1 Bell (the user likes it for now): placeable hanging under a block or a fence; on the ground it does not function.
- V2 Bell gathering: define a congregation area around it with its own AI: small groups instead of clustering into the bell; butchers and farmers hand out food.
- V3 Work animation: slower, not continuous; work sounds a bit less often; held items sit in the mouth -> move down and forward into the hands.
- V4 Unemployed villagers must not be green (green = nitwits, rare, born that way); unemployed use the blank "farmer" texture (user will provide farmer textures later).
- V5 Villagers sleep upside down and always lie sideways on the bed facing down.
- V6 Sleeping villagers still make idle sounds.
- V7 Butchers breed and kill their livestock.
- V8 Villager UI is still very bad.
- V9 Templates for hat types and face overlay textures.
- V10 Guards: normal villager model; holding a weapon = one arm by the side, the other holding the weapon; can wear armour/helmets; off duty they take armour off at the station and fold arms; the station is a brief gear-up visit; today they die to a zombie standing at their block instead of fighting back.
- V11 Later: fletchers provide bows to guards.
- V12 Farmers don't tend fields yet like 1.14.
- V13 Workstations as villager-only inventories: villagers store items (smith produces armour, stores it, delivers to the guard's station; farmers store food).
- V14 Levelling = building unlocks the level (as now) + trading gives the XP.
- V15 The user doesn't know how to set up a Ledger; no Consul villager seen.
