# vox-sync-a (sync audit 1116, slice A)

- Edit answers (VillageEdit, refused ones too) are now a VillageRefresh (kind 19) to the sender and to every registered player whose Ledger UI is of that village and within 48 blocks of the Ledger. VillageInfo (kind 4) is only sent when a Ledger is opened. Consequence: an older client (no kind 19) no longer sees its own edit answer until it reopens the Ledger (no COMPAT bump, as briefed).
- The client knows "a Ledger is open" from the screen stack (`main.rs` sets `vox_ui::set_ledger_open` each frame); a refresh for another village, or after Esc, is dropped.
- `guards_message` now returns an empty Guards for a village without patrols (only `vox_patrols` off still sends none); the tab then shows "No guards" instead of "Loading".
- A PatrolEdit refused (not King / too far) also answers with Guards.
- Trade screen: Offers for a new window or villager clears Happy, Stores and Progress (a same-window resend after a trade keeps them).
- Ask has its own throttle stamp (`vox_ask_at`); Inspect keeps `vox_inspect_at`.
- Offers/Stores sent to a client below the ids ceiling get the same stand-ins as `MC|TrList` (`stand_ins` in `vox_net.rs`; hidden items leave the Stores row / empty the slot).
