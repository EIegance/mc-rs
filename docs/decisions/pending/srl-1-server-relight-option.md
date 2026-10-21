## D-pending: SRL-1 server-relight option plumbing

What: the `server-relight` key (bool, default false, extension) of P7-14 (spec `p7-14-server-relight-spec.md` section 7, SRL-1).
`DedicatedSettings.server_relight` (read only when the file has the key, never written back, notice when true) ->
`mc_serve` / `HostConfig.server_relight` -> `Server::set_server_relight` -> `World.server_relight` on overworld, Nether, End.
Server manager: `props.rs` `ext(..)` row + Extensions tab list. Integrated / test `HostConfig` literals set `false`.

Why: the toggle must exist (and reach every dimension) before SRL-2 adds the corrector; nothing reads the flag yet, so with
the option on or off the server behaves exactly as before (no hook, queue or packet exists).

Alternatives: a bool param on a combined `set_extensions` (rejected: follows the `set_monster_spawn_max_light` pattern).

Evidence (aws, release): settings test (absent/true/false/garbage, file not gaining the key, notice),
`spawn_extensions::server_relight_reaches_the_three_dimensions_and_is_off_by_default`, props key-table test;
mc-server + mc-core + server-manager suite 1000 passed 0 failed; clippy OK. No goldens touched.
