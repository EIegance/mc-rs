# Enchanting Balance Rework

# Minecraft 1.6.4 — Custom Enchanting, Anvil, and Repair System

## 1. Objectives and design philosophy

Implement a custom enchanting and anvil system for the Rust-based Minecraft 1.6.4 server.

The system should preserve the visual style and general feel of vanilla Minecraft while introducing a more meaningful long-term equipment economy.

Core principles:

- Diamonds and equivalent equipment materials should remain valuable throughout a world's lifespan.
- High-level enchanting should have a lower XP cost than vanilla 1.6.4, while keeping its existing enchantment power and randomness.
- Level-30 enchanting should very rarely produce a single weak enchantment.
- Rare enchanting outcomes can exceed vanilla enchantment maximums by one or two levels.
- Enchanted books should be a deliberate, more difficult alternative to obtaining good equipment directly from the enchanting table.
- Equipment should be repairable indefinitely in principle, but repair costs should eventually make even exceptional items uneconomical to maintain.
- Exceptional items should have a higher initial repair cost but a substantially slower rate of repair-cost escalation.
- Remove the anvil's "Too Expensive" restriction. High costs must remain payable if the player has sufficient XP and materials.
- Renaming must remain unaffected by the custom repair economy.
- All costs, probabilities, enchantment weights, and repair parameters should be configurable.

Do not add new blocks, custom enchanting stations, or unnecessary visual elements.

## 2. Enchanting table changes

### 2.1 XP cost formula

Replace the existing XP-level consumption calculation with a formula that interpolates between these endpoints:

- Enchantment offer level 1 costs 1 XP level.
- Enchantment offer level 30 costs 10 XP levels.
- Intermediate levels scale smoothly between these endpoints.

Let `L` be the enchantment offer level, clamped to the range 1–30.

Use:

```
rawCost = 1 + 9 * (L - 1) / 29
costLevels = floor(rawCost + 0.5)
```

This is linear interpolation rounded to the nearest whole level.

Examples:

| Offer level | XP levels consumed |
| --- | --- |
| 1 | 1 |
| 5 | 2 |
| 10 | 4 |
| 15 | 5 |
| 20 | 7 |
| 25 | 8 |
| 30 | 10 |

The XP requirement and XP consumption should both use this calculated cost. A level-30 offer therefore requires 10 levels and consumes 10 levels, rather than requiring 30 levels but consuming only 10.

Keep the original offer level as the input to enchantment generation. Reducing the cost must not accidentally reduce the power of the enchantment roll.

Apply the formula only to enchanting-table XP consumption. Do not accidentally apply it to anvil repairs, book applications, book combinations, or other unrelated XP transactions.

### 2.2 Reintroduce lapis lazuli

Add lapis as a required input for enchanting-table operations.

Use the following initial configuration:

| Enchanting option | Lapis required |
| --- | --- |
| First option | 1 |
| Second option | 2 |
| Third option | 3 |

These amounts are based on the option's position, not its displayed enchantment level.

Requirements:

- Enchanting must fail if the player does not have sufficient lapis or XP.
- Consume lapis and XP only when an enchantment succeeds.
- Do not consume either resource on invalid transactions or failed validation.
- Preserve existing bookshelf and enchantment-power calculations.
- Make the lapis amounts configurable.

### 2.3 Remove enchanted books from table output

The enchanting table must no longer accept a book as an enchanting target or produce enchanted books.

Books may still be obtained through other existing server systems.

Do not remove enchanted books from the game or disable the ability to use books in the anvil.

### 2.4 Improve high-level enchantment outcomes

Rebalance enchantment selection probabilities, particularly for high-level offers.

A level-30 offer should very rarely produce only one weak enchantment, such as Efficiency III on a diamond pickaxe.

Do not simply guarantee multiple enchantments. A single-enchantment result must remain possible and should sometimes be desirable.

The desired behavior is:

- Higher offer levels favor higher individual enchantment levels.
- Higher offer levels improve the likelihood of additional compatible enchantments.
- Strong, useful single-enchantment outcomes are more likely than weak single-enchantment outcomes.
- Specialized enchantments remain possible, so protection types and utility enchantments are not removed from the pool.
- A good direct enchantment should remain capable of outperforming equipment built through book applications.
- The current rules determining enchantment compatibility should remain intact unless specifically changed by this system.

Implement a configurable quality-bias system rather than hard-coding exceptions for individual bad outcomes.

A possible approach is to generate several candidate outcomes using the existing enchantment-selection logic, score their quality, and use a weighted selection process that favors stronger candidates at higher offer levels. If using rerolls, impose a finite attempt limit and preserve randomness.

Use an outcome-quality score that accounts for enchantment identity, enchantment level relative to its vanilla maximum, and the number of compatible enchantments.

Initial balancing target: for a level-30 diamond pickaxe enchantment, the outcome consisting of Efficiency III and no other enchantments should occur in less than approximately 2% of successful enchantments. This is a configurable target to validate experimentally, not a rule that Efficiency III must be prohibited.

Keep these probability adjustments separate from the rare above-vanilla enchantment system described below.

## 3. Rare above-vanilla enchantments

Implement rare enchanting-table outcomes that can exceed a specific enchantment's vanilla maximum by one or two levels.

Examples:

| Enchantment | Vanilla maximum | +1 outcome | +2 outcome |
| --- | --- | --- | --- |
| Unbreaking | III | IV | V |
| Efficiency | V | VI | VII |
| Protection | IV | V | VI |

The list of eligible enchantments must be configurable.

### 3.1 Roll behavior

Apply the special roll after the normal enchantment outcome has been generated.

For the initial configuration:

- 98.9%: no above-vanilla bonus.
- 1.0%: one eligible enchantment receives +1 level.
- 0.1%: one eligible enchantment receives +2 levels.

These probabilities apply only when the generated result contains at least one eligible enchantment at its vanilla maximum. The three outcomes are mutually exclusive.

If multiple enchantments are eligible, randomly select one of them to receive the bonus. Allow no more than one above-vanilla bonus per item from a single enchanting operation.

Make these odds configurable.

Do not allow this system to produce enchantments below their normal minimum or to bypass ordinary enchantment compatibility rules.

### 3.2 Identification and restrictions

Any item containing an enchantment above that enchantment's vanilla maximum must be recognized as an exceptional item.

Requirements:

- Above-vanilla enchantment levels should use purple text in the relevant enchantment display.
- Normal vanilla-level enchantments should retain their existing appearance.
- The exceptional status must survive saving, unloading, reloading, dropping, trading, and restarting the server.
- Repairs and renaming remain permitted.
- Enchanted books cannot be applied to exceptional items. This applies even if the book would add a different enchantment or improve an enchantment that is not itself above the vanilla maximum.
- Combining another item with an exceptional item must not become an unintended workaround for the book restriction. Item-to-item enchantment merging is a separate, undecided feature.

Determine exceptional status from the actual enchantment levels, rather than trusting a client-provided flag.

## 4. Hidden enchantment-power score

Implement a hidden enchantment-power score used to calculate an item's repair material and XP costs.

The score should be based on the item's current enchantment set, not on a client-editable property.

For each enchantment:

```
enchantmentContribution =
    enchantmentWeight
    * (currentLevel / vanillaMaximumLevel)^2
```

Calculate:

```
S = sum(enchantmentContribution for all enchantments)
P = S / (S + 2)
```

Where:

- `S` is the total raw enchantment-power score.
- `P` is the normalized repair-power value.
- `P` is 0 for an unenchanted item and approaches 1 as enchantment power increases.
- `enchantmentWeight` defaults to 1.0 and can be configured separately for each enchantment.
- Use each enchantment's actual vanilla maximum level, even if the current level exceeds it.

The squared contribution makes higher enchantment levels disproportionately influential. Above-vanilla levels must contribute more power than vanilla maximum levels.

Recalculate this score whenever the item's enchantments change. It may be cached, but it must never become inconsistent with the actual enchantment list.

The score is hidden internal state and must not be exposed as a player-editable value.

## 5. Repair cost model

Implement independent material-cost and XP-cost curves.

The intended behavior is:

- Low enchantment power: cheaper initial repairs, but costs escalate rapidly.
- High enchantment power: more expensive initial repairs, but costs escalate more slowly.
- Even exceptional equipment can eventually become too expensive to repair in practical terms.
- There must be no arbitrary repair-count limit or anvil XP ceiling.
- don't increase `enchantmentPower` merely because an item was assembled through several merges. Its actual enchantments already determine its power. The separate merge debt and growth penalties should account for the extra cost of constructing equipment through the anvil, without artificially inflating the item's enchantment quality.

### 5.1 Persistent repair history

Each repairable item needs a hidden persistent value:

```
repairDebt
```

This represents the cumulative durability restored over the item's lifetime, measured in full-durability equivalents.

For every successful repair:

```
repairDebt += durabilityRestored / maximumDurability
```

Examples:

- Restoring 25% of the item's maximum durability adds 0.25.
- Restoring 50% adds 0.50.
- Restoring an entire durability bar adds 1.00.

The value must never decrease or reset as a result of renaming, changing repair material, changing repair method, applying an enchanted book, or transferring the item.

Use a persistent fixed-point representation if necessary to avoid floating-point drift.

Natural durability loss does not reduce repair debt. Only durability actually restored increases it.

### Merge-related repair debt

Track two additional persistent values:

- mergeDebt: cumulative repair-cost debt generated by successful
enchantment-merging operations.
- enchantmentMergeCount: total number of successful enchantment-merging
operations performed on the item's current lineage.

Do not add merge debt directly to repairDebt, because repairDebt must
continue to represent actual durability restored.

Each successful enchantment merge increases mergeDebt by the configured
merge penalty and increments enchantmentMergeCount by one.
Both values must persist across all item operations and serialization.

### 5.2 Cost curve

Let:

- `P` = current normalized enchantment-power score.
- `Q` = repair debt before the current operation + mergeDebt.
- `d` = the fraction of maximum durability being restored, between 0 and 1.
- `M0` = base material units required to restore one full durability bar.
- `X0` = base XP levels required to restore one full durability bar.

Define the curve:

```
curve(Q, d, g) = (g^(Q + d) - g^Q) / (g - 1)
```

This formulation makes the cost of a full durability-bar equivalent at the beginning of a repair lifecycle equal to its base cost. Later durability restoration becomes progressively more expensive.

For the initial configuration, use:

```
materialBaseMultiplier = 1 + P
materialGrowth = 1.08 + 0.50 * (1 - P)

xpBaseMultiplier = 1 + P
xpGrowth = 1.04 + 0.25 * (1 - P)
```

Then calculate:

```
materialCost =
    ceil(M0 * materialBaseMultiplier
         * curve(Q, d, materialGrowth))

xpCostLevels =
    ceil(X0 * xpBaseMultiplier
         * curve(Q, d, xpGrowth))
```

For a nonzero repair, the payable material and XP costs must be at least one unit each.

These initial constants are configurable and should be validated through balancing tests.

Apply additional growth penalties for enchantment-merging history:

materialGrowth =
baseMaterialGrowth
+ min(enchantmentMergeCount * materialMergeGrowthPenalty,
maximumMaterialMergeGrowthPenalty)

xpGrowth =
baseXpGrowth
+ min(enchantmentMergeCount * xpMergeGrowthPenalty,
maximumXpMergeGrowthPenalty)

Use the configurable values specified in Section 8.

The initial material and XP costs must still be determined by the
existing enchantment-power formulas. Merge-related debt raises the
effective repair history, while the additional growth penalties make
future costs escalate more rapidly for heavily merged equipment.

### 5.3 Base costs and material equivalence

Use the existing material repair equivalence where appropriate.

For the initial implementation:

- Repairing diamond equipment has a base material cost of 4 diamonds per full durability bar before enchantment-power and repair-history modifiers.
- Other materials use a configurable base cost based on their valid repair material and durability restoration value.
- `X0` initially equals 2 XP levels per full durability bar before modifiers.

All costs must be calculated from the requested durability restoration. Partial repairs should not reset or bypass the cost curve.

If the anvil accepts multiple quantities of repair material, calculate the achievable durability restoration from the available amount and the current item's quote. Display both the resulting restoration and its cost.

Rounding should be performed once per final transaction quote wherever possible. Splitting a repair into repeated small operations must never make the same total durability restoration cheaper than repairing it in a single operation.

### 5.4 Intended cost-curve behavior

With the proposed parameters, an unenchanted item has a lower initial repair cost and a material growth factor of 1.58. As enchantment power increases, the initial cost rises and the growth factor approaches 1.08.

For XP, the growth factor ranges from 1.29 at zero enchantment power toward 1.04 at very high enchantment power.

This should result in the intended crossover: ordinary items are economical to repair early in their lifetimes, while high-power items have a higher initial cost but can become the more economical items to preserve after repeated repairs.

Validate the material and XP curves independently. Do not assume that a change to one curve automatically produces acceptable behavior in the other.

### 5.5 Repair methods

Separate durability repair from enchantment transfer.

- Repair with raw or equivalent materials must use the custom material and XP formulas.
- If repairing with another tool is supported, charge the custom XP cost and update the target's repair debt according to the actual durability restored.
- Repairing with another item must not reset the target's repair debt.
- A donor item must not transfer its repair debt to the target as a way to reduce costs.
- Do not merge enchantments when performing a durability-only repair.
- Book application and book combination must not reset repair history.

The repair API should calculate costs based on the final operation and actual durability restored, rather than modifying prices solely through the number of materials placed in an input slot.

## 6. Anvil functionality and book handling

### 6.1 Remove the "Too Expensive" restriction

Remove the anvil's hard XP-cost refusal and "Too Expensive" message.

An operation must not be rejected solely because its cost exceeds 39 levels.

This applies to repairs, book applications, and book combinations.

The operation is permitted if the player can afford its actual XP and material costs and the operation is otherwise valid.

Do not remove existing prior-work cost increases from book application or book combination merely to remove the 39-level cap. Retain those increases unless a separate change is explicitly required.

Ensure all calculations and UI displays can represent high costs without integer overflow. A technical numerical safety limit is acceptable, but do not introduce another hidden gameplay cap equivalent to the old 39-level restriction.

### 6.2 Book application and combination

Preserve the normal anvil ability to:

- Apply an enchanted book to compatible equipment.
- Combine two compatible enchanted books, consuming both inputs and producing the normal combined-book result.
- Upgrade enchantments according to the existing anvil combination rules.
- Charge XP for book operations.
- Retain normal enchantment compatibility restrictions.

Enchanted books must not be obtainable from the enchanting table.

When a book is applied to an item, the item's resulting enchantment set determines its new enchantment-power score. Its repair debt must be preserved.

Reject all enchanted-book applications to items that contain any above-vanilla enchantment level. Show an appropriate message without altering the item.

Item-to-item enchantment merging must not bypass the restriction on
exceptional items. If either input contains an enchantment above its
vanilla maximum, enchantment merging is forbidden.

Normal item-to-item enchantment merging remains supported for eligible
items that contain only vanilla-level enchantments.

### 6.3 Renaming

Preserve the server's existing naming behavior and cost.

A rename-only operation must:

- Not require diamonds or other repair materials.
- Not use the custom material-repair or XP-repair formulas.
- Not increase repair debt or reset prior-work history.
- Remain possible on items with above-vanilla enchantments.
- Not be blocked because repair costs would be high or exceed 39 levels.

When an operation combines renaming with a genuine repair or book operation, charge for the actual repair or book operation, but do not apply an additional custom penalty for the name itself.

## 7. Anvil user interface

Add an explicit material-cost preview.

When an item is placed in the anvil, display the expected cost to repair its remaining durability using the valid repair material for that item.

For example:

```
Repair material: 8 Diamonds
XP cost: 5 levels
```

These numbers are illustrative only.

The UI must:

- Show the correct material name and quantity, including equivalent materials for non-diamond equipment.
- Recalculate when the input item changes, its durability changes, or its enchantments change.
- Update the quote as repair materials are inserted or removed.
- Show the expected durability restoration for a partial repair.
- Communicate insufficient materials or insufficient XP clearly.
- Display the actual XP cost, not merely the old vanilla prior-work penalty.
- Avoid displaying the old "Too Expensive" message.
- Leave naming-only behavior unaffected by the custom repair display and cost system.

The quote should be calculated by the same authoritative code used to validate the final anvil transaction. The client and server must not maintain separate competing cost calculations.

## 8. (SUPERSEDED, old draft) Undecided feature: combining two items for enchantments

> Superseded by the later section 8 "Item-to-item enchantment merging" (user, 2026-10-22: "that was an old piece of writing, i do want merging"). Only its idea of separate per-path policy switches still applies.

Do not silently implement unrestricted item-to-item enchantment merging.

Create a separate policy/configuration switch so this can be decided independently of book combination and durability repair.

Recommended initial behavior:

```
book_to_book_combination = enabled
book_to_item_application = enabled
item_to_item_durability_repair = configurable
item_to_item_enchantment_merge = disabled
```

Keep the code paths separate so the policy can be changed later without rewriting the repair system.

If item-to-item enchantment merging is added later, it must have explicit rules for:

- Which enchantments transfer.
- How equal-level enchantments combine.
- Whether enchantments can exceed vanilla maximums.
- How conflicting enchantments are handled.
- How both items' repair histories and prior-work penalties are handled.
- Whether exceptional items can receive enchantments through item merging.

Do not allow this undecided feature to bypass the book restrictions for above-vanilla items.

## 8. Item-to-item enchantment merging

Enable item-to-item enchantment merging as a supported anvil operation.

Players may combine compatible equipment to transfer or upgrade enchantments, following the existing vanilla anvil compatibility rules wherever possible.

### Enchantment merging rules

- The target item receives compatible enchantments from the donor item.
- Equal-level enchantments combine according to vanilla rules, including upgrading an enchantment when applicable.
- Incompatible enchantments must not bypass existing compatibility restrictions.
- The donor item is consumed on a successful enchantment merge.
- Combining items for enchantments must not reset either repair history or prior-work penalties.
- Each successful enchantment-merging operation increases the target item's hidden merge history.
- Combining items solely to restore durability must not count as an enchantment merge.

### Exceptional items

For the initial implementation, if either item contains an enchantment above its vanilla maximum, disable enchantment merging between those items. Durability-only repairs and renaming remain available.

This prevents rare above-vanilla enchantments from being transferred to other equipment or used to bypass the restriction against adding enchantments to exceptional items.

### Increased repair costs

Item-to-item enchantment merging must make the resulting item more expensive to maintain than an otherwise equivalent item enchanted directly or customized using books.

Track a separate hidden enchantment-merge count and merge-related repair debt.

Initial configurable defaults:

- Each successful enchantment merge adds 1.0 full-durability equivalent to merge-related repair debt.
- Each successful merge increases the future material repair growth factor by 0.04, up to a maximum additional increase of 0.24.
- Each successful merge increases the future XP repair growth factor by 0.02, up to a maximum additional increase of 0.12.
- Enchantment-merging operations must also retain the normal anvil XP costs and prior-work penalties.

These penalties are cumulative and persist through repairs, book applications, renaming, item transfers, saving, and server restarts.

All values must be configurable. Do not impose the old 39-level anvil cost restriction.

## 9. Persistence, implementation, and configuration

Persist all state needed to preserve item behavior across save/load cycles.

At a minimum, retain:

- Repair debt.
- Existing enchantments and their exact levels.
- Any existing anvil prior-work data required by the normal book-combination rules.
- mergeDebt
- enchantmentMergeCount

The enchantment-power score should be derived from the actual enchantments or safely cached and invalidated when they change.

Do not reset custom metadata during item creation, cloning, moving items between inventories, applying books, repairing, renaming, or serializing.

Organize the implementation into separate components for:

1. Enchanting-table XP and lapis costs.
2. Enchantment-selection quality bias.
3. Above-vanilla enchantment rolls.
4. Enchantment-power scoring.
5. Repair material and XP quotes.
6. Anvil operation validation and book handling.
7. UI cost presentation.
8. Persistent item repair metadata.

Make balancing values configurable instead of scattering constants throughout the code.

Document each configurable probability, curve parameter, base cost, and enchantment weight.

## 10. Testing and acceptance criteria

Add deterministic unit tests and repeatable distribution tests.

### Enchanting costs

Verify that offer levels 1 and 30 cost exactly 1 and 10 levels, respectively, and that intermediate costs are monotonic and remain between 1 and 10.

Verify that the cost change does not reduce the actual enchantment power used to generate a result.

### Lapis

Verify that each slot consumes the configured amount and that failed transactions do not consume resources.

Verify that books cannot be enchanted at the table.

### Enchantment odds

Simulate large batches of enchantments at low, medium, and high offers.

Verify that high-level offers favor stronger outcomes without guaranteeing multiple enchantments.

Measure the frequency of level-30 pickaxes receiving only Efficiency III. Use the configured target of less than approximately 2% as the initial regression test.

### Above-vanilla enchantments

Verify the configured +1 and +2 probabilities over large sample sizes.

Verify that only eligible enchantments can exceed their vanilla maximum and that an item receives no more than one bonus from a single enchanting operation.

Verify purple display formatting and persistence after server restarts.

Verify that enchanted books cannot modify exceptional items, but repairs and renaming still work.

### Repair economy

Test unenchanted, lightly enchanted, heavily enchanted, and above-vanilla items.

For each category, test partial repairs and full repairs at progressively larger repair-debt values.

Verify that higher-power items have higher initial costs but slower cost escalation under the configured formulas.

Verify that costs continue increasing with repair debt and that repeatedly splitting a repair cannot be used to reduce the total cost.

Verify that no repair method, book application, renaming operation, or item transfer resets repair debt.

Verify that items with identical enchantments and durability have
higher repair costs after enchantment merging than items enchanted
directly.

Verify that successive enchantment merges increase both the effective
repair debt and the applicable repair growth factors, subject to their
configured maximum penalties.

### Anvil and naming

Verify that book-to-book combination and book application remain functional.

Verify that costs above 39 levels can be paid when the player has sufficient levels.

Verify that rename-only operations do not consume diamonds, add repair debt, or trigger custom repair costs.

Verify that cost previews always match server-side transaction validation.

Verify that compatible vanilla-level items can merge enchantments.

Verify that items containing above-vanilla enchantments cannot transfer
or receive enchantments through item-to-item merging.

Verify that durability-only repairs do not increment enchantmentMergeCount.

### Final requirement

Before treating this implementation as balanced, expose the relevant parameters to configuration and run comparative simulations. The formulas and default constants above are the initial design; the underlying behavior and invariants are the requirements.