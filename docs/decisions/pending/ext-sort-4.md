## D-pending: EXT-SORT-4 - the sorter against the ORIGINAL 1.6.4 server and `mc_serve` (live check), and one executor fix

**What.** `tools/scripts/check_sorting.py [--server rust|original] [--latency MS] [--speed fast|normal|slow] [--only ...] [--out DIR] [--compare A B]`
(built on `check_multiplayer_net`'s Run/spawn and `check_containers`' click helper; unit tests `test_check_sorting.py`). New world `mp_sort`
(`tools/screens/build_world.py`: `mp_containers` + a hopper tower). Client script steps `sort:container|player[:shift|ctrl]`, `sort:deposit[:ctrl]`
(the key's action with no mouse; `Screen::script_sort` -> `Container::container_script_sort`) and `untilsort`; the executor logs the plan's target
(`[sort] target wN: slot=id*count@damage ...`, `-` = empty) at every plan, including the creative path.

**Scenarios** (a fresh server per scenario; 33 stacks given by `give`, scrambled with plain clicks): chest, double chest, ender chest, chest minecart,
dispenser, hopper, the survival inventory screen, the creative inventory tab (slot packets 107), and `tower`. Container actions, in this order, each
through the real key path with `hold:`/`key:` (R, Ctrl+R, R again after a scramble, Shift+R, `sort:player`, `sort:player:shift`, V, Ctrl+V, Ctrl+R, R).
After each action: the client's dump, a `resync` click (the server sends its whole window and cursor), the server's dump. Checks per action: the server's
window equals the printed target; client window == server window; server cursor empty; the multiset (item, damage) of player + container equals the
items given (no loss, no duplication); no refusal besides the resyncs; no re-plan, drain or give-up; the sorter reports its layout reached.
At the end a second session reads the container (and its inventory) fresh from the server. `tower`: a chest that is full, a hopper under it that
PULLS (dirt only, 3 at most) and one above that PUSHES (6 dirt, only when a cell is free, which a sort's merge makes), at Slow speed: foreign changes,
drain, resync, re-plans, give-up with cursor rescue; afterwards the five containers + the player are read and counted (900 items, exact) and one more
R must reach its target. `--latency MS` = round trip through `latency_proxy.py` (MS/2 each way). `mc_serve` runs `--no-monsters` (a slime killed the
player that stood for a minute; the original is configured `spawn-monsters=false`).

**Result.** See the report: both servers pass at 0 / 50 / 150 / 300 ms; transcripts of the two servers compare identical (the tower aside, its hopper
timing differs by design).

**Bug found and fixed (regression test `a_refusal_against_a_hoppers_change_announced_after_the_refusal_is_not_an_unexplained_one`).** The original server
runs a player's window listeners BEFORE the tile entities (`World.updateEntities`), so a hopper's change is made, a click against the old contents is
refused in the network tick (106 + 104 first) and the hopper's 103 is sent only in the next tick. The executor read "refused, no 103 before it" as a
prediction error and switched the connection to Slow for good. Now an unexplained refusal still sets Slow at once, but a 103 for a slot of the same
window within 5 ticks (`SUSPECT_TICKS`) takes it back (`Sorter::suspect`, `explain_refusal`). The fake server got `foreign_set_late` (the listener's
103 carries the slot's contents at send time) and `refused_clicks`.

**Alternatives.** Deciding Slow only after the window of ticks: rejected (the re-plan of a real prediction error would go out at the old speed). Comparing
the 104 with the prediction: rejected (a prediction error and a foreign change both differ).

**Not covered / suggestions.** Tool rules and enchanted tools on the original server (`/enchant`, slice 5 hook); shift/ctrl by mouse and the sort buttons;
the VM only runs the tests (the clients need a window), the AWS VM was at 100 % disk when this was run.
