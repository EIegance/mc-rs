## D-pending: Bed chat history (`bed_chat_history`, QoL, not vanilla)

**Bug (user, 2026-10-30).** A line sent from the chat in bed could not be brought back with Up.

**Vanilla check.** `reference/src/client/.../screen/game/SleepingChatScreen.java`, `keyPressed`, Enter branch: it calls
`sendChat(trimmed)` and clears the field, but never `addRecentMessage`. The normal `ChatScreen` does add it. So 1.6.4
forgets bed lines. Up/Down already work in the bed chat (the screen hands every other key to `ChatScreen.keyPressed`).

**What.** `bed_chat_history` (Quality of Life page, default ON, live). With it on, Enter in the bed chat adds the line to the
sent history (`ChatGui::add_recent`, same dedupe as the normal chat) and moves the history cursor past it, so the first Up
returns the bed line. Off is vanilla: the line is sent and forgotten.

**Why a setting.** Vanilla forgets them, so the fix is a change from vanilla; the switch keeps vanilla reachable (CLAUDE.md rule 3).

**Where.** `chat.rs` (`ChatScreen::send_line_and_clear`, `remember_bed_line`), `ext_options.rs` (`bed_chat_history()`),
`mc-settings` registry row. Client only: no packet, block, item or world format change, so no `COMPAT` bump.

**Evidence.** Unit test `chat::tests::a_line_sent_from_bed_is_the_top_of_the_sent_history`. The sample file and the
`ext_options` resolve test list the key.

**Not done.** No live bed test (needs a sleeping player in a world). The Enter path is the only change; Up/Down are unchanged.
