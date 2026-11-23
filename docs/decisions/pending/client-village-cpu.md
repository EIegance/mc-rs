# CLIENT-VILLAGE-CPU: client CPU in a big overhaul village (measured, nothing landed)

Branch `client-village-cpu` (tools only). Scene: `tools/scripts/clivil_gen_scene.py` (sod9_village world, seed 60, N overhaul villagers: professions, levels, guard ranks with armour
and weapons, held tools, activities, bandits, golems) run by `tools/scripts/clivil_ab.py` (`screens.render_rust`, frame log, MC_CP3_OFF A/B, `--profile`). Dist exe of 1258dce6f, PC RTX 4060 Ti, 1920x1080, scene drawn offscreen.
Numbers (main-thread ms per frame, medians of 2 runs, 240 villagers of which ~176 reach the culler):
- plain villagers: main 0.58, entities span 0.42 (2.4 us a tested villager), rt 0.42 (6.2k emulator calls)
- guards with armour, weapon, badge: main 0.89, entities 0.69 (3.9 us), rt 1.07 (14.2k calls: ~80 a guard against ~35)
- mixed town: main 0.69, entities 0.54, rt 0.73. 120 mixed: main 0.46, entities 0.28.
- `entity_parallel` on (MC_ENTITY_PAR=1), mixed 240: main 0.70 -> 0.65, entities 0.54 -> 0.47, wall 0.70 -> 0.68 (noise-level; the serial part, culler + occlusion verdicts + light, stays).

Read: the villager draw is already lean (cached extruded item meshes, string-free armour textures, reused name buffer, native matrix regions). What is left per villager is spread over many
small pieces (per-part emulator calls, verdicts, shadow cell reads) with no hotspot above ~10 % of the entity span; a 10 % cut is 0.03-0.07 ms a frame. Metadata rebuild
(`net_client::entities::kv_of`) only runs on a metadata packet (a villager changes activity every few seconds: under one per tick in a 200 town). Not landed (rule: no gain, no land).
The scene is static (client-side scene entities, no server): the client tick of remote villagers, RD 32 terrain and particles are not in it; RD does not change the entity cost.

Ideas if wanted later: fewer emulator calls per armoured guard (one pass for the four armour layers: ~80 -> ~45 calls), `mob_equip` borrowing instead of cloning five stacks.
