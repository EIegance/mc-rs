# Enchanting / anvil / repair rework: design and balancing (ENCH)

Status: design + simulations, no gameplay code yet (2026-10-22). Source of requirements:
[`enchanting-rework-spec.md`](enchanting-rework-spec.md) (user-approved 2026-10-22). Of its two "## 8" sections, the
second (item-to-item enchantment merging ENABLED, with merge debt and growth penalties) is the decision; the first is
superseded except for its per-path policy switches, which are kept (section 7 of this document).

Simulations: `python -I tools/scripts/ench_sim.py <costs|power|repair|split|overflow|bonus|dist|tune|golden|all>`
(pure Python, seconds). Its vanilla generator is an exact port of 1.6.4's `EnchantmentHelper.getEnchantmentEntries`
(java.util.Random, the f32 noise, Java 8 `HashMap` iteration order, `WeightedPicker`); it was cross-checked against the
oracle-tested Rust core (`crates/mc-core/src/enchant.rs`): 27 000 outcomes over 9 item / offer pairs, 0 differences
(one temporary integration test, removed). Every table below is that script's output (n = 100 000 unless stated);
`tools/scripts/test_ench_sim.py` pins the model (cost table, K = 1 = vanilla, bias target, bonus rules, split theorem).

This is an **extension**: core stays bug-for-bug 1.6.4. With the extension off (the default), not one byte, Random draw,
NBT tag or packet differs from vanilla (gate: section 9).

---

## 0. Vanilla 1.6.4 facts the design builds on

| Fact | Where | Consequence |
|---|---|---|
| The table menu has ONE slot (no lapis); `onButtonClick` needs `xpLevel >= cost` and takes `cost` levels: a level-30 offer requires AND consumes 30 levels (the "requires 30, consumes 3" rule is 1.8) | `EnchantingTableMenu` | the new cost (10 levels at L = 30) is a cut from 30, not from 3 |
| Offers: `v = nextInt(8) + 1 + (shelves >> 1) + nextInt(shelves + 1)` (shelves capped at 15); option 1 `max(v / 3, 1)`, option 2 `v * 2 / 3 + 1`, option 3 `max(v, 2 * shelves)`: with 15 shelves option 3 is always 30 | `EnchantmentHelper.getRequiredXpLevel` | L = 30 is the common top offer; offer levels never exceed 30 |
| The costs reach the client as window properties 0..2 (Packet105, a `short`); the client greys a button out when its level is below the property and only then sends Packet108 | `EnchantingTableScreen.mouseClicked`, `onButtonClick` on the client | a vanilla client can be told the extension's cost instead of the offer level (section 2.1) |
| Generation: enchantability `e/2`, `1 + nextInt(e/4+1) + nextInt(e/4+1)`, `(int)((that + L) * (1 + (nextFloat()+nextFloat()-1) * 0.15F) + 0.5F)` (f32); pool = every enchantment of the item's category with a level whose `[min, max]` contains it (highest such level); pick by weight; then `while nextInt(50) <= v { drop incompatible; pick; v >>= 1 }` | `getEnchantmentEntries` | a single enchantment at L = 30 happens 32 % of the time (table 4.2) |
| Category quirks: Unbreaking is `DIGGER` (tools only at the table, never swords/armour/bows); Thorns `ARMOR_TORSO`; Feather Falling `ARMOR_FEET`; Respiration / Aqua Affinity `ARMOR_HEAD`; protections are mutually exclusive except Feather Falling | `Enchantment*.java` | a chestplate gets at most one protection + Thorns: armour cannot reach multi-enchant quality like tools |
| Tool classes in the rework: swords (Weapon), shovels / pickaxes / axes (Digger, tier enchantability), bows (Bow), armour (per slot). Hoes (290-294, decision `pending/ench-hoes.md`) are Digger tools of their tier's enchantability (wood 15, stone 5, iron 14, diamond 10, gold 22) with the tier's repair material (planks, cobblestone, iron ingot, diamond, gold ingot) and take Efficiency, Silk Touch, Unbreaking, Fortune; vanilla hoes have neither | `ench_ext/hoes.rs`, `Item.getIsRepairable` absent in 1.6.4 | the rework adds hoes as a tool class; vanilla with the rework off: no repair, no enchanting |
| Diamond (enchantability 10) never reaches Efficiency V or Sharpness V at the table (modified level <= 40, needs 41 / 45); bows (enchantability 1) never reach Power V (needs 41, max 36) | min/max XP formulas | the above-vanilla roll ("at its vanilla maximum") is mostly triggered by Unbreaking III, Protection IV, Feather Falling IV, Knockback II, Punch II (table 4.3) |
| Anvil: material repair `min(damage, max/4)` per unit, XP `max(1, restored/100) + enchantCount` per unit, plus prior work `RepairCost(left) + RepairCost(right) + sum(i + level * typeCost)` over the result's enchantments; a result costing >= 40 is null unless creative; a rename-only cost is clamped to 39 | `AnvilMenu.updateResult` | a vanilla Efficiency V / Unbreaking III / Fortune III diamond pickaxe costs 6 levels per diamond + 29 prior work: 4 diamonds = 53 levels, "Too Expensive!" (1 diamond = 35, then 37, 39, refused) |
| `RepairCost` after any anvil result: `max(left, right) - 9 if the result has a custom name, floored at 0, + 2` | same | vanilla's naming discount on prior work stays as is for book / merge operations; a rename-only operation leaves `RepairCost` alone (section 5, row 1) |
| "Too Expensive!" is drawn by the CLIENT whenever property 0 >= 40 (not creative); the result slot itself is whatever the server sent; the client's `canPickUp` checks `xpLevel >= property 0` | `AnvilScreen.renderLabels`, result slot | a vanilla client can still take a >= 40 result the server offers; only the label lies (section 2.3) |
| The client runs its own `updateResult` on every input change (no `isMultiplayer` guard) and its own `minRepairItemCount` prediction on take | `AnvilMenu` on the client | a vanilla client predicts vanilla results; the server must force-resend slot 2 and property 0 for it (section 2.3) |

---

## 1. Architecture

### 1.1 One pure module, used by server and client

`crates/mc-core/src/ench_ext/` (new; no world access, no I/O, no Random of its own):

| File | Contents (pure functions; `cfg: &EnchConfig` everywhere) |
|---|---|
| `config.rs` | `EnchConfig` (every number and switch of section 7), `Default` = the table in 7, `parse(text) -> Result<EnchConfig, Vec<ConfigError>>`, `to_text(&self) -> String` (canonical, every key, sorted; floats printed with Rust's shortest round-trip form, so text -> struct -> text is the identity and both sides get bit-identical numbers) |
| `table.rs` | `table_cost(cfg, offer) -> i32`, `lapis_cost(cfg, option) -> i32`, `table_accepts(cfg, stack) -> bool` (no books), `quality(cfg, entries) -> f64`, `beta(cfg, offer) -> f64`, `generate(cfg, random, item_id, offer) -> Option<Vec<Entry>>` (quality-biased, section 4.2), `bonus_roll(cfg, random, entries) -> (Vec<Entry>, u8)` |
| `power.rs` | `vanilla_max(id)`, `is_exceptional(stack)` (any enchantment level above its vanilla maximum, read from the actual `ench` / `StoredEnchantments` list), `power_score(cfg, enchantments) -> (S, P)` |
| `repair.rs` | `RepairState` (the `tag.RustEnch` values), `read(stack)` / `write(stack)`, `price(q, k, g)`, `quote(cfg, stack, restored) -> Quote`, `max_restorable(cfg, stack, units) -> (restored, Quote)` |
| `anvil.rs` | `classify(cfg, left, right, name, creative) -> AnvilOp`, `evaluate(cfg, op, player_level) -> AnvilOutcome { result, xp, materials_used, debt updates, message, vanilla_cost_view }` |
| `hoes.rs` | the hoes of the rework: `rework_class(id)` (tool class and enchantability), `repair_ingredient(id)`, `can_enchant(ench, stack)` (vanilla's rule plus the digger enchantments on a hoe) |

The existing vanilla functions (`enchant::enchantment_entries`, `anvil::update_result`) are untouched; the extension
calls them (the bias draws its candidates with the unchanged vanilla generator; book / merge pricing calls the
vanilla anvil arithmetic with the 40-level refusal removed by the caller).

The server (`mc-server/src/menu_net.rs`, `mc-core/src/menu.rs` enchant/anvil branches) and the Rust client
(`client/src/container_screens/{enchanting_table,anvil}.rs`, the client-side `PlayerMenu`) call the same functions
with the same inputs (the slot contents the server synced, the config the server sent), so the client's preview IS the
server's validation; the server stays authoritative (it recomputes on every click and ignores what the client thinks).
The Rust client additionally compares its own quote with the server's property 0 and logs a mismatch (debug only).

Determinism across platforms: no `f64::powf` / `exp` / `ln` from the platform libm anywhere in `ench_ext`. Integer
powers are repeated multiplication (`ipow`); `g^x` = `soft_math::exp2(x * (strict_math::log(g) / LN2))` (both already
in `mc-jvm`: fdlibm `log`, correctly rounded `exp2`); everything else is IEEE `+ - * /`, identical everywhere. The
selection weights and the repair price are therefore bit-identical on Windows / Linux / macOS, client and server.

### 1.2 Configuration

- Master switch: `server.properties` key `enchanting-rework=false` (written with its default like every other key,
  read through `mc_server::properties`, carried by `HostConfig` / `mc_serve.rs` / `integrated.rs` like
  `announce-achievements`).
- Parameters: `enchanting-rework.properties` next to `server.properties` (flat `key=value`, Java-properties syntax,
  missing keys written back with their defaults on start, unknown keys reported on the console and ignored, invalid
  values refuse to start with the line number, as `server.properties` does). Flat properties instead of TOML: the same
  parser family as `server.properties`, no new dependency, trivially sent over the wire.
- Single player: an Extensions-screen row `enchanting_rework` (`ExtOptions`, `When::NextWorld`, default off; launcher
  `ext_file.rs` / `extensions_tab.rs` likewise), passed to the integrated server at world start like
  `announce_achievements`. The parameter file for single player is `<game dir>/enchanting-rework.properties` (written
  with defaults on first use). Turning it off later is harmless: the items keep their `RustEnch` tag, which vanilla
  rules ignore. A per-world override (a `rustext.properties` in the world folder) is left for later (ENCH-7 lists it).
- The server sends the canonical `to_text()` to every Rust client that announced the channel (1.3). The client never
  reads a local parameter file while connected to a server; in single player it is the integrated server that sends it.

### 1.3 The `MCRS|Ench` plugin channel (Packet 250)

Same convention as `MCRS|Skin` (`crates/mc-net/src/skin_channel.rs`): a new `crates/mc-net/src/ench_channel.rs`.

| Direction | Message | Payload |
|---|---|---|
| C -> S | `REGISTER` (NUL-separated list) | includes `MCRS|Ench` (sent at login together with `MCRS|Skin`) |
| S -> C | `MCRS|Ench` kind 0 `Config` | `[VERSION=2][0][u16 len][to_text() UTF-8]`, sent once in reply to the REGISTER, only when the extension is on |
| S -> C | `MCRS|Ench` kind 1 `Notice` | `[1][u8 code][u16 len][UTF-8 text]`: a refused operation's reason (book on exceptional item, not enough lapis ...) for the Rust UI; vanilla clients get the same text as chat |

- Size: the canonical text is about 3 KB (Packet 250 carries up to 32 767 bytes); refuse > 16 KB on receipt.
- The extension is ON for a player iff the server's switch is on; the player is "ext-capable" iff it sent the
  REGISTER AND the server has already sent it the Config. Because TCP keeps order, any window the server opens after
  sending the Config reaches the client after the Config: the 2-slot table layout (2.1) is decided per window from that
  one flag on the server, and the client uses it iff it has received a Config. No race.
- Versioning: a Config with an unknown VERSION is ignored by the client (it then behaves as a vanilla client: inventory
  lapis, no quote panel); the server sees no difference, so it must treat that player as vanilla: the client answers
  the Config with a one-byte `MCRS|Ench` kind 2 `Ack [VERSION]`, and only an acked player is ext-capable. (The window
  decision uses "acked", which arrives before any later click of that client.)
  VERSION 2 (ENCH-FIX-1122, E7) marks the rule changes of the flat rename cost, hoe repair, `table.unbreaking-any` and the
  merge's carried debt: an older Rust client ignores the Config, never acks and is served as a vanilla client.

---

## 2. Protocol and client compatibility

### 2.1 The enchanting table (lapis)

1.6.4's table window (type 4) has one container slot; a vanilla client builds that layout itself and would crash or
desync on a second one. Options considered:

| Option | Vanilla client | Rust client | Verdict |
|---|---|---|---|
| A. second container slot for everyone | breaks (slot indices shift; client has no slot 37) | fine | rejected |
| B. second slot for ext-capable clients only, appended at index 37 (after the hotbar) | unchanged window | real lapis slot | **yes, for Rust clients** |
| C. vanilla clients: refuse the table ("use the Rust client") | cannot enchant at all | - | config option only |
| D. vanilla clients: take lapis from the inventory | works, invisible cost | - | **yes, default for vanilla clients** |
| E. vanilla clients: extension off per player (vanilla table) | 30-level costs, books from the table | - | rejected as default: it reopens the book route the spec closes |

Recommendation: **B for ext-capable clients, D for vanilla clients** (`table.vanilla-clients=inventory-lapis`, other
values `refuse`, `vanilla`).

B in detail: the menu is `[0] item, [1..=36] player inventory (vanilla order), [37] lapis`. Appending keeps every
vanilla index (Packet102 clicks, Packet103/104, the `moveItem(stack, 1, 37, true)` quick-move range of slot 0) exactly
as in vanilla; only index 37 is new. Packet100 announces 2 slots. Slot 37 accepts only lapis (item 351, damage 4), any
stack size up to 64; shift-click of lapis from the inventory goes to 37 first (then the item slot rules as vanilla);
shift-click from 37 goes to the inventory (`moveItem(1, 37, true)`); closing drops slot 37 like slot 0
(`player.dropItem`, vanilla's close behaviour).

Window properties 0..2:
- ext-capable client: the OFFER level L (as vanilla: "power"); the client derives cost and lapis from the Config.
- vanilla client: the level the offer NEEDS (`table_required(L)` = L; user 2026-10-24: a level 30 offer needs level 30
  held, though only `table_cost(L)` is taken), so the vanilla client's own button check `xpLevel >= property` is the
  rework's rule and the green number is the vanilla one. On opening the table a vanilla player gets one chat line:
  `Enchanting: options cost 1 / 2 / 3 lapis lazuli from your inventory; the green number is the level you need; fewer levels are taken.`

Click (Packet108, server, both kinds of client), in this order (nothing is consumed before the last step):
1. `costs[id] > 0`, the item present and `table_accepts` (books are refused: they get no offers at all, see 2.4).
2. `xpLevel >= table_required(L)` (= L, the offer's own level) or creative; only `table_cost(L)` is taken (step 5).
3. lapis: ext-capable: slot 37 holds >= `lapis(id)`; vanilla: the main inventory (slots 0..35, `PlayerInventory`
   order) holds >= `lapis(id)` in total; creative needs none. Failure: `Notice` / chat
   `Not enough lapis lazuli: this option needs 3.`, nothing changes, the menu still updates its listeners (as vanilla
   does after a failed click).
4. `generate(...)` with the menu's Random (section 4.2 for the draw order). `None` (nothing enchantable: cannot happen
   for a table-accepted item, kept for safety) = failure, nothing consumed.
5. Success: take `table_cost(L)` levels (`AddLevels(-cost)`, not in creative), take the lapis (slot 37, or the first
   inventory slots holding lapis, in index order; not in creative), apply the entries (`addEnchantment`), then the
   vanilla `onContentsChanged` (new seed + three new offers).

### 2.2 Purple above-vanilla levels

- Rust client: in `item_render::tooltip` an enchantment line whose level exceeds its vanilla maximum is drawn in
  `§d` (light purple, 0xFF55FF, the colour of the EPIC rarity); other lines keep vanilla `§7`. Numerals come from the
  language file (`enchantment.level.N`).
- Vanilla client: 1.6.4's `en_US.lang` carries `enchantment.level.1` to `.10` (to be confirmed in ENCH-6 by a lang-file
  check: if VI / VII were missing the vanilla client would print the raw key), so a vanilla player sees
  `Efficiency VI` in the normal grey. No colour is possible without changing the item: the recommended fallback is
  **none**. Optional switch `display.lore-marker=false`: when true, the table writes one lore line `§5§oExceptional`
  into `display.Lore` when it grants a bonus (an exceptional item's enchantment set never changes afterwards through
  the anvil, so the marker cannot go stale through normal play). Off by default: it puts visible data into items and
  into vanilla exports.

### 2.3 The anvil quote and "Too Expensive"

- The XP cost stays in window property 0 (vanilla semantics: the levels the take costs), clamped to 32 767 (a
  `short`); a quote above that is unaffordable anyway (no result is offered).
- Rust client: the quote panel (6.1) from `ench_ext::anvil::evaluate` on the synced slots; no "Too Expensive!" when
  the extension is on.
- Vanilla client: it draws "Too Expensive!" for property >= 40 by itself; the label cannot be suppressed. The server
  still puts the result in slot 2, and the vanilla client's `canPickUp` (`xpLevel >= property`) lets a player who can
  pay take it: the operation works, only the label is wrong. Mitigations:
  - **force resend**: after every anvil update for a vanilla client, the server sends slot 2 (Packet103) and property
    0 (Packet105) even when unchanged, because the vanilla client recomputes a vanilla result locally on every input
    change and would otherwise keep showing it;
  - **chat quote** (`anvil.vanilla-chat-quotes=true`): when the quote of a repair changes, one line
    `Anvil: 8 x Diamond -> +41 % durability, 5 levels` (or `... 47 levels (your client shows "Too Expensive!", the repair still works)`),
    at most one line per second per player; refusals (book on an exceptional item) as chat lines too.
- Material consumption on take: the server consumes the quoted units; the vanilla client predicts vanilla's
  `minRepairItemCount`; the server's slot 1 changed, so its next Packet103 corrects the client (verified pattern: the
  server's own change is always sent).

### 2.4 Books at the table

`table_accepts(stack)` is `is_enchantable(stack) && stack.id != BOOK`: a book in the table gets costs `[0, 0, 0]`
(vanilla's "not enchantable" path), so both kinds of client show no offers and no click can succeed. Enchanted books
stay in the game (villagers, chests, existing items) and the anvil keeps using them.

With `table.books=true` the table's bonus roll (4.3) may leave a book above the vanilla maximum. User decision 2026-11-22
(E6): such a book KEEPS its level, no clamp, when it is applied (row 5) or combined (row 6): the anvil limits a result level
to `max(vanilla max, the level the left item holds, the level the book holds)`, so a level an input already has is never lost
and combining two equal levels never raises it further (an equal vanilla-range pair still stops at the vanilla maximum). The
other anvil rules still apply: an item that became exceptional refuses further books and merges (rows 4 and 5).

### 2.5 Single player and LAN

The integrated server + the Rust client are always ext-capable (the client sends the REGISTER to its own integrated
server like to any other). A world opened to LAN serves vanilla clients by 2.1 D / 2.3.

---

## 3. Persistence

Item NBT, namespaced compound in the item's `tag`:

```
tag: {
  ench: [...]             (vanilla, levels may exceed the vanilla maximum)
  RepairCost: int         (vanilla prior work, kept by book / merge operations as vanilla)
  RustEnch: {
    V: byte 1             (format version)
    RepairDebt: int       (micro-bars: 1 000 000 = one full durability bar restored)
    MergeDebt: int        (micro-bars, += merge.debt * 1e6 per enchantment merge)
    MergeCount: int       (successful enchantment merges)
  }
}
```

- Absent compound = all zero. The compound is written only when a value becomes non-zero (an item that never met the
  extended anvil carries no extra bytes; with the extension off nothing is ever written).
- `int` micro-bars hold 2 147 bars; additions saturate at `i32::MAX`. A full bar costs more than a full inventory of
  material from about 15 to 30 bars on (4.7): saturation is unreachable in play and harmless if forced.
- Exceptional status and the power score are NOT stored: both are derived from the actual `ench` list on every use
  (cheap; no cache to invalidate; nothing a client could forge: survival clients never send item NBT, and creative
  players can create any item anyway, as in vanilla).
- Every item path in the port copies the whole `tag` (ItemStack copy, split, merge into stacks: unstackable tools
  never merge; drop / pickup, chests, hoppers, trading, Packet103/104/107, region save/load, `/give` keeps what it is
  given). ENCH-3's test round-trips a tagged item through each of these.
- Vanilla compatibility: vanilla 1.6.4 keeps unknown tag keys through every operation (it copies the compound), so a
  vanilla server / client carries `RustEnch` harmlessly. Export to vanilla **keeps** the tags (decision): stripping
  them would let a player launder repair debt through export + re-import, and the data is inert in vanilla. Above-vanilla
  enchantment levels are valid vanilla data (vanilla applies them: Efficiency VII digs faster, Unbreaking V lasts
  longer, as MCEdit-made items always did); the export report (rule 3) lists the count:
  `N items carry enchantment levels above vanilla maximums (vanilla plays them as they are); M items carry RustEnch repair data (ignored by vanilla).`

---

## 4. The math

### 4.1 Enchanting cost (spec 2.1)

`cost(L) = floor(1 + 9 (L - 1) / 29 + 0.5)`, L clamped to 1..30, computed in integers as
`(2 * (29 * lo + (hi - lo) * (L - 1)) + 29) / 58` with lo = 1, hi = 10 (no ties exist: `18 (L - 1)` is even and 29
odd, so the integer and the float formula agree for every L; the script asserts it). Generation uses the unclamped
original L.

| L | 1-2 | 3-5 | 6-9 | 10-12 | 13-15 | 16-18 | 19-21 | 22-25 | 26-28 | 29-30 |
|---|---|---|---|---|---|---|---|---|---|---|
| levels | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |

Exact: 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 10, 10 for L = 1..30
(spec examples 1->1, 5->2, 10->4, 15->5, 20->7, 25->8, 30->10 all hold; monotone, within 1..10). Vanilla takes L levels.
Lapis: option 1 / 2 / 3 = 1 / 2 / 3, by position.

### 4.2 Quality bias (spec 2.4)

Algorithm (`table::generate`, all draws from the table menu's own Random, in this order):

1. Draw K candidate outcomes with the **unchanged vanilla generator** `enchantment_entries(random, item, L)`, one
   after another (K = `bias.candidates`).
2. If K = 1: return the candidate (no further draw: K = 1 is vanilla exactly, draws included).
3. Score each: `q = sum over entries of value(e) * (level / vanillaMax(e))^a + extraBonus * (n - 1)`, a = 2,
   extraBonus = 0 (the count is already rewarded by the sum: every extra enchantment adds value).
4. `beta(L) = betaMax * t^p`, `t = clamp((L - start) / (full - start), 0, 1)`, start = 8, full = 30, p = 2 (integer).
5. Weights `w_i = max(1, floor(1024 * 2^((q_i - q_max) * beta / ln 2)))` (= `1024 * exp(beta (q_i - q_max))`,
   computed with `soft_math::exp2`; a `None` candidate weighs 0; all `None` = failure); one `nextInt(sum w)` picks.
6. The above-vanilla roll (4.3) on the picked outcome.

Properties: candidates are i.i.d. vanilla outcomes, so with beta = 0 the uniform pick returns the vanilla
**distribution** exactly (at L <= 8 the extension changes nothing but the number of draws); every vanilla outcome keeps
a non-zero probability at every L (randomness preserved, compatibility rules untouched: candidates are vanilla
outcomes); the bias grows smoothly with L; it is a reweighting, not a guarantee (a single wins whenever it is the
best of the K, or by the softmax lottery).

Identity values (`quality.value.*`, a usefulness judgement, configurable): Protection, Sharpness, Looting,
Efficiency, Unbreaking, Fortune, Power, Infinity 1.0; Feather Falling, Silk Touch 0.9; Fire Aspect 0.8; Flame 0.7;
Fire / Blast / Projectile Protection, Respiration, Aqua Affinity, Smite 0.6; Thorns, Knockback, Punch 0.5; Bane of
Arthropods 0.4. So `Efficiency III` alone scores 0.36, `Efficiency IV` alone 0.64, `Silk Touch` alone 0.9,
`Unbreaking III` or `Fortune III` alone 1.0 (strong singles), `Efficiency IV + Unbreaking III` 1.64.

Tuning, level-30 diamond pickaxe (K = 1 row = vanilla). "Weak single" = one enchantment with q < 0.7 (Eff III / Eff IV
alone); "strong single" = one enchantment with q >= 0.7.

| K | betaMax | Eff III only | Eff IV only | weak singles | singles | strong singles | mean n | mean quality | top outcome |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | - | 3.29 % | 14.61 % | 19.51 % | 31.98 % | 12.47 % | 1.92 | 1.507 | 21.44 % |
| 2 | 1.0 | 1.73 % | 9.19 % | 11.89 % | 21.58 % | 9.70 % | 2.11 | 1.699 | 22.62 % |
| 2 | 2.0 | 0.99 % | 6.30 % | 7.90 % | 15.93 % | 8.03 % | 2.21 | 1.794 | 23.61 % |
| 2 | 4.0 | 0.47 % | 4.43 % | 5.22 % | 12.25 % | 7.03 % | 2.28 | 1.857 | 24.30 % |
| 3 | 1.0 | 1.33 % | 7.49 % | 9.57 % | 17.93 % | 8.36 % | 2.20 | 1.776 | 22.54 % |
| 3 | 1.5 | 0.83 % | 5.18 % | 6.49 % | 13.41 % | 6.91 % | 2.29 | 1.868 | 22.51 % |
| **3** | **2.0** | **0.51 %** | **3.85 %** | **4.68 %** | **10.34 %** | **5.66 %** | **2.36** | **1.932** | **22.40 %** |
| 3 | 3.0 | 0.23 % | 2.33 % | 2.72 % | 6.98 % | 4.26 % | 2.43 | 2.003 | 23.64 % |
| 3 | 4.0 | 0.14 % | 1.61 % | 1.85 % | 5.49 % | 3.63 % | 2.47 | 2.034 | 24.51 % |
| 4 | 2.0 | 0.37 % | 2.81 % | 3.40 % | 7.99 % | 4.59 % | 2.44 | 2.010 | 24.91 % |
| 4 | 4.0 | 0.07 % | 0.70 % | 0.81 % | 2.99 % | 2.18 % | 2.58 | 2.144 | 29.77 % |

**Chosen: K = 3, betaMax = 2.0** (start 8, full 30, p = 2). Eff III only 3.29 % -> 0.51 % (target < ~2 %), every weak
single 19.5 % -> 4.7 %, singles stay possible (10.3 %) and strong singles (5.7 %) now outnumber weak ones (4.7 %; in
vanilla 12.5 % vs 19.5 %); the outcome spread is unchanged (the most frequent outcome 21 % -> 22 %). Bigger K or beta
make singles nearly extinct (K = 4, beta 4: 3 %) and concentrate the outcomes (top 30 %), against "do not simply
guarantee multiple enchantments".

Distributions, vanilla vs biased (defaults), offer levels 5 / 15 / 30:

| item, L | singles (van / ext) | mean n | mean quality | mean power P | worst single only |
|---|---|---|---|---|---|
| diamond pickaxe, 5 | 82.1 / 81.9 % | 1.18 / 1.18 | 0.082 / 0.082 | 0.039 / 0.039 | - |
| diamond pickaxe, 15 | 61.9 / 60.6 % | 1.45 / 1.47 | 0.456 / 0.473 | 0.173 / 0.178 | Eff III 1.99 / 2.02 % (a good result at 15) |
| diamond pickaxe, 30 | 32.0 / 10.3 % | 1.92 / 2.36 | 1.507 / 1.932 | 0.410 / 0.481 | Eff III 3.29 / 0.51 % |
| diamond sword, 5 | 82.1 / 82.0 % | 1.18 / 1.18 | 0.071 / 0.071 | 0.055 / 0.055 | - |
| diamond sword, 15 | 62.0 / 61.3 % | 1.46 / 1.47 | 0.192 / 0.193 | 0.118 / 0.119 | - |
| diamond sword, 30 | 32.2 / 13.5 % | 1.95 / 2.41 | 1.047 / 1.414 | 0.401 / 0.471 | Sharp III 7.14 / 2.50 % |
| diamond chestplate, 5 | 97.1 / 97.1 % | 1.03 / 1.03 | 0.064 / 0.064 | 0.039 / 0.039 | - |
| diamond chestplate, 15 | 62.0 / 61.6 % | 1.38 / 1.38 | 0.249 / 0.251 | 0.144 / 0.145 | - |
| diamond chestplate, 30 | 32.1 / 25.2 % | 1.68 / 1.75 | 0.773 / 0.848 | 0.349 / 0.365 | Prot III 8.86 / 6.51 % |
| bow, 5 | 100 / 100 % | 1.00 / 1.00 | 0.040 / 0.040 | 0.020 / 0.020 | - |
| bow, 15 | 66.0 / 65.7 % | 1.34 / 1.34 | 0.199 / 0.199 | 0.111 / 0.111 | - |
| bow, 30 | 36.1 / 16.9 % | 1.88 / 2.30 | 1.076 / 1.444 | 0.365 / 0.443 | Power III 10.55 / 3.62 % |

Most frequent level-30 outcomes:

| diamond pickaxe | vanilla | ext | | diamond sword | vanilla | ext |
|---|---:|---:|---|---|---:|---:|
| Eff IV + Unb III | 21.4 % | 22.4 % | | Sharp III + Knock II | 6.7 % | 5.0 % |
| Eff IV + Unb III + Fort III | 9.9 % | 21.6 % | | Sharp IV + Knock II | 5.0 % | 5.1 % |
| Eff IV + Silk + Unb III | 7.0 % | 14.5 % | | Sharp III | 7.1 % | 2.5 % |
| Eff IV | 14.6 % | 3.9 % | | Smite IV + Knock II | 5.3 % | 4.1 % |
| Unb III | 8.9 % | 4.1 % | | Bane IV + Knock II | 5.2 % | 3.5 % |
| Eff IV + Fort III | 5.5 % | 5.7 % | | Knock II | 5.5 % | 2.4 % |

Armour is structurally limited in 1.6.4 (one protection type + Thorns on a chestplate, no Unbreaking at the table), so
the same bias only moves Prot III-alone 8.9 % -> 6.5 %; pushing harder (betaMax 6: 3.4 %) mostly concentrates on
`Prot IV + Thorns II` (top share 34 %). Kept global for now; if the playtest wants it, add a per-category multiplier
`bias.beta-scale.<category>` (default 1.0, ENCH-2 can carry the key unused).

A direct level-30 result still beats book-built gear on two counts: it costs 10 levels + 3 lapis instead of book
hunting plus anvil prior work, and it carries no merge debt (books add none, item merges do: 5.4).

### 4.3 Above-vanilla roll (spec 3)

After the pick: eligible = the outcome's entries whose enchantment is in `bonus.eligible` and whose level equals its
vanilla maximum. None eligible: no draw. Otherwise `r = nextInt(10000)`: `r < 10` (`bonus.plus2`) -> +2,
`r < 110` (`+ bonus.plus1`) -> +1, else nothing; on a bonus with several eligible entries one more `nextInt(count)`
picks which (entry order = the outcome's pick order). One bonus per operation; only an existing entry's level rises, so
compatibility is untouched; no level can go below its minimum.

Default eligible list: Protection, Feather Falling, Sharpness, Knockback, Efficiency, Unbreaking, Power, Punch (the
spec's three plus one per item class: with only the spec's three, swords and bows could never qualify, since diamond
swords cannot reach Sharpness V and bows cannot reach Power V at the table). Fortune / Looting are left out (drop
economy), single-level enchantments (Silk Touch, Infinity, Flame, Aqua Affinity) too.

Roll check (n = 1 000 000 eligible rolls): none 98.901 %, +1 1.000 %, +2 0.099 % (configured 98.9 / 1.0 / 0.1).
Per level-30 enchanting operation (n = 200 000):

| item | eligible at max (van gen / ext gen) | +1 | +2 | an exceptional item every |
|---|---|---:|---:|---:|
| diamond pickaxe | 62.7 % / 81.9 % | 0.82 % | 0.081 % | 111 enchants |
| iron pickaxe | 64.0 % / 82.7 % | 0.83 % | 0.082 % | 110 |
| gold pickaxe | 68.7 % / 86.4 % | 0.85 % | 0.079 % | 107 |
| diamond sword | 52.4 % / 63.2 % | 0.64 % | 0.070 % | 141 |
| diamond chestplate | 19.5 % / 29.8 % | 0.29 % | 0.026 % | 318 |
| diamond boots | 61.5 % / 80.0 % | 0.84 % | 0.094 % | 107 |
| bow | 16.9 % / 24.5 % | 0.24 % | 0.025 % | 383 |

(+1 / +2 columns: extension generator.) On a diamond pickaxe the bonus almost always lands on Unbreaking (IV / V);
Efficiency VI / VII needs an iron or gold pickaxe (modified level 41+).

Exceptional rules (spec 3.2 / 6.2 / 8): `is_exceptional` from the actual levels. Books cannot be applied to it (any
book, any enchantment); enchantment merging is refused if either input is exceptional; durability repair (material or
item) and renaming stay allowed.

### 4.4 Power score (spec 4)

`S = sum weight(e) * (level / vanillaMax(e))^2`, `P = S / (S + 2)` (weights 1.0, `power.k` = 2):

| set | S | P | material growth | XP growth | first full bar: diamonds / levels |
|---|---:|---:|---:|---:|---:|
| unenchanted | 0 | 0 | 1.580 | 1.290 | 4.00 / 2.00 |
| Efficiency II | 0.160 | 0.074 | 1.543 | 1.271 | 4.30 / 2.15 |
| Efficiency III (light) | 0.360 | 0.153 | 1.504 | 1.252 | 4.61 / 2.31 |
| Efficiency IV + Unbreaking III (typical level 30) | 1.640 | 0.451 | 1.355 | 1.177 | 5.80 / 2.90 |
| Efficiency V + Unbreaking III + Fortune III (heavy) | 3.000 | 0.600 | 1.280 | 1.140 | 6.40 / 3.20 |
| Prot IV + Feather Falling IV (boots) | 2.000 | 0.500 | 1.330 | 1.165 | 6.00 / 3.00 |
| Sharp V + Knock II + Fire Aspect II + Looting III (god sword) | 4.000 | 0.667 | 1.247 | 1.123 | 6.67 / 3.33 |
| Eff V + Unb IV + Fort III (exceptional +1) | 3.778 | 0.654 | 1.253 | 1.127 | 6.62 / 3.31 |
| Eff V + Unb V + Fort III (exceptional +2) | 4.778 | 0.705 | 1.228 | 1.114 | 6.82 / 3.41 |
| Eff VII + Unb III + Fort III (exceptional +2) | 3.960 | 0.664 | 1.248 | 1.124 | 6.66 / 3.33 |

Above-vanilla levels count more than the maximum ((5/3)^2 = 2.78 for Unbreaking V). Realistic P stays below about
0.72 (a 1.6.4 tool holds at most 3-4 enchantments), so the growth factors never get near their asymptotes 1.08 / 1.04:
the "approaches 1.08" of spec 5.4 is the formula's limit, not a reachable value.

### 4.5 Repair cost (spec 5)

Definitions: D = max durability, r = durability points restored, Q = (RepairDebt + MergeDebt) / 1e6 bars,
`k_mat = M0 * (1 + P)`, `k_xp = X0 * (1 + P)`,
`g_mat = 1.08 + 0.50 (1 - P) + min(MergeCount * 0.04, 0.24)`, `g_xp = 1.04 + 0.25 (1 - P) + min(MergeCount * 0.02, 0.12)`,
spec curve `curve(Q, d, g) = (g^(Q+d) - g^Q) / (g - 1)`.

**Exact quoting (the rounding design).** The curve is the difference of a cumulative price
`F(Q) = k (g^Q - 1) / (g - 1)`: `curve(Q, d, g) * k = F(Q + d) - F(Q)`. The implementation makes F an integer and the
debt an integer:

```
debt delta     delta(r) = ceil(r * 1_000_000 / D)                       micro-bars, integer
price          F(q)     = floor(2^20 * k * (g^(q / 1e6) - 1) / (g - 1)) i64; None if the f64 value >= 2^53
quote          units(q, r) = max(1, ceil((F(q + delta(r)) - F(q)) / 2^20))   for r > 0; 0 for r = 0
after the repair   RepairDebt += delta(r)
```

Theorem (splitting is never cheaper): for any split r = r1 + ... + rn performed in sequence,
`sum units >= units(q, r)` and the debt afterwards is >= the single repair's.
Proof: (i) `delta` is a ceiling, so `delta(r1) + ... + delta(rn) >= delta(r)`; (ii) F is monotone non-decreasing in q
(IEEE `exp2`, `*`, `-`, `/` by positive constants are all monotone, and `floor` is monotone), so the split's endpoints
cover at least `[q, q + delta(r)]` and their F-differences telescope **exactly** (integer arithmetic):
`sum (F(q_i+1) - F(q_i)) = F(q_end) - F(q) >= F(q + delta(r)) - F(q)`; (iii) `ceil(a/s) + ceil(b/s) >= ceil((a+b)/s)` for
integers, and `max(1, .)` per piece only adds. QED. No float equality is involved anywhere, so the property holds
bit-exactly, not "up to epsilon". The script checks it: 100 000 random splits (items, P, merges, debts, 2-6 pieces):
0 violations; every 2-way split on a gold pickaxe (D = 32) for P in {0, 0.3, 0.7}, debts 0..8 bars: 0 violations.

Partial repair from a stack: `max_restorable(units)` = the largest `r <= damage` with `units(q, r) <= units`
(binary search: units is monotone in r); the take consumes `units(q, r)` (possibly fewer than placed) and costs
`xp_units(q, r)` levels. The anvil's material slot holds 64, so a repair needing more is done in several takes, each
priced from the debt the previous one left (the theorem makes that cost at least as much as one big repair would).

Integer safety: F is i64 with at most 2^53 / 2^20 = 2^33 (8.6e9) whole units of cumulative price; beyond it the quote
is `Unaffordable` (no result offered, the panel says so). Per-take costs are compared and stored as i64, levels and
units are clamped to `i32` only when they are paid (an affordable cost is <= the player's `i32` level or <= 64 items).
Not a gameplay cap: at the first Q where a quote becomes unaffordable (4.7) one full bar already costs millions
of diamonds.

### 4.6 Repair tables (diamond pickaxe, D = 1561, M0 = 4 diamonds, X0 = 2 levels)

Cost of the (Q+1)-th full repair (0 -> 1561), debt Q bars before it (merge rows: plus their merge debt).
Diamonds:

| Q | unench. | light Eff III | heavy Eff V Unb III Fort III | exceptional Eff V Unb V Fort III | heavy, 1 merge | heavy, 3 merges | heavy, 6 merges |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 4 | 5 | 7 | 7 | 9 | 18 | 79 |
| 1 | 7 | 7 | 9 | 9 | 12 | 25 | 120 |
| 2 | 10 | 11 | 11 | 11 | 15 | 35 | 183 |
| 3 | 16 | 16 | 14 | 13 | 20 | 49 | 278 |
| 4 | 25 | 24 | 18 | 16 | 26 | 68 | 422 |
| 5 | 40 | 36 | 22 | 20 | 34 | 95 | 641 |
| 6 | 63 | 54 | 29 | 24 | 45 | 133 | 974 |
| 7 | 99 | 81 | 37 | 29 | 59 | 186 | 1480 |
| 8 | 156 | 121 | 47 | 36 | 78 | 260 | 2250 |
| 9 | 246 | 182 | 60 | 44 | 103 | 363 | 3419 |
| 10 | 388 | 273 | 76 | 53 | 136 | 508 | 5197 |
| 11 | 613 | 410 | 97 | 66 | 180 | 712 | 7899 |
| 12 | 969 | 617 | 124 | 80 | 237 | 996 | 12006 |
| 13 | 1530 | 927 | 159 | 99 | 313 | 1394 | 18248 |
| 14 | 2417 | 1394 | 203 | 121 | 412 | 1952 | 27737 |
| 15 | 3819 | 2096 | 260 | 148 | 544 | 2733 | 42160 |
| sum 16 | 10402 | 6254 | 1173 | 776 | 2223 | 9527 | 123093 |

Levels:

| Q | unench. | light | heavy | exceptional | heavy, 1 merge | heavy, 3 merges | heavy, 6 merges |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 2 | 3 | 4 | 4 | 4 | 6 | 13 |
| 1 | 3 | 3 | 4 | 4 | 5 | 7 | 17 |
| 2 | 4 | 4 | 5 | 5 | 5 | 8 | 21 |
| 3 | 5 | 5 | 5 | 5 | 6 | 10 | 26 |
| 4 | 6 | 6 | 6 | 6 | 7 | 12 | 33 |
| 5 | 8 | 8 | 7 | 6 | 8 | 14 | 41 |
| 6 | 10 | 9 | 8 | 7 | 10 | 17 | 52 |
| 7 | 12 | 12 | 9 | 8 | 11 | 20 | 65 |
| 8 | 16 | 14 | 10 | 9 | 13 | 24 | 82 |
| 9 | 20 | 18 | 11 | 9 | 15 | 29 | 103 |
| 10 | 26 | 22 | 12 | 11 | 17 | 35 | 130 |
| 11 | 33 | 28 | 14 | 12 | 19 | 42 | 163 |
| 12 | 43 | 35 | 16 | 13 | 23 | 50 | 206 |
| 13 | 55 | 43 | 18 | 14 | 26 | 60 | 259 |
| 14 | 71 | 54 | 21 | 16 | 30 | 71 | 326 |
| 15 | 92 | 67 | 23 | 18 | 35 | 86 | 411 |
| sum 16 | 406 | 331 | 173 | 147 | 234 | 491 | 1948 |

Crossover (vs unenchanted): the heavy item's repair is cheaper in diamonds from the **4th repair** (Q = 3) on, its
running total from the 5th; in levels from the 6th (Q = 5), total from the 8th. Exceptional: diamonds 4th / 5th,
levels 6th / 7th. Light (Eff III) behaves almost like unenchanted (P = 0.15). One merge moves the diamond crossover to
the 6th repair; three merges to the 14th; six merges never cross (the item stays dearer than an unenchanted one at
every repair). The spec's intent holds: cheap early repairs for plain items, higher entry price but much slower growth
for strong ones, and everything eventually uneconomical (one full bar costs more than a stack of 64 diamonds from the
8th repair of a plain pickaxe, the 11th of the heavy one, the 12th of the exceptional one, the 9th after one merge).

Comparison with vanilla: the heavy pickaxe cannot be fully repaired in vanilla at all (4 diamonds = 53 levels, "Too
Expensive!"); with the extension the first full repair is 7 diamonds + 4 levels. An unenchanted diamond pickaxe costs
3 diamonds to craft and 4 to repair from zero (vanilla: also 4 per bar): repairing plain tools stays pointless, as in
vanilla.

### 4.7 Overflow / limits

| case | kind | a full bar > 2304 units (a full inventory) from Q | > 2^31-1 from Q | unaffordable from Q |
|---|---|---:|---:|---:|
| unenchanted | diamonds | 14 | 44 | 45 |
| unenchanted | levels | 28 | - | 82 |
| heavy | diamonds | 24 | - | 79 |
| heavy | levels | 51 | - | 150 |
| exceptional | diamonds | 29 | - | 94 |
| exceptional | levels | 61 | - | 180 |
| heavy, 6 merges | diamonds | 15 | 47 | 48 |
| heavy, 6 merges | levels | 29 | - | 88 |

("unaffordable" = the cumulative price leaves the exact f64 range, 2^33 units; long before it a single bar costs more
than any player can hold.)

### 4.8 Recommended tweaks (none applied to the defaults; all one config line)

1. Merges are steep: 6 merges make the first full repair 79 diamonds (11x a direct item) because the merge debt (+6
   bars) is priced at the merge-raised growth (1.52). If the playtest finds merging pointless, set `merge.debt=0.5`
   first (6 merges: Q starts at 3), then lower `merge.material-growth-max`.
2. Armour quality bias is weak (4.2): add `bias.beta-scale.armor=2` if wanted.
3. XP repair costs are low next to vanilla (4 levels for a heavy pickaxe's first bar, 23 at the 16th): raise `repair.x0`
   if XP should matter more; the curve shape does not need to change.
4. Exceptional items' slower escalation comes only from their higher P (0.70 vs 0.60); if they should be clearly
   cheaper to keep than heavy ones, give above-vanilla levels extra power weight (`power.above-max-factor`, a factor on
   the squared ratio for levels above the maximum, default 1.0; reserve the key).

---

## 5. Anvil operations

Inputs: left L (target), right R (or empty), name N. Classification (`ench_ext::anvil::classify`), first match wins.
"Vanilla cost" = 1.6.4 `updateResult`'s `repairCost` arithmetic for that operation, without the `>= 40` refusal.
"XP quote" / "material quote" = 4.5 at the target's state. Creative: no levels taken (vanilla), materials taken (vanilla).

| # | Operation | Condition | Result | XP | Materials / inputs used | Debt and NBT updates | Refusals / messages |
|---|---|---|---|---|---|---|---|
| 1 | rename only | R empty, N differs from the hover name (or clears a custom name) | L copied with the new name | `anvil.rename-cost` (default 1 level), flat: never scaled by the item, its enchantments or its history | nothing | none: `RepairCost` (no `+2`, no naming discount), `RustEnch` (debts and counters) untouched | never blocked by repair costs |
| 2 | material repair | R = L's repair material (`isRepairable`), L damaged, `policy.material-repair` | L with damage - r, r = `max_restorable(R.size)` | XP quote(r) | material quote(r) units of R (rest stays in the slot) | `RepairDebt += delta(r)`; `RepairCost` unchanged; enchantments unchanged | L undamaged: no result (vanilla); quote unaffordable: no result + message |
| 3 | item durability repair | R same item id, damageable, R's enchantments add nothing to L (or merging refused), L damaged, `policy.item-durability-repair` | L with damage - r, r = min(L.damage, R's remaining + floor(D * 12 / 100)) (vanilla amounts) | XP quote(r) | R consumed | `RepairDebt += delta(r)`; R's debt is NOT transferred; `MergeCount` unchanged; `RepairCost` unchanged | when merging was refused because of an exceptional input: message "Enchantments cannot be merged with exceptional items: durability repair only" (R's enchantments are lost; the panel shows it before the take) |
| 4 | item enchantment merge | R same item id with enchantments that change L's set by the vanilla rules, neither L nor R exceptional, `policy.item-enchant-merge` | vanilla merged enchantments (upgrade on equal levels capped at the vanilla max, incompatible ones dropped and charged as vanilla); plus durability as #3 if L is damaged | vanilla merge cost (enchantment part + prior work) + XP quote(r) if durability is restored | R consumed | `MergeDebt += merge.debt`, `MergeCount += 1`, `RepairDebt += delta(r)` if durability restored; `RepairCost` as vanilla | exceptional input: falls back to #3 or, if L is undamaged, no result + message "Exceptional items cannot exchange enchantments" |
| 5 | book on item | R enchanted book, L not a book, `policy.book-to-item` | vanilla book application | vanilla cost (book halving rules) | R consumed | `RepairCost` as vanilla; `RustEnch` kept (P changes by itself) | L exceptional: no result + message "Enchanted books cannot be applied to exceptional items" (whatever the book holds) |
| 6 | book + book | L and R enchanted books, `policy.book-to-book` | vanilla combined book | vanilla cost | R consumed | `RepairCost` as vanilla | a stored level above the vanilla max cannot be produced (vanilla caps at the max) |
| 7 | rename combined with 2-6 | N changed as well | as the operation, renamed | the operation's cost plus `anvil.rename-cost` (flat, added once; it is the same charge as row 1). The operation is priced with the name as it was: no vanilla +7 / 5 x size rename surcharge, and no naming discount or `+2` on `RepairCost` caused by the name | as the operation | as the operation | - |
| 8 | anything else | | no result (vanilla) | | | | |

Notes:
- "Too Expensive" refusal removed for 2-7. A result is offered whenever the operation is valid; the take needs
  `xpLevel >= cost` (vanilla `canPickUp`). A rename is never priced by vanilla's `updateResult` in the rework: row 1 is the flat
  `anvil.rename-cost`, and rows 2-7 add the same flat charge.
- Book / merge operations keep vanilla prior work (`RepairCost` += 2 per operation, the naming discount included):
  spec 6.1 "do not remove existing prior-work increases". Material and item durability repairs do not add prior work:
  their history is `RepairDebt`.
- No operation lowers `RepairDebt`, `MergeDebt` or `MergeCount`; the result always starts from a copy of L's tag.
  In an enchantment merge (row 4) R's history is carried over: `RepairDebt`, `MergeDebt` and `MergeCount` of the result are the
  component-wise maximum of L's and R's (before the quote and before the merge is recorded), so a fresh tool on the left never
  launders a worn donor's debt (spec 5.5 / 8; ENCH-FIX-1122 E1). Other rows discard R's `RustEnch` with R.
- Merge detection is "the resulting enchantment map differs from L's": combining two identical-enchantment items for
  durability is #3, never a merge (spec 8: "solely to restore durability must not count").
- Exceptional check on both inputs for 4, on L for 5; computed from the levels at quote time and again at take time.
- The anvil's 12 % wear roll on take (`anvil_used`) is unchanged.

---

## 6. UI (vanilla style)

### 6.1 Anvil quote panel (Rust client, extension on)

The 1.6.4 anvil draws one green / red line, right-aligned, at y = 67 between the input row (bottom y = 63) and the
inventory (top frame y = 83). The extension uses that band for two lines (y = 65 and y = 74, same right alignment,
same three-offset shadow, same colours: 0x80FF20 green, 0xFF6060 red):

```
  [pick]  +  [8 diamonds]  ->  [pick]
                         Diamond x8 - +41 %       <- material line (y 65): units used, durability restored
                     Enchantment Cost: 5          <- vanilla string container.repair.cost (y 74), red if unaffordable
```

- Material line only for repairs (2, 3, 4 with durability): `<material name> x<units> - +<percent> %`; item repair:
  `<item name> - +<percent> %`; red when the quote is unaffordable or the stack is too small to restore anything.
- The cost line is the vanilla one with the real XP cost; "Too Expensive!" is never shown.
- Hovering the result slot appends grey lines to the result's tooltip (vanilla tooltip style):
  `Restores 640 / 1561 durability (41 %)`, `Uses 8 of 9 Diamond (full repair: 12)`, `Costs 5 levels (you have 12)`,
  and for merges `Enchantment merge: future repairs cost more`.
- Refusals (book on exceptional, merge with exceptional): no result, the arrow's red cross (vanilla), and the reason in
  the cost line position in red, e.g. `Books cannot enchant exceptional items`.
- Rename-only: one line, `Enchantment Cost: 1` (the flat `anvil.rename-cost`, whatever the item); the panel shows nothing extra.

> **Hints switch (user 2026-10-23).** Every extra text of 6.1, 6.2 and the server's chat / Notice lines (2.1, 2.3) is a *hint*
> and is **off by default**: client option `enchanting_hints` (Options > Extensions > Gameplay, launcher Extensions page,
> `rust-extensions.txt`) and server key `messages.hints` (`enchanting-rework.properties`). Off, the text is vanilla's: the table
> shows the offer level and the glyphs only (the dark style of an unaffordable option stays: vanilla greys options too), the anvil
> shows only "Enchantment Cost: N" (green / red, never "Too Expensive!"), no quote panel, no refusal text, no extra tooltip line.
> The purple above-vanilla levels (2.2) are not hints and stay.

### 6.2 Enchanting table (Rust client, extension on)

1.8-style slot placement on the 1.6.4 texture: the item slot moves from (25, 47) to (15, 47), the lapis slot is at
(35, 47); both frames are blitted from the existing slot frame of `enchanting_table.png` (and the old frame covered
with the texture's own background), so no new art. The empty lapis slot shows nothing (no ghost icon; the slot
tooltip says "Lapis Lazuli").

```
 Enchant
  (book)        | ᔑᓭ⍑ ↸ᒷ∷ ...                30 |   <- vanilla button: phrase, green offer level (power)
                | ...                        19 |
  [it][lp]      | ...                         8 |
```

- The green number stays the offer level (enchantment power), as in vanilla.
- Hover on an option: `10 levels, 3 Lapis Lazuli` (grey; the missing part red: `3 Lapis Lazuli (you have 1)`).
- An option the player cannot pay (levels below the cost, not lapis enough) is drawn in vanilla's disabled style
  (dark button, grey number) and its click is not sent: the same rule as vanilla's level check, with cost and lapis.
- Tooltip lines of enchanted items: above-maximum levels in light purple (2.2).

### 6.3 Vanilla clients

No UI change is possible: chat lines as in 2.1 / 2.3, the table's number is the cost, the anvil label "Too
Expensive!" may show above 39 while the take works.

---

## 7. Configuration reference (`enchanting-rework.properties`, defaults)

| Key | Default | Meaning |
|---|---|---|
| `table.cost.min` / `table.cost.max` / `table.cost.offer-cap` | 1 / 10 / 30 | 4.1 |
| `table.lapis.1` / `.2` / `.3` | 1 / 2 / 3 | lapis per option position |
| `table.books` | false | true = books accepted at the table again (vanilla) |
| `table.vanilla-clients` | inventory-lapis | `inventory-lapis`, `refuse`, `vanilla` (2.1) |
| `weight.<enchantment>` | vanilla weights (Protection 10 ...) | selection weights of the generator at the extended TABLE only (mobs, villagers keep vanilla) |
| `bias.candidates` | 3 | K (1 = vanilla) |
| `bias.beta-max` / `bias.start-level` / `bias.full-level` / `bias.exponent` | 2.0 / 8 / 30 / 2 | 4.2 |
| `quality.level-exponent` / `quality.extra-bonus` | 2 / 0.0 | 4.2 |
| `quality.value.<enchantment>` | 4.2 list | identity values |
| `bonus.plus1` / `bonus.plus2` | 100 / 10 | per 10 000 eligible operations (1.0 % / 0.1 %) |
| `bonus.eligible` | protection,feather_falling,sharpness,knockback,efficiency,unbreaking,power,punch | 4.3 |
| `power.weight.<enchantment>` / `power.k` | 1.0 / 2.0 | 4.4 |
| `repair.m0.<material>` | 4.0 each: diamond, iron_ingot, gold_ingot, leather, planks, cobblestone | material units per full bar (vanilla's 25 % per unit) |
| `repair.x0` | 2.0 | levels per full bar |
| `repair.material.base-slope` / `.growth-base` / `.growth-slope` | 1.0 / 1.08 / 0.50 | `k = M0 (1 + slope P)`, `g = base + slope (1 - P)` |
| `repair.xp.base-slope` / `.growth-base` / `.growth-slope` | 1.0 / 1.04 / 0.25 | same for XP |
| `merge.debt` | 1.0 | bars of merge debt per merge |
| `merge.material-growth` / `.material-growth-max` | 0.04 / 0.24 | per merge, cap |
| `merge.xp-growth` / `.xp-growth-max` | 0.02 / 0.12 | per merge, cap |
| `policy.book-to-book` / `.book-to-item` / `.material-repair` / `.item-durability-repair` / `.item-enchant-merge` | true each | the separate code paths (spec 8, first version) |
| `anvil.vanilla-chat-quotes` | true | 2.3 |
| `display.lore-marker` | false | 2.2 |

Enchantment names: protection, fire_protection, feather_falling, blast_protection, projectile_protection,
respiration, aqua_affinity, thorns, sharpness, smite, bane_of_arthropods, knockback, fire_aspect, looting, efficiency,
silk_touch, unbreaking, fortune, power, punch, flame, infinity. Validation: probabilities 0..10000 with
`plus1 + plus2 <= 10000`; growth > 1.0 (the curve divides by g - 1); K 1..16; weights >= 0 with every category keeping a
positive total; M0 / X0 > 0.

---

## 8. Implementation slices

Each slice: one branch, `preland.py` green, the off-gate (9) green, a mutation run of the new module afterwards.

| Id | Slice | Size | Agent | Depends | Tests |
|---|---|---|---|---|---|
| ENCH-1 | `ench_ext::config` (struct, defaults, parse / to_text, validation), `server.properties` `enchanting-rework`, `enchanting-rework.properties` load + write-missing, `HostConfig` / `mc_serve` / integrated plumbing, `ExtOptions` row + launcher row (all inert: nothing reads the config yet) | S | Sonnet (Haiku possible) | - | round-trip text -> struct -> text identity; defaults text golden equals `ench_sim.DEFAULTS`; unknown / invalid keys; ext row tests like `announce_achievements` |
| ENCH-2 | `ench_ext::{table, power}` pure fns: `table_cost`, lapis, `table_accepts`, `quality`, `beta`, `generate` (bias), `bonus_roll`, `is_exceptional`, `power_score`, deterministic `exp2` / `ipow` | M | Sonnet | 1 | cross-implementation golden: `ench_sim.py golden` `ench` lines (7 items x 5 levels x 200, seeds fixed) bit-identical; distribution tests (L = 30 pickaxe Eff III only < 2 %, singles 5..20 %, K = 1 equals the vanilla generator draw for draw, beta = 0 law equals vanilla within 3 sigma); bonus odds over 1e6 rolls; cost table 1..30 |
| ENCH-3 | `ench_ext::repair`: `RustEnch` NBT read / write (saturating), price / quote / `max_restorable`, unaffordable | M | Sonnet | 1 | `ench_sim.py golden` `quote` lines identical; split theorem as a property test (random splits, 0 violations) + the exhaustive gold-pickaxe case; monotonicity of F over q; overflow cases of 4.7; NBT survives copy / split / save-load / Packet103 encode-decode |
| ENCH-4 | `MCRS|Ench` channel (`mc-net/ench_channel.rs`: REGISTER, Config, Ack, Notice) + server table: per-player capability, slot 37 for capable clients, property semantics, click order of 2.1, inventory lapis, book refusal, chat lines | L | Opus spec -> Sonnet | 2 | `PlayerMenu` unit tests (lapis / levels consumed only on success, every refusal consumes nothing, books get no offers, slot 37 shift-click and close); channel encode / decode; a mixed-client check (`check_mixed_clients.py` pattern: original 1.6.4 client + Rust client on `mc_serve` with the extension on: both can enchant, the vanilla one pays inventory lapis) |
| ENCH-5 | server anvil: `ench_ext::anvil::{classify, evaluate}` (table 5), `menu.rs` anvil branch calls it when on, result take consumes quoted units, debt / merge updates, refusal notices, vanilla-client force resend + chat quotes, no 40 cap | L | Opus spec -> Sonnet; Opus review | 3 | one unit test per row of table 5 (inputs, result, XP, units, debt deltas, messages); rename-only costs `anvil.rename-cost` and changes nothing but the name (random inputs; supersedes the first version's "equals vanilla", decision in `docs/decisions/pending/anvil-rename-cost.md`); "preview == validation": the client-side call and the server-side call on the same synced state agree for 10 000 random states; merge never on exceptional; durability-only never increments MergeCount; > 39 payable |
| ENCH-6 | Rust client UI: table lapis slot layout + option tooltips + disabled state; anvil quote panel + result tooltip lines; purple tooltip lines; client uses the received Config; lang check of `enchantment.level.6..10` | M | Sonnet | 4, 5 | `screens.py` scenes: table and anvil with the extension on (new goldens) and OFF (the existing vanilla scenes unchanged, pixel-exact); unit tests of the panel strings |
| ENCH-7 | docs (config reference into `docs/extensions/`, NOT_PORTED / PROGRESS entries), export report lines (3), per-world override (optional), playtest checklist; tuning pass after the user's playtest | S | Haiku / Sonnet | 6 | export test: tagged items and above-max levels survive export and load in the original server (existing export checks) |

Order: 1 -> (2, 3 in parallel) -> 4 -> 5 -> 6 -> 7.

## 9. The off-equals-vanilla gate (every slice)

With `enchanting-rework=false` (default) and the client row off:
1. All existing oracle suites involving the table, anvil, menus, trades, mob equipment and loot (`enchant`, `anvil`,
   `table`, `menu`, `trade`, ...) and the container audit (`check_containers.py`, `--server original` too) pass
   unchanged; no golden is re-captured.
2. Unit tests: no `RustEnch` tag is ever written, no `MCRS|Ench` byte is sent (a server with the switch off ignores
   the REGISTER entry), the table menu has 1 slot for every client, the anvil result equals `anvil::update_result`.
3. The existing pixel-exact screen scenes of both screens are unchanged.
4. With the extension ON, nothing outside the table and the anvil changes: mobs' and villagers' enchantments keep the
   vanilla generator and weights (a test pins `add_random_enchantment` to vanilla with the extension on).
