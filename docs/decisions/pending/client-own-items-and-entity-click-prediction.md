## D-pending: the client's own dropped items tick; PlayerEntity.interact / attack are predicted on the client's copy of the target

**What.** Two items of "listed, not fixed" in client-server-guard-audit.md.

1. *Ghost item.* `PlayerEntity.dropItem` has no `isMultiplayer` guard (checked: `ItemBucket.startUsing`, `GlassBottleItem`, `CowEntity.interactMob`
   and the creative menu all call it), so vanilla's client world DOES hold the dropped item, and ticks it (`World.updateEntities`): it falls and
   lies there, never merged and never despawned (`ItemEntity.tick`: `!isMultiplayer`), next to the server's own item that comes by packet. The
   port added the entity but never ticked it. Fix: `World::client_tick_own_items` (items of `entity_order`, through `tick_entity`; one killed
   leaves the list), called from `remote.rs` after the server-told items. A real bug found on the way: `player_use_bucket` took the stack out of
   its slot before `addItem`, so a full inventory had a free slot (the held one) and the filled bucket went there and was then overwritten
   (lost; the server did the same). The stack stays in the slot now (as `player_use_glass_bottle` already did), so it drops.
2. *Entity click prediction.* `interactEntity` / `attackEntity` send the packet and then run `player.interact(target)` / `player.attack(target)`
   on the client. The port did only the leash release, coal in a furnace cart and shears on a mooshroom, and treated only carts and boats as
   "click taken". New `net_client/predict.rs` (`Entities::predict_interact`, `predict_attack`), run through `remote_parts` with the body that
   holds the inventory. Interact: the vanilla chain (`MobEntity.interact`: lead tie / untie; `interactMob` of cow, mooshroom, sheep, pig,
   chicken, wolf, ocelot, villager, zombie; `AnimalEntity` feeding + `lovePlayer`; `PassiveEntity` spawn egg; then `ItemStack.interact`: dye,
   name tag, saddle; carts, boat, frame, knot), with `PlayerEntity.interact`'s epilogue (`var2 == getItemInHand()`: empty stack cleared,
   creative size restored; identity modelled by `Hand::replaced`). Effects are the unguarded ones: stack changes, `syncedData.update` written
   to `RemoteEntity.data` (stays until a packet overwrites it), `inLoveTimer` (+ `AnimalEntity.mobTick` hearts on the client tick,
   `client_animal_love`), leash fields. The ANSWER decides `handleMouseClick`'s `var2`: a true answer skips the in-air `useItem` (before, only
   carts / boats did: milking a cow with water behind it also sent a use-item packet and picked the water up). Also fixed: with an entity under
   the crosshair the block behind it is not used (vanilla: `crosshairTarget` is the entity). Attack: `takeDamage` is false for living targets on
   a client, so only `ItemStack.attack` shows (sword wear 1, shovel / pickaxe / axe wear 2, saddle used on the pig); boat, cart, crystal and
   fireball answer true: knockback by sprint (`addVelocity`), the player's motion x 0.6 and `setSprinting(false)`, a fireball turned along the look.

**Why / alternatives.** Reusing the server's `player_interact_entity` on the client world was rejected: it works on world entities by id, assumes
`!isMultiplayer` and would need a guard in every callee; the client's entities live in `Entities` with their synced data as the truth.

**Evidence.** `client_world_guards::a_bucket_that_does_not_fit_leaves_an_item_the_client_ticks`; `net_client/predict_tests.rs` (10 tests: milk,
dropped milk, feeding + hearts + rebuild, shears wear, dye, saddle click + blow, name tag + lead, bowl / apple, class answers, wear / cart
knockback); client 985 tests pass (aws). Not compared with the original client (no side-by-side session).

**Not ported (NOT_PORTED rows).** Horse `interactMob` on the client (feeding, armour, saddle, chest: answers false as before); wolf/ocelot
tame state beyond the checks above; `Stats` increments of a blow (`ITEMS_USED`, `DAMAGE_DEALT`); dragon parts; Fire Aspect's transient
`setOnFireFor(1)` + `extinguish()` (no net effect); the creative menu's drop (`dropItem` local ghost - now ticked, the menu code itself unchecked).

**Superseded (2026-10-22, container-audit leftovers):** the "client ticks its own dropped item" part is reverted. Vanilla `EntityClientPlayerMP.joinEntityItemWithWorld` / `LocalClientPlayerEntity.spawnItem` is empty: a client drop only counts the stat and spawns nothing (see container-audit-leftovers.md). The entity-click prediction part stands.
