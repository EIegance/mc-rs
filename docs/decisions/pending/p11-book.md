## D-pending: P11 book and quill - the client screen (BookEditScreen); the server side was already vanilla

**What.** Right-click with a book and quill (386) or a written book (387) opens `BookEditScreen` in the Rust client
(`crates/client/src/book_screen.rs`): page arrows, typing (valid chat chars, Enter, Backspace, Ctrl+V whole-or-nothing), the
256-character and 118-pixel page limits, at most 50 pages, the title page (Sign / Sign and Close / Cancel, title of at most 16),
Done / Sign send `MC|BEdit` / `MC|BSign` (the held stack through `Packet.writeItem`) only when something was typed (`dirty`);
Escape sends nothing. The written book is a read-only view ("Page n of m"). The use hook is the in-air branch of
`Game::remote_use_item` (after the use packet, `Item.startUsing` -> `openEditBookScreen`) and `use_held_item` for the sandbox;
`Game::take_book_request` makes `open_container_screen` (main.rs) open the book instead of a container.

**Server (verified, not changed).** `menu_net.rs::book_payload` equals `ServerPlayNetworkHandler.handleCustomPayload`
(`MC|BEdit` / `MC|BSign`: `BookAndQuillItem.isValid` / `WrittenBookItem.isValid`, the held stack checks, author = the player's
name, an empty hand = NPE swallowed). `oracle_book` (ScenarioBook: valid edit/sign, 257-char page, no pages, int pages, wrong
item, 17-char title, no author/title, wrong ids, empty hand, written book held) is identical on GCP.

**Vanilla quirks kept (unit-tested).** A click on "Sign" with a title already typed (after Cancel) also hits "Sign and Close",
which the click made visible under the cursor in the same button loop, so it signs at once. Enter on the title page signs
with a title of spaces (`isEmpty` not `trim`), sending an empty title. A tag whose `pages` is empty counts one page that the
list does not have (typing is dropped, `dirty` stays false). Ctrl+V pastes the clipboard unfiltered (a `§` too), refused whole
when it does not fit. `finalizeBook` drops trailing empty pages but keeps the first.

**Font.** `TextRenderer.split_and_draw` no longer refuses text with `§` codes (it wraps with `split`, which carries the codes);
`split_and_get_height` is new. Text without `§` still takes the old path.

**Not ported.** Right-to-left languages (`isBidirectional()`: a plain "_" cursor); a page that is not a string (a
ClassCastException in vanilla, a panic here). In the single-player sandbox (no server) the signed stack stays only in the hand.
No GPU scene was captured (PC busy): add `book_edit` (cursor black and grey phase, a page with text, page 2 of 3) and
`book_sign` (title page), `book_read` (written book) to the scene list.

**Alternatives.** Drawing the arrows as `gui::Button`s (rejected: `BookButton` has its own texture and the click order of the
list matters for the Sign / Sign and Close quirk, so the screen owns the button list). **Evidence.** 26 unit tests of the state
machine, `oracle_book` identical; mutants in `tests/mutants/p11_book.py`.
