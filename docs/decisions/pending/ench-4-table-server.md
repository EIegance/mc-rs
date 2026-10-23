## D-pending: ENCH-4 the `MCRS|Ench` channel and the server side of the extended enchanting table

**What.** `mc_net::ench_channel` (REGISTER list, Config, Notice, Ack), `mc_server::ench_net` (handshake, notices, chat), the table
branch of `mc_core::menu` (`PlayerMenu::ench_ext`, `button_click_ext`, lapis slot 37), `open_enchant_table` choosing the layout per
player. All of it is unreachable with `enchanting-rework=false` (no `EnchExt` on the menu, no `MCRS|Ench` byte, `size` 9, 37 slots).

**Wire format (the design's 1.3 table was ambiguous about the header, this fixes it).** Every message is `[VERSION][kind][body]`:
Config `[1][0][u16 len][text]`, Notice `[1][1][u8 code][u16 len][text]`, Ack `[1][2]` (the VERSION byte is the acknowledged Config
version). Receivers refuse > 16 KB; an unknown VERSION in a Config makes the client ignore it (and not ack = vanilla-like).
Notice codes live in `mc_core::ench_ext::notice` (other 0, lapis 1, levels 2, book 3 for ENCH-5).

**Capability.** `ench_registered` (REGISTER listed the channel and the Config went out, once) then `ench_capable` (a version-1 Ack
after that). A message from a player that was never sent the Config is ignored. The window layout is decided per window from
`ench_capable` at the moment `open_enchant_table` runs; a player that acks while a table is open keeps the layout it was opened with.

**Layouts.** Capable: Packet100 `size` 2, menu `[0] item, [1..=36] inventory, [37] lapis` (a separate `PlayerMenu::lapis` field, so
every vanilla index and the `moveItem(1, 37, true)` range stay; `allowed(37)` = lapis, damage 4 only); properties = the offer
levels. Vanilla client (`table.vanilla-clients=inventory-lapis`): size 9, 37 slots, properties = `table_cost(L)`, one chat line on
opening, lapis taken from `inv.items[0..36]` in index order. `refuse`: no window, one chat line. `vanilla`: no ext state at all.

**Click** (`button_click_ext`), design 2.1 order, nothing consumed before step 5: offer > 0 and `table_accepts` -> levels
(`table_cost`) -> lapis (a Notice/chat line on either refusal: "Not enough lapis lazuli: this option needs 3." and the same for levels,
my addition) -> `generate` then `bonus_roll` with the menu's Random (a book, only with `table.books`, then picks one entry as vanilla)
-> take levels (`AddLevels`, not creative) and lapis (not creative) -> apply -> vanilla `enchant_dirty`. Because an enchanted item is no
longer enchantable, `enchant_dirty` finds no offers and draws nothing after a success (the same as vanilla); a refusal draws nothing at all.
Books: `enchant_dirty` filters through `table_accepts` -> costs `[0,0,0]`, no seed draw, no event.

**Choices.** Shift-click of lapis from the inventory goes only to slot 37 (if it is full nothing moves; it is not put into the item slot);
close drops the item, then the lapis. Lapis-slot changes do not draw a new seed (only the item slot does, as in vanilla). The Rust
client registers both channels in ONE `REGISTER` and stores/logs the Config but acknowledges only when `Remote::ench_ack` is set: its
table screen has no lapis slot or cost logic before ENCH-6, so until then it behaves as a vanilla client at an extended table (inventory
lapis, level cost as the green number), which stays fully playable. ENCH-6 sets `ench_ack = true`.

**Evidence.** `ench_channel` unit tests (round trips, malformed, limits); `mc-core/tests/ench_menu.rs` (levels/lapis only on success,
every refusal leaves items, lapis, offers, seed and the Random's next draw untouched, creative, vanilla inventory lapis order, books,
slot 37 place/shift-click/close, off = vanilla menu); `mc-server/tests/ench_table_net.rs` (real packet path: handshake, off sends no
extension byte, capable/vanilla windows, Notice vs chat, the three policies, books); `tools/scripts/check_ench_mixed.py` (original +
Rust client on one `mc_serve` with the extension on).
