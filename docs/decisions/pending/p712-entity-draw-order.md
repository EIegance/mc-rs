## D-pending: P7-12 reopened: entities drawn in `World.entities` order (own body no longer last), own stuck arrows

**What.** The live (server) entity pass drew the remote entities by entity id (`BTreeMap`) and the camera's own body LAST (after the
pickup particles). Vanilla draws `World.entities` in order: the spawn packets' order (`ClientWorld.forceEntity` appends; a re-spawned id
goes to the end), the local player where `Minecraft.setWorld` put it (before every entity) or `respawnPlayer` appended it. Now:
`RemoteEntity.seq` (spawn order), `Entities.own_seq` (0 at login, `own_joined()` on packet 9), `Entities::draw_order()`, the body drawn at
its place in the loop, the pickups after the loop (`renderLit` comes after `renderEntities`). Also the own body takes its stuck-arrow count
(synced data 9 of the own id, `Event::SelfArrows`), which vanilla draws in F5.

**Why it matters.** `LivingEntityRenderer.renderStuckArrows` (players only) ends with `Lighting.turnOn()` under the player's model matrix
(rotation, `scale(-1,-1,1)`): every entity drawn after it in the frame is lit from below (top faces = ambient 0.4). Vanilla's own
player comes first, so another player's arrows never darken it; the port's own body came last, so any arrow-stuck player inside the
frustum (even hidden behind terrain) darkened it - "too dark from certain angles", random, both renderers. The playtest screenshots fit:
9's hat top and shoulders are 0.39-0.41 of 8's (a top face can only be below 1.0 with the lights below the horizon), 7's back faces 0.40.
Not proven to be the user's exact case (no capture of their session): it is the only in-batch light change the port has
(`MC_LEAK_AUDIT` found nothing else Rust-only in ~45 scenes and 6 live runs, single and multiplayer, occlusion on and off).

**Alternatives.** Clearing the lights after each entity (would "fix" vanilla's leak: rejected, rule 1). Sorting by id (what it was).

**Evidence.** Live two-client run (Rust server, the friend shot with a bow, F5): before `[leak-audit] Player(own)0 after Player21:
light0_pos [-0.16, 0.84, 0.52] -> [0.76, -0.18, -0.52]`; after: no line for the own body, mobs after the friend keep vanilla's leak.
Fuzz scenes `p712_fz01..12` (`tools/screens/gen_p712_fuzz.py`: F5 own player, random players with arrows / armour / names / items,
mobs, items, orbs, day / dusk / night, open / roofed; captured from the original): 12/12 at 0.000 %. Unit tests
`the_draw_order_is_the_order_the_entities_joined_the_world`, `the_own_player_gets_its_stuck_arrows_by_the_synced_data`.

**Left.** Entities whose chunk is not loaded wait in vanilla's `pendingEntities` (a HashSet, up to 10 a tick) before they join the list: not
modelled (they join at their spawn packet). The entity TICK order is still by id. Scene path unchanged (own player first, as SceneShot).
`MC_LEAK_AUDIT=1|<file>` (client debug tool) prints the GL state each entity's draw starts from against the batch start.
