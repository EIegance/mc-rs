# Server abuse audit 2 (2026-11-15): fixes

Report: `U:/mcwt/reports/server-abuse-audit-1115.md`. Limits are behind `server-hardening` (default on, SP switch as before); the boat clamp, the Ids rule and the id index are plain fixes.

- 1 boats: `boats::MAX_VELOCITY` = 4.0 per component; a drive with more (or not finite) is refused. No setting.
- 2 Ids: a lower `MCRS|Ids` level than the one announced is ignored (levels only rise). No setting; at most one resend per step up to the ceiling.
- 3 id index: `World::entity_by_network_id` (O(1) `network_index`, kept where `entity_order` changes) replaces the scans in `interact.rs` (incl. the dragon part: 7 lookups) and `vox_view.rs`. Same result as the first match in `entity_order`.
- 4/5 vox: with hardening one village edit per 5 ticks per player, no VillageInfo after TooFar / NotKing, 256 kingdoms (unused ones pruned at the cap), 64 Kings and 64 members per village (`EditError::Full`).
- 6 art: with hardening a Begin for a file the sender does not own asks for the bytes (the claim is made when they arrive); a trashed file is restored only for an owner (or op). Delete/Restore: one per 10 ticks per player (old row 10; the debounced index save is not done).
- 7 content: a session sends at most twice the pack bytes (hardening).
- 8 loopback: the dedicated server counts loopback logins in `max-pending-logins` (`cap_loopback_pending`); the per-address caps and the throttle stay off for loopback. The integrated / LAN host is unchanged. No total-connections cap was added (only pending logins).
- 9 voice: a State toggle / group create / leave is taken once per second per player; the rest are dropped (a mute toggle within a second is lost: decision, the alternative was to apply it silently).
- 10 titles: easel / lathe write titles go through `clean_text` always (no setting).
- Old rows: 8 NBT budget 256 KB (dedicated server with hardening; the second parse in the handler is not removed), 15 deep-view toggle once per second, 16 tab completion 4 per tick.
