# VOX WP-A (rules and trading) - decisions

Code: `mc-core/src/vox_ext/{prof,books,trades,needs,levels,happiness}.rs` (pure) and the VOX block at the end of `world/trade.rs`.

- **Seams for the other WPs.** `VillagerState.vox: Option<Box<VoxVillager>>` added in `village.rs` (WP-C also needs it: keep one copy when merging).
  `Mourning.guard: bool` added in `types.rs` (guard killed on patrol = half mourning, round 14). `World::vox_reroll_offers(vid, uuid, village, &mut VoxVillager)`
  is what the dawn job calls (new cycle, level change); `World::vox_player_mult(village, customer)` is the price multiplier WP-D shows;
  `vox_village_record` finds the VOX record by `VoxVillage.id == village arena index` until WP-C's stable `VoxId` lands (one lookup to replace).
  Mourning `until` and the hooks' `now` are in WORLD DAYS (`World.time / 24000`, not reset by `/time set`); WP-C may count evaluated dawns instead if it
  passes its own clock to `happiness::*` and changes the one call in `vox_village_state`.
- **Offers are stored at BASE price** (emerald price x level factor of the tier; item counts as in the pool) and priced when shown
  (`trades::priced_offers`): happiness and the stranger fee act at once, a reload rolls the same offers. The index of an offer is the same in both lists.
- **Round 14 applied:** book price `TOP / 2^(M - level)` with `books.price-base` = 120, `books.price-per-level` = 2 (repurposed keys, rare x2); stranger +50 %
  AFTER the 0.7..1.65 clamp; half mourning for guards killed on patrol; the reviewer's numeric tunings: 6 / 15 bookshelves per librarian, work-area counts
  divided among claimants (`needs::role_check`), six decor categories (lighting + window one) with 1 item per 4 beds in shared rooms, the first bad day is a
  warning only (progress halves from the second), Master keeps at happiness 45 (reach 60) and needs 1 guard per 12 villagers with morale >= 30, a death at
  the mourning limit adds no entry and extends no timer, buys over 64 items use both payment slots (up to 128), sell prices of 1-3 E with 4+ items scale the
  item count (`floor(n / m)`) instead of the price, L5 diamond gear is priced in blocks as listed (no level factor), clay block 2 / bones 12 / sticks 48.
  TEST-PLAN rows that differ: C2 (stranger after clamp: 2.475), level test "L4 + one bad day" now keeps progress 2.0, book prices 68 / 274 (not 51 / 171).
- **Stock** constants (not file keys): buys 16 (tiers 1-2) / 12 (3+), goods 12, gear and books by tier 3 / 3 / 3 / 2 / 1.
- **Offer draw:** 2 rows per unlocked tier from that tier's pool (all when fewer), plus one rare row with `rare_chance` from tier 4; a librarian gets its book
  slots 1 / 1 / 1 / 2 / 3 on top of its pool rows; a book is always the tier's maximum level; no repeated enchantment while another is left.
- **Part switches:** Economy off (master on) = the villager trades the 1.6.4 tables (vanilla path); Levels off = nothing in WP-A (the levels job is WP-C's:
  level just stays 1). Villager outside any village, or a village without a Ledger: everyone is a stranger (+50 %). No record yet: happiness 50.
- **Population** for the size curve is the vanilla `Village.population_size` (all villagers); WP-C may store the adult count (no nitwits, no unemployed) later.
- A `VoxVillager` with an unemployed / nitwit / Consul profession opens no offers (the needs panel only).
- The hint codes are mirrored in `needs::hint` (mc-net depends on mc-core): keep them equal to `mc_net::vox_channel::hint`.
- Not done (out of WP-A): the guard morale and gear math (WP-C2: round 17 replaced supplies by barracks), the room flood / area scans themselves, COMPAT.
