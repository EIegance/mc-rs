## D-pending: DMD-3 - `/mobdifficulty` commands, exempt list persistence, reload

**What.** `crates/mc-server/src/commands/dmd.rs` (`cmd_mobdifficulty`, `dmd_apply_config`): `exempt add|remove <name>`, `exempt list`,
`info [name]`, `reload`. The entry sits in `EXTENSION_COMMANDS` (level 3, not in `/help`, not tab-completed). `Net.dmd_file` (new) is the
parameter file's path, set by `host.rs` next to `set_mob_difficulty` (`cfg.files/mob-difficulty.properties`, the same for the dedicated
and the integrated server). Exempt add/remove rewrite the `exempt.players` line with `dmd_config_file::set_key_line`, then apply the new
config to all three dimensions (`DmdWorld::set_config`: the exempt set follows, `epoch` += 1, every mob re-applies). `reload` reads the
file with `read_only`; on an error every line is shown in red and the old config is kept.
Tests: `crates/mc-server/tests/dmd_commands.rs` (7 tests: off answer, each subcommand and its replies, usage lines, the one-line file
rewrite and the empty-list round trip, restart persistence with the header kept, non-op refused / op allowed, `info` numbers and the
exempt level 0, reload with epoch and the invalid-file case, epoch on exemption change).

**Choices.**
- **Off answer (deviates from design section 6).** The design says that with the extension off `/mobdifficulty` gives vanilla's "Unknown
  command" reply. The DMD-3 brief says it answers that the extension is off. This slice follows the brief: after the operator check (a
  non-operator still gets the permission line), an operator gets "Dynamic Mob Difficulty is off: turn on mob-difficulty to use
  /mobdifficulty." The coordinator should pick one; switching is a one-line change in `cmd_mobdifficulty`.
- Usernames are validated as 1-16 ASCII letters, digits or underscores (the offline login names). A comma is refused: it would split the
  list in the file. Stored lower-cased, sorted, without duplicates (`DmdConfig`'s own rule); replies show the name as typed.
- `info [name]` uses the player's `xp_level` through `Unlocks::for_level` (the level cap applies); an exempt player shows level 0 and
  "(exempt)". The line lists the unlocked tracking, parkour, lunge and burst; detection is shown by its blocks instead.
- Add/remove write the file first; a failed write replies with the error and leaves the config alone.
- `info` with no name uses the executor's own player (the console gets vanilla's "must specify" error).

**Not done.** The design's "an exempt player's chasing zombie loses its modifiers on the next tick" is covered by DMD-2's
`a_config_reload_bumps_the_version_and_every_mob_reapplies` and `level_zero_or_exempt_target`, not repeated here.

**Evidence.** `testpar --profile release -k dmd_commands` on the oracle VM: 7 passed, 0 failed.
