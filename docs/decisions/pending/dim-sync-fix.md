# dim-sync-fix (audit dim-sync-audit-1122, DS1-DS3)

1. DS1 boats: `MOVE_CREDIT_CAP` 15 -> 60 (a server stall of up to 3 s is taken as one backlog; the sustained rate stays 3 moves/tick,
   each move still <= 1 block). `MCRS|Vehicle` is VERSION 2: a trailing `seq u32` (the client's move counter); the server echoes the refused
   move's seq in its correction; the client ignores a correction whose seq is <= the counter at its last snap (those answer moves sent before
   the snap). `mc_update::COMPAT` 47 -> 48 (changed channel payload).
2. DS2 arrival hold: `must_wait` now needs the section the feet are in OR the one under them to be in the column (was: any band section =
   "Deep arrived"). The server never sends an air section without light, so a body in such a section with an absent floor section waits the full
   `MAX_TICKS` (5 s) as a column without any section always did; picked this over a per-column received mask because section presence is the same
   information and needs no new field.
3. DS3 instant travel: with the option on the dimension change no longer closes the player's screens (chat keeps typed text, inventory,
   pause menu); only the death screen closes. The arrival grabs the mouse only when the window is active; unfocused with pause-on-lost-focus
   it opens the game menu. The vanilla path (option off) is unchanged except that the first-position `resume` also respects focus
   (vanilla `setIngameFocus`). Pure decision in `instant_travel::arrival` (tested); the glue in `main.rs::poll_remote` is not unit-testable.
