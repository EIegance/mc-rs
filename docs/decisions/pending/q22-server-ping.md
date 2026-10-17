## D-pending: Q22 - the server list pings its servers; mc_serve's ping answer checked against the original

**What.** `crates/client/src/server_ping.rs` ports `MultiplayerScreen.poll` and the thread `renderServerEntry` starts: connect with a 3 s
timeout, send `0xFE` + the `PingHostPacket` (`MC|PingHost`, protocol 78, host, port), read the kick (`0xFF`, `readString(256)`), replace
characters outside the font (except `§` and NUL) with `?`, parse `§1\0protocol\0version\0motd\0online\0max` or the old `motd§online§max`
(version "1.3", protocol 77), set `motd` / `status` / `protocol` / `version` and the ping time. At most 5 polls run at once (`runningAttempts`),
an entry starts when drawn the first time. Failures set the motd as vanilla: UnknownHost "Can't resolve hostname", timeout / refused "Can't
reach server", other IO "Communication error", anything else `ERROR: class <name>` (a short answer: `ArrayIndexOutOfBoundsException`, with the
fields set before it kept; `String.split` drops trailing empty strings, so a missing last field is one). The screen draws motd, `online/max`
(right-aligned at x+215), the red version when the protocol is not 78, the signal icon (`icons.png` u 0 / 10, v 176 + 8 * bars; thresholds
150/300/600/1000 ms; 5 = none / out of date; the polling icon cycles with `getTime()/100 + 2 * index`) and the tooltip ("42ms", "(no
connection)", "Polling..", "Client out of date!" / "Server out of date!"). "Join Server" needs protocol 78 (`entryClicked`).
LAN discovery was already ported (`mc_server::lan`, 1.5 slice); the LAN entries are unchanged.

**mc_serve's side** (`netio.rs`, `ServerLoginNetworkHandler.handlePingHost`): the answer was always the 1.6 form. Now `PingHost.protocol == 0`
gives the old `motd§count§max`, the fields lose their NULs (`replaceAll`), a ping that arrives in pieces is waited for (the original's
reader blocks), and a ping whose protocol is below 73 with no host (`address` null) closes the connection with no answer: the original's
`RemoteConnection.read` calls `getSize()` on the packet, `address.length()` throws a NullPointerException (found by the live test, not by
reading the answer code).

**Why / evidence.** The original's dedicated server (`vendor-private/1.6.4/server.jar`) and mc_serve, both on 127.0.0.1 with the same MOTD, give
byte-identical answers to three requests (the 1.6 ping, `FE 00 FA 7F FF` -> old format, the host-less protocol-0 ping -> dropped) and the
client's poll parses them to the same fields (test `server_ping::live::the_client_reads_the_original_server_and_mc_serve_alike`; it skips
when the jar or JDK 8 is missing).

**Not done / alternatives.** A client `FE` alone or `FE 00` then the end of the stream: the original's reader sees the end of the stream and
drops the connection (a race with its tick, observed to give no answer); mc_serve does the same by closing. The 30 s read timeout that makes
the original answer a silent old ping is not modelled (mc_serve answers after its 600-poll login limit). Not ported: the DNS SRV lookup of
`ServerAddress.parse` (existing note in `connect.rs`), `DedicatedConnectionListener.close(address)` (nothing to forget: there is no throttle).
Poll timing is wall clock (`System.nanoTime`), so only the formats and thresholds are tested, not the milliseconds.
