## D-pending: COV4 - spawner minecarts and minecart-spawning spawners

**What.** Two things the COV3b note reported as "a minecart spawner in range of a player panics" are ported:
- `SpawnerMinecartEntity` (cart type 4, id `MinecartSpawner`): `MinecartEntity.bare(4)` carries its own `MobSpawner`
  (defaults until read). The NBT reader and writer read and write the spawner tag after the cart's fields
  (`read_spawner_nbt` is now `pub`, the block writer is `MobSpawner::write_nbt_into`). The cart's tick runs the spawner
  after its own tick, at the floored cart position, and the spawner's event 1 goes out as an entity status to the cart's
  trackers (no block event, no block-change notice).
- A block spawner whose entry is a minecart (`MinecartRideable`, `MinecartChest`, `MinecartFurnace`) spawns carts: the
  `getEntitiesOfType` count by exact cart class, no `canSpawn` and no `animateSpawn` for a non-mob, and a non-mob with no
  next entry is constructed but never added (the event 2004 and the delay still happen).
- Still not ported (panics): spawning a TNT or hopper cart, or a spawner cart, from a spawner.

**Why.** The panic site was `mob_spawner.rs` ("a spawner of MinecartChest is not ported"). The spawner cart itself did not
panic: it was foreign NBT that never ticked, so a probe with one near a player differed silently.

**Alternatives.** One shared `spawner_tick` with a `SpawnerOwner` (block or cart) rather than a copy per owner: the block's
store points stay where they were, so its existing oracle tests are unchanged.

**Evidence.** `oracle_spawncart` (worldspawncart, 400 ticks, creative): every tick's packets identical; the zombie, skeleton
and pig carts (one on a moving rail), the block spawner's chest carts and the spawner carts are all in the world at some
tick (the test asserts it, so silent spawners fail); the carts' chunks saved at 200 and 400 identical. Golden deterministic
on two captures.

**Probe lessons (kept in the probe).**
- Monsters spawn only in the dark (`MonsterEntity.canSpawn`: difficulty and light level); pigs only on grass in the light
  (`AnimalEntity`). The probe uses a stone room over the west part and open grass sky east.
- Creative (`gamemode` 1 in the suite) so the player takes no damage from the spawned mobs.
- The stage driver replays block sets (`putlate`) before cart records, so a probe that lays a box over a rail must place
  the rail first, or the two sides disagree on the final block.
- Spawner minecarts have no `getSpawner()` in the named jar: the probe reads the field `spawner` by reflection.

**Open.**
- A spawner cart that enters a portal or an end portal returns early (the same as the furnace and TNT carts): vanilla still
  runs `spawner.tick()` on the removed cart. Unreached by any probe.
- The `MinecartSpawner` foreign-entity example in the storage test is now `ExampleMod:Ghost`.
