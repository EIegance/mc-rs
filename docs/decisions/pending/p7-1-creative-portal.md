## D-pending: P7-1 creative nether portal "not instant": the Respawn packet waited for the end of the server tick (fixed, vanilla timing); instant dimension travel (user-requested extension, not vanilla, default ON)

**Measurement** (`tools/scripts/measure_p7_portal.py`, 2 runs each, medians, ms after the first step of the walk; same save
`build_world.py p7portal` (lit portal, creative), same options.txt, 854x480, same script: `/tp`, face north, forward 40 ticks, perf-layer build;
original = Mojang's client + its integrated server, `tools/screens/p7/PortalWalk.java`; ours: `MC_PHASE_LOG` rows per frame):

| phase | original | Rust before the fix | Rust now (vanilla screen) | Rust now (instant, default) |
|---|---|---|---|---|
| first portal contact (portalTime > 0) | 1104 | 1050 | 1050 | 1050 |
| client world is the Nether's | 1242 (+138) | 1915 (+865) | 1152 (+102) | 1152 (+102) |
| "Downloading terrain" screen | 1828 ms / 222 frames | 0 (never drawn) | 665 ms / 81 frames | 0 |
| first Nether section drawn | 3382 | 1924 | 1946 | 1900 |
| 50 / 90 / 100 % of the 441 columns | 3938 / 5236 / 5668 | 3415 / 5160 / 5613 | 3464 / 5204 / 5658 | 3406 / 5158 / 5604 |
| 50 / 90 / 100 % of the drawn sections | 4516 / 5965 / 6080 | 2759 / 3995 / - | 2791 / 4010 / 4145 | 2754 / 3948 / 4080 |
| longest frame (contact .. filled) | 92 | 24 | 22 | 22 |

`mc_serve` + Rust client: the same (contact -> Nether 804 ms before, 102 ms now).

**Cause.** The server sends the Respawn packet first in `changeDimension`, then does the long part of the tick (portal search, the Nether's
chunks, light) and the position packet. Vanilla's `LocalConnection.send` (and a socket's writer thread) puts the packet where the client reads it
at once: the client switches worlds ~100 ms after contact and shows the downloading screen while the server works (1.8 s on the JVM, 0.85 s here).
The port wrote every outbox once per tick, so the client got Respawn and position together at the end of the long tick and kept walking through
the portal (0.85 s, 17 client ticks, the swirl growing) before the Nether appeared: that is the "not instant". Fix: `Net::flush_now` after the
Respawn packet in `change_dimension` hands the outbox to the transport (`Net::eager_flush`: the integrated pipe, LAN sockets and `mc_serve`'s
listener install it); no packet content or order changes (log mode has no transport: oracle goldens untouched).
Tests: `oracle_portal::the_respawn_packet_is_flushed_before_the_rest_of_the_dimension_change` (creative golden: one flush, last packet id 9),
`integrated::tests::a_mid_tick_flush_...`; the 12 portal oracles stay identical.

**User-requested extension (user, 2026-10-18 20:10 UTC: "I want that screen gone in my rust version, I want it to feel instant for all dimension
travel").** NOT vanilla. `crates/client/src/instant_travel.rs`: no `DownloadingTerrainScreen` on any dimension change (Nether, End, exit of the End);
the new world is drawn at once (dimension's fog / sky, then chunks as they arrive), open screens still close (`openScreen` semantics), the body does
not tick until the first position packet (the screen's tick was the only one that ran), the integrated server is not paused. Default ON;
`--vanilla-dimension-screen` / `MC_INSTANT_TRAVEL=0` and the launcher checkbox "Instant dimension travel (not vanilla)" give vanilla's screen. The
login's screen is unchanged. Tests: `instant_travel::tests` (the decision functions the game uses), launcher
`instant_dimension_travel_is_on_by_default_and_reaches_the_rust_client`; live: `measure_p7_portal.py` `rust` / `rust-vanilla` rows above (0 vs 81
screen frames). Alternatives: keep the old world drawn until the arrival (needs a second renderer / mesh queue; the dimension's fog colour is shown
for the ~0.8 s instead), hold the Respawn event client-side (needs look-ahead in the packet reader).

**Also seen (not touched):** the first-run tutorial toast reads "Press '%1$s' to open your inventory" (key name not substituted) in the Rust client.
Other long server ticks after a Respawn (`respawn.rs`: the End -> overworld) could use `flush_now` too; the portal and End-portal entries are covered.
