# Backports interplay audit: fixes (2026-11-11)

Fixes for `backports-interplay-audit.md`, one commit each, each with a test.

1. Powered observer removed or pushed (finding 1): `REMOVED_CALLBACK_MAP` gets 203; `run_removed_callbacks` tells the output side
   (`observer_update_back`) when a powered observer is replaced by another block (break, piston's moving block). Tests in `bp13_tests.rs`.
2. Switch off keeps placed blocks (finding 2). Decision: **a placed block keeps working with its switch off; the switch gates only placing**.
   The first try (ungated metadata 0/5/6/7) broke the oracle piston fuzz, which puts such buttons in without the backport: 1.6.4 must stay exact
   in a world that never had one. So: `World::bp_mounts_used` is set when a floor / ceiling button, or a lever / button on a post, is placed
   (switch on), saved as `mounts: true` in `<world>/mcrs/backports.json` (`Stamp::record_mounts`, written with the stamp at save) and loaded when
   the host opens. `floor_buttons_kept()` / `floor_mount_ok` read `switch || bp_mounts_used`; placing (`floor_mount_place_ok`, mining.rs) reads
   only the switch. A world with the flag keeps those blocks standing, powering and shaped with the switches off; one without is 1.6.4's.
   Client mesh: not changed (it has no stamp), so with the switch off a placed floor button is drawn with the wall shape (cosmetic only).
   Wither rose: the block stays (it never popped), but with `bp_wither_rose` off it gives no Wither effect, is not avoided by paths and no kill
   drops one. It just stops doing the modern thing.
3. Mobs avoid wither roses (finding 3): with `bp_wither_rose` on, `blocking_type_raw` answers -3 for a cell holding 204 (blocked, and no stepping up
   onto it, which a 0 would allow). Modern's `WalkNodeEvaluator` was not in `reference/modern/`, so this is "avoid like a fence", not a damage-cost path.
   Open: a live toggle of the switch can leave a stored path memo entry until a block in its sections changes (stamps), harmless.
4. Two adjacent sponges (finding 4): a sponge that hears of a removal while another is busy is queued (`sponge_pending`) and absorbs after it.
5. Shared load switches (finding 5): the client's `MCRS|Ext` handler only raises `KEEP_ON_LOAD`, never lowers it. The integrated server's
   `set_process_flags` is still overwritten by the client's announced subset (not touched, no symptom known). No test (private handler, global static).
