# Backports interplay audit: fixes (2026-11-11)

Fixes for `backports-interplay-audit.md`, one commit each, each with a test.

1. Powered observer removed or pushed (finding 1): `REMOVED_CALLBACK_MAP` gets 203; `run_removed_callbacks` tells the output side
   (`observer_update_back`) when a powered observer is replaced by another block (break, piston's moving block). Tests in `bp13_tests.rs`.
2. Switch off keeps placed blocks (finding 2). Decision: **a placed block keeps working with its switch off; the switch gates only placing**.
   - Floor / ceiling buttons (metadata 0, 5, 6, 7, which 1.6.4 never makes): survival, signal (pressed ceiling button powers the block above),
     neighbour updates to the block it sits on, collision box, ray shape and the client's mesh no longer read `bp_floor_buttons`. Wall buttons
     (1-4) keep the exact 1.6.4 code with the switch off.
   - Levers / buttons on a fence, wall, nether fence or standing sign: `floor_mount_ok` (survival) accepts a post top whatever `bp_post_mounts`
     says; the new `floor_mount_place_ok` (used by `mining.rs` placement only) keeps the switch.
   - Placing a floor / ceiling button or a lever on a post with the switch off is refused as in 1.6.4.
   - Wither rose: the block stays (it never popped), but with `bp_wither_rose` off it no longer gives the Wither effect, no longer blocks paths and
     no kill drops one. It just stops doing the modern thing, like a decorative flower.
3. Mobs avoid wither roses (finding 3): with `bp_wither_rose` on, `blocking_type_raw` answers -3 for a cell holding 204 (blocked, and no stepping up
   onto it, which a 0 would allow). Modern's `WalkNodeEvaluator` was not in `reference/modern/`, so this is "avoid like a fence", not a damage-cost path.
   Open: a live toggle of the switch can leave a stored path memo entry until a block in its sections changes (stamps), harmless.
4. Two adjacent sponges (finding 4): a sponge that hears of a removal while another is busy is queued (`sponge_pending`) and absorbs after it.
5. Shared load switches (finding 5): the client's `MCRS|Ext` handler only raises `KEEP_ON_LOAD`, never lowers it. The integrated server's
   `set_process_flags` is still overwritten by the client's announced subset (not touched, no symptom known). No test (private handler, global static).
