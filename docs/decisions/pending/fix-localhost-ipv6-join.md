## D-pending: the client joins "localhost" over IPv4 first (found while chasing the 0.6.10 "imported server cannot be joined" report)

**Status of the report itself: NOT reproduced.** The user joins by a hostname (a relay), 0.6.9 works on port 25565 and 0.6.10 did not. The
login path (`netio.rs`, `handler.rs`, `mc-net`) is byte-identical between 7ad172c2 and a9cef990, the listener binds 0.0.0.0 in both
(netstat of the running 0.6.9 server), and the 0.6.10 server + client (Rust, launcher options) join the user's 750 MB world and its
0.6.9-state folder fine over 127.0.0.1, with 3 bots from one address at once. The IPv4-first fix below is real but is not shown to be the
user's cause.

**What.** `net_client::conn::Connection::open` (the join of the Rust client, used by Direct Connect, the server list and the
launcher's "join local server", which passes `localhost:<port>`) resolved the host and took the resolver's FIRST address. On Windows
"localhost" lists `::1` before `127.0.0.1`; `mc_serve` (like the original server) listens on IPv4 only (`0.0.0.0`), so the join failed
with "Connection refused: connect" while the server never saw it. The server-list ping (`server_ping::poll`) already sorted IPv4 first
and reached the server, which is the lone `127.0.0.1:NNNNN lost connection` line in the server console (the client closing after the
ping, the normal end of a ping; no error is swallowed). Now `ipv4_first` orders the addresses (Java: `InetAddress.getByName`, IPv4
before IPv6, `preferIPv6Addresses=false`) and `connect_first` tries the later ones when the first fails; the error shown is the first's.

**Evidence.** The user's imported world (750 MB, Spigot origin, players, 0.6.10 `server.properties` with every extension on,
`enchanting-rework=true`, relight, extended view 20) copied to a scratch folder: `mc_serve` 0.6.10 and the 0.6.10 client (launcher
options, skin, Vulkan renderer, `rust-extensions.txt`) join through `127.0.0.1` (MCRS|Ench Config acknowledged, 1030 chunks, 107
entities); the bot too. `--connect localhost:<port>` is "Connection refused: connect" with the 0.6.10 AND the 0.6.9 client, so the
code is old; what changed for the user is probably how their machine resolves `localhost` (the 0.6.9 sessions joined by another address).
Mixed versions were checked as well: an older/newer/broken `MCRS|Ench` Config never ends the connection; a 0.6.9 folder (111-key
parameter file, no mob-cap/DMD keys) loads on the current server; an import never copies the source's `mc_serve` (the manager runs its own).

**Alternatives.** Only IPv4 (breaks `::1` servers; the fallback loop covers both). Making `mc_serve` dual-stack (the original is not;
Windows firewall prompts, `--host` semantics). Neither done.

**Tests.** `conn.rs`: `ipv4_addresses_come_before_ipv6_ones`, `a_dead_first_address_falls_through_to_the_next_...`,
`localhost_reaches_an_ipv4_only_listener`; `net_client`: `a_config_of_another_version_never_ends_the_connection`;
`tests/old_server_folder.rs`; server-manager `an_imported_profile_runs_the_managers_server_program_not_one_of_the_source`.
