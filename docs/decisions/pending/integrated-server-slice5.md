## D-pending: Open to LAN on the integrated server (integrated server slice 5)

**What.** `mc_server::lan`: `get_metadata` / `parse_motd` / `parse_port` (`LanServerPinger`'s statics), `LanServerPinger` (unbound UDP socket, the
metadata to 224.0.2.60:4445 every 1500 ms, a failed send logs "LanServerPinger: ..." and ends the thread), `LanServerDetector` +
`LanServerList` (`MulticastSocket(4445)`, SO_REUSEADDR, joined to the group; entries "address:port", `has_servers` / `refresh`), `local_port`
(`HttpUtil.getLocalPort`, fallback 25564) and `LanHost` (= `IntegratedServer.publish` + `IntegratedConnectionListener.getPort`: listener first,
"Started on N", `published = true`, then the pinger - a pinger failure answers null with the game already published - then the player
manager's default game mode and `allowCommands`; a second publish keeps the listener and replaces the pinger WITHOUT interrupting the first
one, as vanilla). It lives in `Net.lan` (`Rc<RefCell<..>>`), made by `IntegratedServer::from_host` with the motd "owner - level name".
- **Connection phase.** After the local login, `ListenThread.tick()` = `Listener::poll_at(server, tick)` (the socket logins, the packets of
  socket players queued for the running tick), then the handlers; the outboxes of the socket players are written at the tick's end
  (`Listener::flush`, as the pipe's flush). `poll` (mc_serve, between ticks) is unchanged: `poll_at(ticks + 1)`.
- **`/publish`** (`cmd_publish`): `publish(SURVIVAL, false)`, `sendSuccess(source, "commands.publish.started", port)` or "commands.publish.failed".
- **Client**: `OpenToLanScreen` (game mode cycle survival / creative / adventure, Allow Cheats, 101 start, 102 cancel; `Action::PublishLan`
  = `openScreen(null)` then `publish`), the game menu's button off once published, `Minecraft.paused` gets `&& !isPublished()`, the chat line
  `commands.publish.started` (the failure is the literal text "commands.publish.failed"), the multiplayer screen's `LanServerDetector` (started
  once, interrupted when the screen is left for a dialog / connect screen, not restarted on return: vanilla's `removed()`) and the LAN entries
  (title, motd, address:port; double click / Join connects).
- **Pipe**: `publish(mode, cheats)` is a request the server thread serves at the start of its next `tick()`, BEFORE the pause check (the screen
  that asked has paused the game); `published` follows `LanHost.published` also for the `/publish` command.

**Deviations (logged).** (1) The publish is asked of the server thread, not run on the client thread: the chat line comes one server pass
later (about 1-50 ms). (2) The detector waits 200 ms in `recv` (vanilla 5 s) so that an interrupt ends the thread soon. (3) Test knobs, not
vanilla: `MC_LAN_HOST=<ipv4>` (listener, pinger interface, group membership stay on that address; a LOOPBACK address sends the datagram to
itself instead of the group: the Windows loopback has no multicast, a send through it fails with 10051, and checks may not leave the machine),
`IntegratedConfig.lan_net`, `MC_MENU_DO=screen:lan` (clicks the first LAN entry), `--do screen:lan|mode|cheats|start`.

**Evidence.** Oracle `worldintegratedlan` (`IntegratedProbe` variant `lan`; its `LanServer` skips only the two sockets - a random port and the
multicast - and answers 25999): `/publish` twice, the screen's `publish(CREATIVE, true)` between ticks, `/publish` again: every packet
identical (the reply's chat text), and per tick `isPublished`, `PlayerManager.defaultGameMode`, `allowCommands`, `isOp(other)`; the `ping`
records (12 strings through the original's `getMetadata` / `parseMotd` / `parsePort`) equal `lan.rs`. Unit tests: the request is served
while paused, a failed bind answers none and changes nothing, `/publish` text and op rule, motd; `net_client::tests::
a_published_game_takes_a_second_player_over_the_network` (real TCP on the loopback: login, game mode, no cheats, chat both ways, the guest
leaving, the owner leaving closes the listener); `lan::tests::a_pinger_is_heard_by_a_detector_on_the_loopback`.
Live: `check_multiplayer_net.py --server lan` (also `check_multiplayer.py --server lan`, which runs it): playerlist, download, pvp, pvpcrit,
remote_cart, remote_high, remote_boat and the new `lanscreen` (game menu -> Open to LAN -> creative + cheats -> Start; the joiner on the
multiplayer screen hears the pinger and joins the LAN entry; the host's clock pauses behind the menu before publishing, not after) pass.
`sounds` fails its door check (1 of 2 events heard) on `--server rust` in this worktree as well: not LAN.

**Not covered / open.** The pinger's second-publish leak is ported but nothing observes it. The real listener / pinger / detector are only
covered on the loopback (a LAN with other machines was not tried). Vanilla's `LanServerPinger` on a machine without a multicast route ends
the thread with the logged warning: the same here.

**Mutants** (`tests/mutants/integrated_slice5.py`, 30, GCP `-n 2`, mc-server lib + `oracle_integrated` + the client net_client tests): 20 killed, 10 survive,
equivalent or not observable by these tests: `found <= 0` (a bound port is never 0), the `ticks + 1` of `poll` (mc_serve path), poll_at tick + 1 and the deleted flush / reap
(one tick of latency, same packets), the pinger-failure branch (cannot be forced), the screen cancel button / game-mode cycle / failure text (live `lanscreen` only).
One more unit test came from the stale-answer survivor.
