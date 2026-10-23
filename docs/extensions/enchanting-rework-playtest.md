# Enchanting rework: playtest checklist (ENCH-7)

Setup: one world with `enchanting-rework=true` (or the single-player row on), a few enchanting tables, lapis, anvils,
diamonds and iron ingots, a diamond pickaxe and sword, an iron chestplate, two enchanted books, and an XP source. Check the
Rust client first, then a vanilla client on the same server. Write what you see next to each line; a difference from
what is written here goes to QUEUE (not into the code: the numbers are tuned with the knobs at the end).

**Text switches.** The extra texts are off by default (user 2026-10-23): the Rust client's **Enchanting Hints** (Options >
Extensions > Gameplay, applies at once) and the server's `messages.hints` in `enchanting-rework.properties`. Do the lists
below that mention tooltips, quotes, panels, notices or chat lines with both ON (section 0 checks the default, OFF).

## 0. Hints off (the default)

- [ ] Table (Rust client): the options show only the offer level and the glyphs; no hover text on an option or on the empty lapis
      slot. An option you cannot pay (levels or lapis) is dark and a click does nothing.
- [ ] Anvil: only vanilla's "Enchantment Cost: N", green when you can pay and red when not, also at 40 levels or more (never
      "Too Expensive!"); no material / XP quote lines, nothing when an item is alone in the anvil, no extra lines in the result's
      tooltip, no refusal text (a refused book or merge simply shows no result).
- [ ] Items have no extra tooltip lines; above-vanilla levels are still purple.
- [ ] Vanilla client: no chat line when the table opens, none for a quote, none for a refusal.
- [ ] Switch **Enchanting Hints** on in the options: the tooltips, quote panel and refusal texts of sections 1 and 2 appear at
      once. Set `messages.hints=true` and restart: the chat lines and notices of section 3 appear.

## 1. Enchanting table (Rust client)

- [ ] The table has a **lapis slot** under the item slot. An item in the item slot shows three options with a level cost
      and the lapis each needs (1 / 2 / 3 lapis by position). The costs are between 1 and 10 levels.
- [ ] Option 1 needs 1 lapis, option 2 needs 2, option 3 needs 3. A tooltip per option shows its enchantments.
- [ ] **Low levels**: with 1 XP level, option 1 (cost 1) works; with 0 levels no option can be taken. A click with too few
      levels or too little lapis does nothing and shows a notice; the levels and lapis stay.
- [ ] A successful click takes the levels (not in creative), the lapis from slot 37 (creative: none) and gives the
      enchantments. The table then shows new offers.
- [ ] Above-vanilla levels: a level above the vanilla maximum (for example Sharpness VI) shows in **purple** in the tooltip
      (Vanilla keeps grey). Above-vanilla levels are rare by design (4.3: about 1 % of eligible rolls); note how often you see one.
- [ ] Shift-click lapis from the inventory goes to slot 37 first; shift-click from slot 37 goes to the inventory;
      closing the table returns the lapis.
- [ ] **Books are refused**: a book in the item slot gets no offers (no costs, no clicks).
- [ ] Non-enchantable items (food, blocks) get no offers, as vanilla.
- [ ] Creative: no levels, no lapis taken.

## 2. Anvil (Rust client)

The quote panel shows the operation, the XP cost and the materials, before the take.

- [ ] **Repair with diamonds**: a damaged diamond pickaxe with diamonds in the second slot restores durability; the quote
      shows the diamonds it uses (a full repair takes several diamonds; the rest stays in the slot).
- [ ] **Repair with iron**: iron ingots repair an iron tool / armour in the same way; gold ingots repair gold items.
- [ ] **Partial repairs**: one ingot or one diamond gives a partial repair; the quote shows the percentage; repeated takes
      get dearer (repair debt grows with each bar restored).
- [ ] **Above 39 levels**: a heavily repaired, heavily enchanted item shows a cost above 39 and the take still works when
      you have the levels. The panel shows no "Too Expensive!" (the extension is on).
- [ ] **Rename only**: a name with nothing in the second slot renames for the vanilla cost (cheap, never blocked).
- [ ] **Book applied** to an item: the book's enchantments apply (vanilla result); a book on an **exceptional** item (one
      whose enchantment levels include an above-vanilla level) is refused with the line "Enchanted books cannot be applied
      to exceptional items".
- [ ] **Book + book**: two enchanted books combine as in vanilla; the result keeps the levels the books hold.
- [ ] **Item merge**: two enchanted tools of the same kind merge their enchantments (vanilla rules, incompatible ones
      dropped). Each merge raises the next repair (see the merge knobs below). A merge with an exceptional item is refused:
      "Enchantments cannot be merged with exceptional items: durability repair only" (or "Exceptional items cannot
      exchange enchantments" when there is nothing to restore).
- [ ] **Durability repair by an identical item** (two damaged pickaxes, no enchantments to merge): restores durability;
      does not count as a merge.
- [ ] **Exceptional refusals**: an exceptional item never takes part in a merge; check each message above once.
- [ ] Take: the quoted materials and levels are taken; the item's durability changes by the quoted amount; a second repair
      costs more than the first.

## 3. Vanilla clients on the same server

Join with an original 1.6.4 client on the same server.

- [ ] Table, default setting (`table.vanilla-clients=inventory-lapis`): the table has one slot; the green number is the
      level cost; the lapis comes from the vanilla client's inventory. With `messages.hints=true` one chat line at opening explains it.
- [ ] `table.vanilla-clients=refuse`: the vanilla client gets no window (and, with `messages.hints=true`, one chat line); a Rust client still gets the
      table.
- [ ] `table.vanilla-clients=vanilla`: the vanilla client gets the table with the cost as its number, and books show as
      vanilla does.
- [ ] Anvil: the vanilla client shows "Too Expensive!" above 39 where the extension applies, but the take works when the
      player has the levels. With `messages.hints=true` and `anvil.vanilla-chat-quotes=true` one chat line per changed quote appears
      (for example `Anvil: 8 x Diamond -> +41 % durability, 5 levels`).
- [ ] Vanilla enchanted items on the vanilla client look as usual (above-vanilla levels are plain numerals there).
- [ ] No crash, no desync: the vanilla client's inventory and the anvil's slots stay in step after several operations.

## 4. Turning it off

- [ ] Set `enchanting-rework=false` (or untick the row), restart: the table has one slot for every client; the anvil is
      vanilla; items with `RustEnch` data keep it but nothing reads it.

## 5. Knobs to tune after the playtest (`enchanting-rework.properties`)

Every knob is one line; the reference with ranges is `docs/extensions/enchanting-rework-config.md`.

| If the playtest shows | Try first (design 4.8) |
|---|---|
| merging is pointless (6 merges make the first full repair 79 diamonds) | `merge.debt=0.5`, then `merge.material-growth-max` lower |
| armour enchantments are too uniform | `bias.beta-max` higher, or `bias.candidates` up to 4 |
| armour quality bias is too weak | design 4.8 suggests `bias.beta-scale.armor=2`; **not a shipped key** (needs a new key first) |
| XP repairs are too cheap | `repair.x0` higher (curve shape unchanged) |
| exceptional items are too cheap to keep | `power.weight.<enchantment>` or `power.k`; design 4.8 also suggests `power.above-max-factor`, **not a shipped key** (needs a new key first) |
| too many or too few above-vanilla levels | `bonus.plus1` / `bonus.plus2` (per 10 000 rolls) |
| the table is too expensive or too cheap | `table.cost.min`, `table.cost.max`, `table.cost.offer-cap` |
| lapis costs feel wrong | `table.lapis.1` / `.2` / `.3` |
| vanilla players are shut out | `table.vanilla-clients` (`inventory-lapis` is the default) |

Re-run the simulation after any change: `python -I tools/scripts/ench_sim.py all`.
