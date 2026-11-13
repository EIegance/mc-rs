# Dupe / loss fixes (agent-dupes, 2026-11-11), follows dupe-audit.md

Fixed in rank order, each commit with its tests in `crates/mc-server/src/dupe_tests.rs`:

1. **Container gone under an open menu (furnace, brewing stand, dispenser/dropper, hopper)**: parity fix, no setting. When the
   block entity is gone the menu's copy of the slots is emptied (`drain_gone`, menu_net.rs, in `with_menu_of` and `refresh_container`).
   Decision: empty slots (`None`) instead of vanilla's size-0 ghost stacks. Vanilla's ghosts are the same stack objects `breakBlock`
   drained, so a click picks up nothing of value either way; the packets of such a click may differ in a size-0 cursor stack (not
   probed: a probe needs two connections ordered break-before-click in one tick, see Open).
2. **Dead or removed horse**: parity fix, no setting. `World::horse_inventory` returns None for a dead / removed horse, the menu drains
   and skips the write-back (it used to panic with "no horse" when the entity was gone).
3. **Chest / hopper minecart through a portal**: vanilla dupe, so behind the new Backports switch `bp_dupe_guards` ("Dupe Fixes",
   Backports > Fixes, default on like every Backports row, needs the master switch, server key `bp-dupe-guards`, same in single player).
   The user may want another default.
4. Panic inside a container click: the stores now run before the panic goes on (catch_unwind + resume_unwind in `with_menu_of`). No setting
   (a crash path, not a game rule).
5. A menu opened over an open stonecutter / easel / disc lathe returns their stacks (cursor stays), no setting (new menus, no vanilla).
6. Double-click collect over an anvil / trader result: skipped under `bp_dupe_guards` (vanilla loses the rest of the stack).

Not done: 7 creative sort overwriting a freshly added stack (client, creative only, low).
No oracle probe (items 1-2 are parity): a probe needs a Java scenario with two connections where the break (connection phase, earlier
connection) and the viewer's click (later connection) share one tick, then a capture and a stage test; the existing `cartgone` stage clicks
long after the close. Open: what vanilla sends for that click (a size-0 ghost cursor stack?) is unchecked; the port gives an empty cursor.
The tests pin the ordering: the viewer's validity check runs in the entity phase, packets after it, so a break and a click in the same
connection phase (`Server::tick_with`) reach the click before the check. Red check: with `drain_gone` a no-op 7 of the 15 tests fail.
No `mc_update::COMPAT` bump: no new id, packet or world format.
