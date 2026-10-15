## D-pending: One list of client packet ids for the socket layer and the handler dispatch

**What.** `netio.rs`'s `is_queued` was a hand-written `matches!` list of the play-state ids passed to `queue_incoming`; every other id was dropped with "handling it is not ported". Packet 202 (`PlayerAbilities`, `handlePlayerAbilities`) is handled by the dispatch in `handler.rs` but was missing from the list, so a live creative player's flying was lost. Now:
- `handler::HANDLED_IDS` (`pub const`, module level) lists the 24 ids the dispatch handles: 0, 3, 7, 10-16, 18, 19, 27, 101, 102, 106, 107, 108, 130, 202, 203, 204, 205, 250.
- `netio::is_queued` is `HANDLED_IDS.contains(&id)`. 255 (connection closing) stays a socket-layer case.

**Why.** Two lists drifted (D199 patched 27 / 107 the same way). One list cannot drift from the dispatch arms unless an arm is added without the constant.

**Guard.** `socket_forward::every_dispatch_arm_is_passed_to_the_tick` reads the arms of `handle_incoming` from `handler.rs` (lines indented exactly 12 spaces, up to `other => panic!`) and asserts they equal `HANDLED_IDS`; it also checks `is_queued` for all ids 0..=254.

**Vanilla check.** `reference/src/client/.../ServerPlayNetworkHandler.java:806`: `handlePlayerAbilities` sets `abilities.flying = packet.isFlying() && abilities.canFly`. The Rust arm does the same, so 202 is handled, not ignored. Only 202 changes behaviour: the other ids already had arms and were already queued (their vanilla checks are unchanged here).

**Alternatives.** A `fn handles(id)` with a `match` (same drift, one more place); a macro generating both the arms and the list (cleaner, but harder to read). The source-scan test is textual; it is only a guard for the drift direction the bug came from.

**Evidence.** Mutation: removing 202 from `HANDLED_IDS` fails `every_dispatch_arm_is_passed_to_the_tick` and `player_abilities_flying_reaches_the_handler`. Restored: `socket_forward` 3 passed. Regression: `testpar --profile release -p mc-server -p mc-core --no-doc`: 418 passed, 0 failed. Clippy `-D warnings` on mc-server all targets: clean.

