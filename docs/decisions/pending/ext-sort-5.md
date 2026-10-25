## D-pending: EXT-SORT-5 - player layouts, best-item ranking, presets and the layouts file (pure core)

**What.** `crates/mc-core/src/inv_sort/`: `rank.rs` (tool table and `Item.Tier` numbers, food table, worn tools,
`best_key`, `quality_rank`), `rules.rs` (slot rule model with the `kept` flag, slot names h1..h9 / m1..m27),
`assign.rs` (`resolve`: 36 inventory stacks + layout + options -> target arrangement), `presets.rs` (Standard, Fighter,
Miner, Builder, Farmer), `store.rs` (the `rust-sorting.txt` text format: parse / write, versioned). Tests:
`crates/mc-core/tests/inv_sort_rules.rs` (27). No GUI and no file IO (the client store wraps `SortingFile`).

**Choices.**
- Keys are integer vectors, higher is better: sword damage in quarter points (Sharpness 1.25 = 5), saturation in tenths.
  Order of a tool key: usable; (Most Worn: fewest effective uses); prefer match; the type's own keys; (Best: most
  effective uses). Design 4's table puts the sword's prefer match after damage, its prose puts it right after "usable";
  the prose is followed, for every type.
- Tier order wood < gold < stone < iron < diamond comes out of the keys, not a tier rank: harvest level, then mining speed
  for pickaxes, speed for axes and shovels, damage then uses for swords. A tie ends in uses left, so the wooden sword
  beats the golden one (59 vs 32) and a golden hoe is the worst hoe (hoes only rank by uses).
- Worn: `uses_left < 2` or `uses_left * 100 < 5 * maxDamage` (`uses_left = maxDamage - damage + 1`, Unbreaking not counted).
  Undamageable stacks and "Save Worn Tools" off are never worn.
- An Item rule on a damageable id matches any damage (the metadata of a tool is its wear, not its identity).
- `kept` is a flag beside the rules (a slot can have both), written as one line `kept = h1 m3` in the layout. It does
  not change `resolve`; EXT-SORT-9 reads `Layout::kept()`.
- The pool is `merged_multiset` of the non-locked slots; each merged stack knows its origin slot (the k-th slot that held
  the kind) for the tie rules (stack already in the target slot, then lowest slot) and the hotbar Keep swap.
- Free-Hotbar Fill and Keep: Keep places each unruled hotbar slot's stack first (or the stack of the rule slot that took
  it); Fill leaves the hotbar to the overflow of step 6.
- `quality_rank` (0 for non-tools, `u32::MAX - total enchantment levels` for tools) fills the sort key field, so of two
  tools of one id and damage the more enchanted sorts first. `key_tie_breaks_follow_the_design` (EXT-SORT-1) now uses a
  leather cap, which has no quality rank, so it still tests damage < enchantments < name.
- File: unknown lines are kept (`extra`, or `preamble` before the first player), a known line that does not parse is
  reported (`Parsed::problems`) and kept as `# unparsed: ...`, so the next read reports nothing. A header with a newer
  format sets `Parsed::newer` / `can_write() == false`. Chest lines are kept as unknown lines until EXT-SORT-7.
- Preset readings: Miner m27 is `item 326:0 ; item 325:0` (water bucket, then an empty bucket), the design line is
  ambiguous. Farmer h3 is wheat seeds (295).

**Alternatives.** A tier rank before the "uses left" key (gold would never lose to wood on a hoe): rejected, design 4 says a
hoe ranks by uses only. Dropping unparsable lines: rejected (the design keeps them).

**Evidence.** 27 tests: tier table vs `item_table.rs` durability, food table vs the food group, ranking orders, worn
threshold edges (78/79 uses of 1561, 6/7 of 131, 1/2 of 32), fallbacks, conflicts, distinct kinds, Keep Empty overflow,
Locked, kept, Keep / Fill, 3000 random inventories (valid permutation of the merged stacks, locked untouched, rule matches),
file round trips of every rule kind, bad lines reported once, newer format, scope selection.
