# Bug 2026-10-28 (v0.6.21): a pack's biome weights/size did nothing in an existing world

Cause: `Host::open` left an existing world WITHOUT a `worldgen/` folder vanilla (WG-A4 rule + st-3 decision 1: "the pack waits"), and the Server Manager
only offers "Upgrade to deep & tall world" to create the folder, so World Generation on + imported pack changed nothing (only a console note).

Fix (decision, replaces st-3 decision 1 for existing worlds): at the start of a world (dedicated server AND single-player) whose active packs carry a
world gen part and which has no `worldgen/` folder, the host runs `worldgen_upgrade::enable_worldgen` (WG-QUICK: verified backup zip next to the world,
version 0 = the world's own vanilla config, vanilla height 0..256, no deep & tall upgrade), then takes the pack over as before (frontier snapshot =
blending at the old border). A world that cannot take it (superflat, custom type) stays vanilla, the reason is logged.
- The World Generation setting ALONE still leaves an old world as it is (unchanged WG-A4 rule); a pack's world gen part is the trigger.
- A restart is needed (the pack is read at the start); the Server Manager's Content tab and the Edit World screen say so and mention the backup.
- Studio Apply on a world without the folder stores the pack; its message says the world gen is taken over at the next open.
Test: crates/mc-server/tests/content_existing_world.rs
