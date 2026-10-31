# TAB-PING source: the keep-alive round trip (branch worktree-agent-acba449f540a8a5fb)

- Cause: the server stamped a keep-alive answer when the tick handled it (up to 50 ms late: the sockets are read once per tick), and
  the Rust client answered its keep-alive at its game tick (up to another tick). A loopback ping read 25-50 ms.
- Fix: the server stamps the answer when the socket layer reads it (`Net::keepalive_answered`, not queued for the tick); the wait
  between ticks polls the sockets about every millisecond (`Listener::poll_until`, used by `mc_serve`); the client answers the
  keep-alives in its frame loop (`Connection::answer_keepalives`, `mc_net::take_keepalives`), not at its tick.
- Unchanged: the packet (`PlayerInfo` ping, `KeepAlive` ids), the smoothing `(ping * 3 + delay) / 4`, the 20-tick keep-alive cadence
  (1 s, as vanilla). Decision taken alone (no setting): the measurement is corrected for every net-mode server, vanilla clients
  included; their bars move only where the old stamp was late. If the user wants the old stamp for vanilla parity, it is one branch in
  `Net::keepalive_answered`.
- Open (not changed, vanilla): `PlayerManager.tick` re-sends one player's ping every 601 ticks (about 30 s per player), so the tab list
  number is up to 30 s old; a new player shows 1000 ms until then (vanilla's login value). A faster refresh would be a new option.
- Tests: `the_keepalive_ping_on_loopback_is_the_round_trip_not_a_tick` (socket_forward, under 5 ms with 50 ms ticks), `take_keepalives`
  unit test, `a_keepalive_is_answered_when_it_is_read_not_at_the_tick` (conn).
