# desync-audit: client prediction vs server rules (read-only, 2026-11-11)

Scope: client prediction / net handlers (`crates/client/src/net_client`, `game/remote.rs`, `player.rs`), server handlers (`mc-server`
handler / interact / menu_net / chunk_map / proto2_net / vehicle_net), shared rules in mc-core. No cargo. Not redone: entity interpolation
and precision (MOB-WALL-SNAP, in progress) and the hopper shape fix (in progress).

## Findings, ranked

1. **Modern boats: a burst of driver moves desyncs the boat for good; it only snaps back at 6 blocks or on dismount.** Confidence: HIGH (code).
   - Server: `mc-core/src/world/boats_modern.rs:169` drops a move past `MAX_MOVES_PER_TICK` = 3 (`bp_ext/boats.rs:52`) or one further than
     `MAX_STEP_H` = 1.0 from the *server's* boat (`boats.rs:190-196`). Dropped moves get no reply (`mc-server/src/vehicle_net.rs:20`).
     After `DRIVE_GRACE` (3 ticks, `boats_modern.rs:118-130`) the server sails the boat itself from where it is.
   - Client: the driver ignores every server position within `CLIENT_KEEPS` = 6 blocks (`world/boats.rs:283-288`) and its velocity
     (`net_client/entities.rs:1197-1200`).
   - Scenario: a frame hitch of 250 ms or more (chunk streaming) while sailing at top speed (0.4 blocks a tick). The client runs 5 ticks at
     once, so 5 `MCRS|Vehicle` packets reach the server in one tick: 3 are taken, 2 dropped. The next move is 1.2 from the server's boat,
     so it is refused, and so is every move after it. The driver sails on and looks fine. Other players see the boat up to 6 blocks behind.
     Then the driver snaps back 6 blocks, or by the gap when getting out (the server dismounts from its own boat).
   - Fix: limit the step to `MAX_STEP_H * ticks since the last accepted move` (not 1.0 from the server's boat), and carry extra moves to the
     next tick instead of dropping them. When a move is still refused, send the driver a correction on `MCRS|Vehicle` (server to client: the
     server's boat). The client takes it whatever the distance. Test: 6 moves in one tick, then normal moves: the boats agree within 0.1.

2. **Arriving in the Deep (login, respawn, a Nether portal in the Deep): the body falls and is set back for 2+ round trips.** Confidence: MEDIUM-HIGH.
   - Client: the body ticks from the first position packet on (`game/remote.rs:1939-1940`, as in vanilla). The world has vanilla bounds
     until the `MCRS|Proto2` echo (`net_client/mod.rs:880-882`), and a dimension change makes a fresh vanilla-bounded world
     (`remote.rs:2333`). Below y 0 everything reads as air.
   - Server: bounds are announced only in the next player tick (`mc-server/src/proto2_net.rs:250-256`). Band sections go only after the echo,
     and only for columns whose core chunk was already sent (`proto2_net.rs:302`). Meanwhile the client sinks into the server's floor, and
     `handler.rs:390` (`!free_after`) teleports it back again and again.
   - Surface arrivals wait for one chunk send. Deep arrivals add announce, echo and the band pass: 2 RTT + 2 ticks, about 400 ms at 100 ms ping.
   - Fix: send the bounds with the login and respawn sequence, before the position packet, to clients that registered `MCRS|Proto2`. Send the
     player's own column's band sections in the same tick as its core chunk. On the client, while a banded world lacks the band section the
     body stands in or just above, hold the body: no gravity, no move packet (as modern versions wait for the chunk).

3. **`BandLight` overwrites light the client computed for its own newer blocks (torch flicker in the Deep).** Confidence: MEDIUM.
   - `net_client/chunks.rs:352-371` copies whole light arrays. The server's snapshot (`proto2_net.rs:414-447`) is as of its tick, so it does
     not know about torches or blocks the client placed or broke in the last round trip.
   - Scenario: placing torches quickly in a dark Deep cave at 100 ms ping: a fresh torch's light goes out for about one RTT, then comes back.
   - Fix: after `apply_band_light`, run `check_light` again for the client's predicted changes not yet echoed in that section (a list kept
     by the dig and place prediction). Or skip the cells within 15 of an unechoed change.

4. **Whole-section resends still undo predicted blocks (two paths, the same cause as DEEP-BLOCK-LAG).** Confidence: HIGH (code), LOW (rare).
   - Band overflow, more than 63 changes in a column in one tick: `mc-server/src/chunk_map.rs:319-331` resends whole `BandSections`. This
     was already noted in `deep-block-lag.md`. Scenario: TNT or a fill in the Deep while a player builds in that column.
   - `server-relight` (off by default, `mc-settings/src/registry.rs:1124`): `chunk_map.rs:463-468` sends light as a non-full Packet51,
     which carries blocks too. A player who builds again just as a resend goes out sees the new blocks vanish for one RTT.
   - Fix: a light-only packet for core sections (like 249), or a per-section change stamp the client compares before replacing.

5. **Fast place/break at high ping: stale echoes bring blocks back (vanilla behaviour, not a port bug).** Confidence: HIGH (mechanism).
   - `mc-server/src/interact.rs:824-836` echoes the clicked block and the one next to it after every use. `net_client/chunks.rs:265`
     applies every block update without checking it. A place echo that arrives after the player has already broken the block shows a ghost
     block for one RTT. It feels like rubber banding when building fast at 100+ ms.
   - Fix (an extension, needs its own setting): 1.19's block-change sequence ack. The client tags dig and place with a sequence number and
     holds its predicted cells. Server block updates for those cells are kept back until the server acks that sequence.

6. **Client clicks on carts and boats ignore `bp_cart_stacking` / `bp_leads`.** Confidence: MEDIUM, severity LOW.
   `net_client/predict.rs:169-204` answers true for a minecart or a boat but never uses up the held minecart or lead. The server does use it
   up (`mc-core/src/world/combat.rs:257-271`). The hotbar count is wrong for one RTT until the slot sync. Fix: model both hooks in
   `target_interact`, gated on `w.backports`.

7. **Stonecutter choice dropped while the menu is unsynced.** Confidence: MEDIUM, severity LOW (needs a rejected click first).
   `player.rs:523-533` selects the cut locally and sends packet 108. `menu_net.rs:970` drops it while `!menu_synced`, and no reply restores the
   client's choice. The selected button stays lit with no result, or a result the server does not have, until the next refused take. Fix:
   while a refusal is pending on the client, do not predict the choice. Or have the server echo the selected index (menu data) after
   `button_click`.

8. **Far-ring chunks are stale snapshots, but the client collides with them** (`net_client/far.rs:4-7`: no block updates). After a teleport
   or fast flight into the ring, the client walks on old blocks until the real chunk arrives (`handler.rs:390` set-backs). LOW. Fix: no
   collision (air) in far chunks, or hold the body as in finding 2.

## Checked and fine
- Extension flags: trapdoors and backports are predicted only after `MCRS|Ext` (`net_client/mod.rs:833-847`) and set again on every
  dimension change (`remote.rs:450-455`); the craft-shift grid click is sent only when announced.
- Band block changes go only to clients that hold the section (`chunk_map.rs:335`); v2 state resets on a dimension change (`proto2_net.rs:241-256`).
- Menu confirm and apology flow (`menu_net.rs:348-387`, `player.rs:412-416`, `remote.rs:2274-2281`) matches vanilla.
- The top-of-world placement check is band-aware on both sides (`mining.rs` `max_y - 1`, `interact.rs:524`). Spectator set-back is skipped
  on the server and the client sends no dig or place. Mining speed backports have flag bits (hoe, axe ladder, bed wood).
