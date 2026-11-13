# Packet / command fuzz (crash hunt), 2026-11-12

Harness: `crates/mc-server/tests/packet_fuzz.rs` (default 2 seeds x 120 ticks; long mode `FUZZ_SEED0/RUNS/TICKS/THREADS`,
`FUZZ_KNOWN` adds known panic places). Regressions: `crates/mc-server/tests/fuzz_regress.rs`.
New public test hook: `Server::change_dimension_at` (portal travel between ticks).

Decisions (the original throws here too, so "keep the vanilla bug" and "do not crash" conflict; I chose "ignore"):
- Piston / hopper with a direction past 5 (`/setblock ... piston 14`, hopper 6; extension commands or edited chunks): the original
  throws ArrayIndexOutOfBounds in the tick. Now they do nothing (`pistons.rs`, `hoppers.rs`).
- Creative slot packet with an item whose `ench` / `StoredEnchantments` / `AttributeModifiers` tags are malformed (wrong tag type,
  enchantment id not one of the ported ones, modifier without a name or with an operation past 2): the original crashes the tick
  that reads the equipment. The packet is dropped like one with an unknown item id (`item_attrs::tag_is_safe`). Side effect: a
  creative stack with an unported enchantment id (vanilla tolerates ids below 256 in most reads) is dropped too.
- Mob carried through a portal in its own tick with an attack target of the world it left: that tick attacks nothing
  (`combat.rs` `None => false`, `mobs.rs` ranged attack `continue`).
- Player releases a used item whose slot was emptied: nothing is released (`projectiles.rs`); the original releases the stack object.

Known / not fixed:
- `menu.rs:1609` window click on a slot past the last one: vanilla throws too and kicks ("Internal server error"); the port kicks the
  same way. Listed in the harness' `KNOWN`.
- The `KNOWN` list also carries the six places other agents fix (targets.rs:132, entities.rs:1158, liquid.rs:385, menu.rs:1449,
  horse_inv.rs:117, trade.rs:303); remove them once those are on main.
- Item NBT of other tags (display, pages, SkullOwner, Fireworks ...) is only partly fuzzed; `/give` with a malformed data tag (op only) still
  panics in the same readers (`tag_is_safe` is applied to the creative slot only).
- mob-target (mobs.rs / combat.rs) fixes have no unit test: they need a mob through a portal with a target; the fuzz seeds 10 and 40
  of run `FUZZ_SEED0=1 FUZZ_RUNS=40 FUZZ_TICKS=300` reproduce them.
