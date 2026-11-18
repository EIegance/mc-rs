# chat-history-keys (2026-11-18)

Bug: with `command_suggestions` on, Up / Down on a '/' line always belonged to the popup, so the sent history could not be walked.

Rule (modern vanilla `ChatScreen.moveInHistory` + `setAllowSuggestions(false)`):
- Up / Down recalling a sent line (or returning to the unsent draft) hides the popup for that line (`Popup::history_recalled`); Up / Down keep walking the history.
- The popup comes back when the line text changes (any typed char, backspace, paste) or Tab is pressed (`Popup::allow`).
- The popup only takes Up / Down while it is visible; an empty / non-command line never has one, so Up is history.
- Escape: closes the popup if visible, else the screen (unchanged). Tab unchanged.
- `command_suggestions` off: nothing changes (the hold is only consulted behind `popup_line`).

Decision: a cursor move without a text change does not re-allow the popup (modern's onEdited fires on value changes only).
Tests: Popup-level (the screen needs a Ctx, which tests cannot build): recall chain, typing re-allows, Tab re-allows.
