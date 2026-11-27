# MPS-FIX (mp-sync audit 1127 M1/L1-L3/I1 + voice VS2 + server-longrun P5)

- M1: `ext_channel::decode_all` accepts `[v>=2, f, a,b,c,d, ..]` and ignores the tail; v1 stays exact. No COMPAT bump (old payloads decode the same).
  Rule on `VERSION_2`: later versions only append; a longer form goes only to a client whose `MCRS|Ids` COMPAT knows it.
- L1: `ragdoll_message` takes the rate entry first and counts undecodable messages too; the bad-message log is once per window per player
  (the rate tuple gained a `bool`).
- L2: `push_note` caps the client log at 4096 (drops the oldest 2048); stderr only for the first 64 notes per text prefix (max 1024 prefixes tracked).
- I1: the channel String of a custom payload is built once.
- L3 + P5: `Net::forget_conn` / `drop_departed` (netio close, kick flush, integrated close) drop `former_eids` of the connection, `ragdoll_rate[nid]`
  and `achievement_records[name]` (only with a player dir: otherwise the memory is the record). `former_eids` stays while the player is in
  `departed` (`conn_for_eid` still needs it). `World::player_names` (P5 6b) not touched: not in this brief.
- VS2 (decision): voice frames (packet 248) are handed to `voice::net::on_tcp_voice` in `Connection::absorb`, i.e. as soon as the decoder batch
  is back, called every frame by `answer_keepalives` - so they pass neither the tick queue nor the chunk backlog (a fetch-only fix would still
  stop behind `BACKLOG_COLUMNS`). The 248 arm of `apply` was removed.
