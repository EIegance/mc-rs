## D-pending: extension commands are unknown unless their extension is on (parity read of the commands, rule 3)

**What.** With every extension off the server's command set is the 1.6.4 one: an extension command behaves like a name that never existed
(`commands.generic.notFound`, success count 0 for a comparator, no `/help` entry, no tab completion, no permission line for a non-operator).
`Net::find_command` is the one lookup (`CommandRegistry.commandsByName.get`); `Registry::get` is the 1.6.4 table only, and
`Net::extension_command_on` maps each extension command to its owner:

| Command | Owner (registry row / state) | Default |
|---|---|---|
| `/setworldspawn`, `/locate`, `/setblock`, `/fill`, `/clone` | `modern_commands` (WorldRules, `modern-commands` in server.properties; single-player switch is the same row) | on |
| `/summon` | `modern_commands` (entity form) or `content_packs` (pack variant form) | on |
| `/mobdifficulty` | Dynamic Mob Difficulty (`dmd_config` is some) | off |
| `/art` (incl. `/art mine`) | Custom Art (`art.enabled()`) | off |
| `/worldgen` | World generation (`worldgen_dir` is some) | off |

`/setworldspawn` had no setting (PT3, decided before phase 2); it joins `modern_commands` (default on, so players keep it; off = vanilla).
No new row was needed. `Net` got a `content_packs` field (set from `HostConfig` / `server.properties`).

**Why.** CLAUDE.md rule 3 ("off = vanilla"). Before, a command block with `/summon Pig` or `/setworldspawn` lit its comparator and moved the
world spawn on an all-off server; `/mobdifficulty`, `/art`, `/worldgen` answered "... is off" with success count 1.

**Alternatives.** A separate `setworldspawn` row: rejected, `modern_commands` is the "commands that came after 1.6.4" switch and has both
the server and single-player forms already. The "is off" texts of the three command modules are now unreachable and stay as a guard.

**Evidence.** `modern_commands::with_the_switch_off_...` (every command: notFound text, count 0 for console and player, spawn unchanged,
`/help`, completion), `dmd_commands`, `art_commands`, `art_scan` off tests changed to the unknown text.
