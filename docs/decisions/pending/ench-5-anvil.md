## D-pending: ENCH-5 the anvil of the enchanting rework (`ench_ext::anvil`, menu branch, vanilla-client handling)

**What.** `mc_core::ench_ext::anvil`: `classify` (the operation of design table 5 from left, right, name, creative) and `evaluate` (result
stack, levels, material units, debt deltas, message, chat quote), `update` = both. `PlayerMenu::anvil_update_result_ext` calls it when the
window has `ench_ext` (set in `open_anvil` iff the server switch is on); the take (`anvil_result_removed`) is unchanged: it pays
`repair_cost` and removes `min_repair_item_count` units (0 = the whole right stack). Off = no `ench_ext` on the menu = vanilla code path,
byte for byte (test: 2000 random states, result and cost equal `anvil::update_result`, no extension event).

**Vanilla arithmetic reused, not copied.** `anvil::update_result` is now a wrapper of `update_result_cap(.., cap)`; `cap == false` drops
only the `>= 40 && !creative` refusal. Rename-only, books (rows 5, 6) and the enchantment/prior-work part of a merge (row 4) call it, so
the prior-work (`RepairCost`) rules stay vanilla. Row 4 prices vanilla on the left item with damage 0 (so vanilla's own durability term is
absent) and adds the XP quote of the durability actually restored. Merge detection (`merged_enchantments`, a copy of the merge loop) is
tested against vanilla's result enchantments (2000 random pairs, creative included).

**Choices the design left open.**
- All quotes (XP, material) use the target's state and power BEFORE the operation (a merge's own debt applies afterwards).
- Row 4 with an exceptional input and nothing to repair is `Refused(MergeExceptional)` (no result + notice); with damage it is row 3 with
  the note (the donor's enchantments are lost, R is consumed). Policy `item-enchant-merge=false` silently falls to row 3.
- Book + book (row 6) is always vanilla, also for an exceptional book (the table has no restriction there; only items are exceptional).
- A result above 32 767 levels (window property is a `short`) is not offered and says so; no other cap.
- Property 0 is sent after every recomputation to every client (vanilla's server sends it only at open). A client that did not ack the
  Config (vanilla, or the Rust client until ENCH-6 sets `ench_ack`) also gets slot 2 re-sent unchanged (it recomputed a vanilla result on
  every input change) and the chat quote (`Anvil: 7 x Diamond -> +100 % durability, 4 levels`, plus "(your client shows "Too Expensive!",
  the repair still works)" from 40 levels); chat: only when the line changed, at most one per second per player.
- A refusal/note is told once until it changes (`AnvilState.last_notice`); to a capable client as a `Notice`, otherwise as chat.
- `can_pick_up` of the extended anvil recomputes the pure function and refuses a result slot that is not what the inputs give
  (the "again at take time" of design 5); a forged slot (test) is never taken.

**Alternatives.** A second `evaluate` for the client (rejected: one function is the point); recomputing the vanilla amounts for item
repair from vanilla's loop (the closed form `min(damage, R remaining + 12 % D)` is what the loop yields, written once in `item_repair_amount`).

**Evidence.** `ench_ext/anvil/tests.rs` (one test per row + cross-cutting), `mc-core/tests/ench_anvil.rs` (take consumes the quote, no levels
no take, forged slot, rename-only vs vanilla, > 39 payable, notices once, off = vanilla, preview == validation 10 000 states),
`mc-server/tests/ench_anvil_net.rs` (capable and vanilla packet paths), `check_containers.py --ench` (scripted client at the extended anvil).
