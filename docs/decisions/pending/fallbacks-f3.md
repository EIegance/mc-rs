# Fallbacks F3 (network substitution), decisions

- `sonar_sub.rs` became `fallback_sub.rs`: every rewrite asks the F1 table (`block_for` / `item_for` / `window_allowed` / `mob_type_for` / `be_id_dropped`); no id is named in it.
- Level per player: `Player.fb_level` (0 until a REGISTER). `MCRS|Ids` (announced) wins, else `MCRS|Sonar` 31, `MCRS|Ext` 30, else vanilla 0. The fast path is one comparison
  `fb_level < fallback::sub_ceiling()` (ceiling = max(FLOOR 32, highest built-in `since`, highest world-row `since`)); `sub_ceiling` is cached, the world part an atomic.
- Substitution no longer depends on the Sonar switch: a vanilla client is now rewritten for every row (backport blocks, Custom Art items, windows), not only the Sonar.
- Late REGISTER (the client registers after the first chunks): when the level rises, every block of the held, already sent chunks whose stand-in differs between the old and the new level
  is sent again as a block change (a chunk with more than 256 of them goes whole), and the menu contents are refreshed. Replaces the Sonar's own be_list resend. Not resent:
  entities already tracked (a dropped item or a held item seen by others stays a stand-in until it changes), the Deep bands (sent after the proto2 hello, after the REGISTER).
- Packets covered: 5, 20, 23 (falling block data), 24 (type / Marker), 40, 51, 52, 53, 54, 56, 61, 100, 103, 104, 132, 240, 242, 243, 250 (`MC|TrList`). Not covered: particles by name
  (the server sends none with ids), item tags, LOD messages, enchantments.
- Entities: mob spawns map through `fallback::MOB_TYPES` (empty today: every kind is vanilla); `Marker` drops the spawn and all later packets of that entity id for that player
  (`fb_hidden`, cleared by packet 29). Objects (23) have no type table yet; custom paintings keep their art-channel gate. A stand-in mob type keeps the synced entries unfiltered.
- The three new windows are refused where they are opened (`open_stonecutter`, `open_easel`, `open_disc_lathe`: nothing happens for a client below the row), packet 100 also dropped as a net.
- Deferred (worker) chunk compression stays on for a substituted client when the chunks hold only vanilla ids (`chunk_has_foreign`); otherwise inline with the rewrite.
- No COMPAT bump (F1 bumped to 32 for `MCRS|Ids`; F3 adds no packet).
- Cost per full 16-section chunk packet (release, oracle VM): full-support client 0.0 us (one comparison); vanilla-level client, vanilla ids only (inflate + scan, sent as it was) 286 us; with new blocks (rewrite + deflate) 8.9 ms. Test `fallback_sub_cost`.
- Tests changed: window tests (stonecutter, easel, disc lathe, dupe) set `fb_level` to the floor (a player who never registered is vanilla and is not opened those windows); the sonar
  "switch off" test now expects the note block (a client below the Sonar's level is never sent the id).
