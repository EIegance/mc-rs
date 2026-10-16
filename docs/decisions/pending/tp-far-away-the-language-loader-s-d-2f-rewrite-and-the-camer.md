## D-pending: `/tp` far away - the language loader's `%d`/`%.2f` rewrite and the camera moving with the body (U1)

**What.** (1) Chat: both language loaders (`mc_server::commands::Lang::load`, `client::lang::Lang::load`) now apply vanilla's
`ILLEGAL_CHARACTERS_PATTERN` (`%(\d+\$)?[\d\.]*[df]` -> `%$1s`, `Language` and `Locale.loadFrom`) to every translation as it is
read (`text::replace_illegal_format`). In 1.6.4 no `%d` / `%.2f` ever reaches `String.format`: they are all `%s`, and `Text` args are
`literal(arg.toString())`, so `/tp` says `Teleported Name to 20000.5,80.0,-20000.5` (`Double.toString`: `1.0E7`, `64.0`, not `%.2f`).
The ports' `format` knew only `%s`/`%d`, so a `%.2f` came out as the raw `%.2f`: the "weird %-string". The args at the call sites were
already `Double.toString` strings. (2) Sandbox `/tp x y z` (`sb_tp`) moved only the body (`survival::place`); the camera (`Game.pos`)
stayed. The camera is what loads chunks (`simulate_world`) and the body waits (`walk_body`) while its chunk is missing, and only a
completed body tick copies the body to the camera: the body stood over an unloaded chunk nobody loaded, the view never moved. Now `pos`
and `prev` are set to the body's at once (vanilla `setLocationAndAngles` also sets the last-tick position). (3) Server client
(`Event::Teleport`, packet 13): `prev` is set always (it was only at the first packet), so the camera does not slide from the old spot.

**Why.** User report (U1). The multiplayer client was already at the target at once and the server sent chunks after the echo, so
that part was not stuck; only the `prev` slide was wrong there.

**Alternatives.** Making `Lang::format` a full `String.format` (flags, widths, `Format error:` on a missing argument) is not
needed once the rewrite is in (every spec the .lang files use is `%s`/`%n$s`/`%%`); a missing argument still prints nothing (open).

**Evidence.** Unit tests `illegal_format_characters_become_s`, `tp_coordinates_render_as_double_to_string` (mc-server `text.rs`),
`tp_coordinates_line` (client `lang.rs`). Live check `python -I tools/scripts/check_tp_far.py` (sandbox with the new
`MC_SANDBOX_PLAY=tp:X,Y,Z` mode of `game/play.rs`; client against `mc_serve` on 127.0.0.1): camera at the target 3 ticks after the
command with no input, the body falls afterwards, chat line exact. With the `sb_tp` fix removed the sandbox run stays at the old
spot (3 checks fail). The sandbox's `--do` scripts exist only in server games, hence the play mode.
