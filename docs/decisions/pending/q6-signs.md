## D-pending: Q6 - signs on the Rust client (edit screen, packet 133, text on the board)

**What.** Playtest 3: on a server the Rust client had no sign editing and no sign text. Findings and changes:

1. **Packet 133 (`handleOpenSignEditor`)** is now an `Event::OpenSignEditor` and opens `SignEditScreen` (`crates/client/src/sign_screen.rs`):
   four lines of at most 15 UTF-16 units, characters of `SharedConstants.VALID_CHAT_CHARACTERS` only (not `isValidChatChar`: a
   character above a space that font.txt lacks is refused), Up / Down / Enter / numpad Enter move the row (`row - 1 & 3`), Backspace,
   "Done" (literal, not translated) and Escape (`buttonClicked(done)`), the `> text <` markers six ticks of twelve, `Keyboard.enableRepeatEvents`.
   Removing the screen sends packet 130 (`NetOut::SignUpdate`) and sets `editable` again. The keys are a chain of independent `if`s as in
   vanilla (a key that moves and types acts on the new row).
2. **Which block entity.** As in vanilla the world's own block entity if it has one (`World.getBlockEntity` makes it for a sign block), else
   with action 0 a new `SignBlockEntity` the world does not hold. The server sends 133 at once and the block change at the end of its tick,
   so the second case is the usual one. That sign caches `getBlock()` (once not null) and `getBlockMetadata()` (once read, 0 for air) and the
   world never clears them: a 133 that arrives before the block makes the editor draw the board with metadata 0 for good. Modelled in
   `SignSession::block/meta` and tested. The world's own sign is edited in place (`game/sign.rs::refresh` copies lines and `editable`
   into it each frame and tick, so a 130 meanwhile is refused as in vanilla); `markDirty` on Done calls `updateNeighborComparators`.
3. **Rendering** was already there (`SignRenderer`, scene `blocks1m`); the `> <` markers (`currentRow`) were missing, now
   `render_sign_model(..., current_row)`; the pose is `sign_yaw` (tested). The text on a server was missing because the placed sign
   had no block entity text (no 130 after typing, nothing opened); a sign placed on mc_serve now shows its text (check below).
4. **Server side (packet 130, `handleSignBlockEntityUpdate`)** needed nothing: `oracle_signs` pins it (editor, distance, "!?" filter, cut).

**Alternatives.** Sharing the lines with the world through an `Rc` held by both screen and game (chosen) vs handing the world to the screen:
a screen has only `Ctx`, the world is the game's. A command block's 133 opens a message screen ("not ported", `CommandBlockScreen`).

**Evidence.** Unit tests (23 in `-k sign`: screen state machine, packet 130 bytes, 133 -> event, game-side sessions, pose numbers).
GPU scenes against the original (`screens.py all`): `sign_standing`, `sign_wall`, `sign_edit` (markers on, row 1), `sign_edit_wall`
(markers off, mouse on Done): 0.000 % each, 4/4. New scene key `signgui=<x>:<y>:<z>:<row>:<ticks>:<mouseX>:<mouseY>` (SceneShot.java
`PinnedSign`, `worlds::SceneSign`). Live: `tools/scripts/check_playtest_q6.py` (mc_serve, scripted client places a sign, types
"Hi", Enter, "ok", Escape; the client's world and a second session both have the text; shot shows it on the board). Mutants:
`tests/mutants/q6_signs.py`.

**Open / not ported.** Command block editor (`CommandBlockScreen`); the single-player sandbox without a server never sends 133 (not used).
`net_client::tests::the_end_its_exit_...` (Q2) failed twice under load on GCP, passes alone 4 of 4 and on main: timing flake, not this slice.
