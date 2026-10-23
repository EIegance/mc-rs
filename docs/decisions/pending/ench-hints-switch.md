## D-pending: enchanting rework texts are vanilla unless "hints" are on (client `enchanting_hints`, server `messages.hints`)

**What.** User feedback 2026-10-23: the rework's extra text (anvil material / XP quote, "+X %", cost and lapis lines on the table,
repair-debt style item info, refusal texts, "Too Expensive!") is noise; the GUI already tells it. Everything extra is now a *hint* and
off by default; the purple above-vanilla level colour (spec 3.2) is the level's colour, not a hint, and stays.

- Client option `enchanting_hints` (`ExtOptions`, key in `rust-extensions.txt`, default off, `When::Now`; Options > Extensions >
  Gameplay row "Enchanting Hints"; launcher Extensions page toggle; env `MC_ENCHANTING_HINTS` for scenes). Read per frame through
  `ext_options::enchanting_hints()`. Off: table = offer level + glyphs, hover text of options and of the empty lapis slot hidden
  (the lapis slot and the dark style / ignored click of an unaffordable option stay: vanilla greys options too); anvil =
  `Panel::without_hints`: only vanilla's "Enchantment Cost: N" with the real cost, green when payable / red when not, for a
  result; never "Too Expensive!"; no quote, no preview of the item alone, no refusal text, no result tooltip lines. Items had no
  extra tooltip lines in the client (the lore marker has no effect), so nothing to hide there. On: ENCH-6 unchanged.
- Server key `messages.hints=false` (`EnchConfig.messages_hints`, in the defaults golden, `test_ench_sim.defaults_text`, config
  reference, playtest list). `ench_chat` and `ench_notice` (the only two senders) return unless it is on: vanilla clients' chat
  quotes, the table's lapis explanation, the `table.vanilla-clients=refuse` line and the Notice / chat refusals. Window property
  0 and the result-slot resend are functional and stay.

**Alternatives.** Hide only the quote panel but keep refusals: rejected, the user listed the refusals. Keep the `refuse` policy's
line always (the table would otherwise not open silently): rejected for consistency, the operator can turn `messages.hints` on;
noted in the config reference. A client flag instead of `ExtOptions`: no, it must show in the Extensions screens and launcher like
the other rows.

**Evidence.** Unit tests: `without_hints_the_panel_is_the_vanilla_line`, `enchanting_hints_are_off_by_default`, the ext rows /
launcher sample-file tests (key pinned in `rust-extensions-sample.txt`), server tests `with_messages_off_the_anvil_says_nothing` /
`with_messages_off_the_table_says_nothing` (rust and vanilla client, silent; cost property still sent) and the existing chat /
notice tests now run with `messages.hints=true`. Scenes (Rust-only) `ench_rework_*` / `anvil_rework_*` = hints off (default),
`*_hints` = on; pictures in `.gib/ench/`.
