## D-pending: Slice 1.7 - the client sandbox is deleted (QUEUE 1, integrated-server-spec section 3.7)

**What.** The client's own simulated single-player world is gone: `--sandbox`, every `MC_SANDBOX_*` mode, `--gui <container|creative|inventory|survival>`
(only `--gui chat[:TEXT]` stays), `--no-tips`, the F4 / P keys, the controls tip, `play-sandbox.bat` (now `play.bat`, same game folder `run\sandbox` so saved
worlds are found), `docs/SANDBOX.md` (tombstone + the F6 overlay and background-cap sections, which are not about the sandbox). `Game` is now a server game
(`remote`) or a viewed scene (`--scene`, `world: None`); `tick_world` has the server branch and a small viewed branch (crosshair `raycast`, `sneaking`).
`world_load` is create-for-the-integrated-server + scene load only (`LoadedWorld` lost name / allow_commands / dir / saved_player / saved_dimension).

**Deleted modules** (client): `game/{commands,save,dimensions,scenes,demos,particles_demo,play_items,play_sound,usage,vehicles}.rs`, `mining.rs`; `game/play.rs` is the
dispatcher of `MC_REMOTE_PLAY=d210:*` only; `play_d210.rs` lost `place/throw/watch` (the sandbox ones; `remote/place/throw/torch` stay). Functions: `simulate*`,
`walk_body`, `tick_player*`, `scripted_*`, `pin_mobs`, `use_on_block`, `use_held_item`, `placement_meta`, `open_container`, `load_container`, `sync_levels`,
`open_demo_*`, `sandbox_pickups`, `skip_night`, `Stack`/`placed_block`, `RideInput`, audio `hear_logged`/`rockets_of`/`firework_starters`/`mining_hit`, and ~30 `Game` fields.
Scripts: the `--sandbox` variants of `check_{anim,d210,interactions,remesh,tnt_crater,tp_far}.py` (the integrated ones are the defaults and unchanged).

**Deleted tests** (606 -> 570 on GCP, `-p client -p launcher -p mc-core`; all sandbox-only harnesses, coverage per `integrated-server-slice6.md`): `mining.rs` x8
(stone/dirt ticks, crack stage, 5-tick cooldown, creative break, head drops, fizz, drops+wear: migrated to `interaction::tests` / `singleplayer_migrated` / `oracle_mining`);
`survival.rs` x8 (fall, creative fall, sprint food, drowning, eating, death+respawn, eye-height water, portal suffocation: `oracle_walk/survival/death/portal/eat`);
`usage.rs` x7 (start_using on the sandbox body: `oracle_eat/bow/useair/survival2/throwarc/fishing`; the crit trail: dropped); `vehicles.rs` x6 (RideInput, server/client view
mirror, cart mirror x2, `portal_due` (mc-server has it), view lastY); `sleep.rs` x3 (`skip_night_if_due`, `bed_message`: sandbox glue); `audio.rs` x3 (`mining_hit`, `wing_downbeat`,
`hear_logged`); `world_load` x1 (sandbox save round trip). **Kept/moved**: `survival.rs` FOV + hearts blink + the two `tick_body` tests of mc-core client-body behaviour (death puffs,
sprint chips; now `walk.tick` directly), the server-game rider-seat and tame-horse-menu tests (now in `third_person.rs`).

**Behaviour changes.** Gone: the keys/flags above; the `[sandbox]` stderr prefix is `[client]`; `MC_SANDBOX_RESPAWN` (`MC_AUTO_RESPAWN` stays); `MC_SANDBOX_PLAY=d210:remote`
(use `MC_REMOTE_PLAY`); the F6 overlay lost "sim ms / PAUSED". Server games and scenes otherwise run the same code (viewed scenes: `Game::tick` viewed branch is the old one minus
no-ops; **screens not run (PC busy): re-run `screens.py` before landing**; scenes affected = every `--scene`, none relied on the sandbox).

**Kept, ambiguous (listed).** `SandboxPlayer` (the GUI's player state; renaming touches many files); `block_entity_render::tick_spawners` and `particles::fireworks` (`allow(dead_code)`:
only the sandbox ticked them - **a server game shows no spawner mob and no firework blast sound**, a gap); `announce_death`, `Game::wake_up`/`with_body` (the sleep screen's wake-up
never sends the packet in a server game: gap); F6 overlay; mc-core `World::tick_sandbox` + `mc-core/tests/sandbox_tick.rs` (not my crate; now unused, delete with a mc-core slice);
doc mentions in mc-core comments, `tests/mutants/{D187,P4_jitter}.py` (name deleted files), `docs/CLOUD.md`, `docs/MUTANTS_VM.md`, `client/Cargo.toml`/`build.rs` comments.
