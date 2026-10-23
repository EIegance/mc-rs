## D-pending: ENCH-6, the Rust client of the enchanting rework (table, anvil panel, purple levels)

**What.** The Rust client acknowledges the server's `MCRS|Ench` Config (`Remote::ench_ack` now defaults to true), keeps it
(`SandboxPlayer::ench_cfg`) and from then on plays the rework: the table window of an ext-capable client has two container slots
(item at (15, 47), lapis at (35, 47), menu slot 37; the old slot frame is covered with the texture's own plain background and the two
frames blitted from the same frame: no new art); an option is drawn disabled (vanilla's dark style) and its click is not sent when the
player lacks the levels it costs (`table_cost`) or its lapis (`lapis_cost`, the slot-37 stack): `ench_ext::table::option_check`, the same
two numbers the server checks; hover text `5 levels, 2 Lapis Lazuli` (the missing part red with "(you have N)"). The anvil panel is
`ench_ext::anvil::update` on the synced slots with the server's Config (no client math): repairs show `Repair material: N Diamonds` /
`XP cost: N levels, +P %` in the two lines of the band (y 65 / 74), a refusal is the server's text wrapped in red, rename-only and the
book operations keep the vanilla one-line cost (real cost, never "Too Expensive!"), an item alone shows the full-repair preview
(`anvil::full_repair`, new, same quote functions). The result's tooltip adds `Restores / Uses (full repair: N) / Costs N levels (you have M)`.
Above-vanilla enchantment lines are `§d`; levels past the lang file's X are roman numerals.

**Inert when off.** Nothing runs without a Config: `ench_cfg` is None, `item_render::rework_tooltips()` is false (a thread-local set by the
Config event and cleared with the connection), the menus get no `ench_ext`. Vanilla scenes `ench_gui_0` / `ench_gui_15`: 0.000 % mismatch.

**Lang check.** The 1.6.4 jar's `en_US.lang` has `enchantment.level.1` .. `.10` (I .. X), so a vanilla client prints VI..X correctly;
11 and up print the raw key in a vanilla client (grey, no way to avoid it), roman numerals in the Rust client with the rework on.

**Found on the way (client bug, not an extension).** `net_client::entities::stack_of` dropped the name of an item tag ("tag") when
reading a stack from the wire; `NbtCompound.equals` compares names, so the client's own copy of a tagged item never matched what it
worked out itself (the rework's anvil result with its `RustEnch` tag: the client predicted "cannot take", the server refused the click).
Fixed: the compound keeps the wire name (as the server's `same()` already assumes).

**Alternatives.** Panel strings from the design 6.1 mock-up ("Diamond x8 - +41 %") vs the spec 7 example ("Repair material: 8
Diamonds / XP cost: 5 levels"): the spec's words, the design's layout and colours, the percentage on the XP line (the band is 160 px
wide). A third panel line for a partial repair: no room in the band; the tooltip carries "(full repair: N)". The mismatch log
(client quote vs window property 0) fires only when the difference lasts 90 frames (the property is in flight after every click).

**Evidence.** Unit tests (panel strings == `update`'s numbers, refusal wrap, preview, no "Too Expensive!" at 40+, option check and
disabled click, lapis layout / hit tests / shift-click, purple + roman, wire tag name); Rust-only scenes `ench_rework_table`,
`ench_rework_poor`, `anvil_rework_{repair,purple,preview,refused}`; live: `check_containers.py --server rust --ench --only enchantx,anvilx`
(Rust client on `mc_serve` with the rework: lapis in slot 37 paid exactly `table_cost` levels and 1 lapis; a 700-damage pickaxe repaired
for 1 level and 2 diamonds at 50 levels, no refused click, no quote mismatch). Not live-checked: a quote of 40+ levels (needs an item tag
that `give` cannot make; covered by the unit test and ENCH-5's server tests).
