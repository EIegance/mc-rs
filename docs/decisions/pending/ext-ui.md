## D-pending: EXT-UI - the launcher's Extensions page, in the game

**What.** Options > "Extensions..." (the Options screen had one free place, beside Touchscreen, which EXT-SND's "Music & Sounds..." took; the last row is
split instead: Extensions... on the left, Done 150 wide on the right) opens a hub with five sub-screens, the groups of the launcher's Extensions page:
Gameplay (Ctrl to Sprint, Instant Travel, Stats per World, Share My Skin), Graphics (Entity Distance, and a button to the Rust Graphics screens, where
every other graphics extension already lives), Performance (Performance Layer, Chunk Fill, Occlusion Culling, Background FPS, Uncapped FPS),
Single-Player World (Simulation, Server View), Flight Recorder (on/off, Seconds Kept, Capture Key). 15 options, one row each (`ext_rows.rs`; test:
`every_option_of_the_launchers_extensions_page_is_here`). Vanilla-styled like the Rust Graphics screens (`ext_screens.rs`, a copy of their layout and
hover tooltips; `--open ext[:gameplay|graphics|performance|world|flight]` opens one for screenshots, `--do screen:NAME[=pos]` drives it).

**One file, both ways.** `rust-extensions.txt` in the Rust game folder (next to `rust-graphics.txt`), `key=on|off|number` lines. The game writes it
at every edit (temporary file + rename, so the launcher never reads half of it) under the header `# written by the game`; the launcher polls it twice a
second with the graphics file, takes the values over when it has that header and writes its own header back (`launcher/ext_file.rs`:
`adopt_game_extensions`, same rule as `adopt_game_graphics`); at each launch it writes the file from its settings. Pinned by one sample file both crates
include (`client/testdata/rust-extensions-sample.txt`, every key off its default): the launcher writes it line for line, the game reads and writes it.

**Who wins at start** (`ext_options::resolve`): flag, then environment variable, then the file, then the default. The launcher always sets flags and
variables from its settings, so a launched game starts with the launcher's values (which were just adopted from the game's file); a game started by hand
reads the file. Each module keeps its own flag/variable parser (`ctrl_sprint::parse` ...), so a start with no file reads exactly what it read before.
The launcher's flags, variables and defaults are unchanged.

**When a change applies.** At once: Ctrl sprint, instant travel, entity distance, occlusion culling, background fps, uncapped fps (swap interval set
again), the flight recorder (`flight::configure`: on starts a new recording, a new length too; the panic hook is installed also when it starts off).
At the next world or server: stats per world (`StatsStore::set_per_scope`: at the title screen at once, in a world when it is left; the global record
changes kind then), the chunk fill order (read in `start_fill_gate`), the single-player server's simulation and view distance (read in `host_config`),
the skin upload (read at the login, `LocalProfile::upload`). After a restart: the performance layer only (`mc-core` reads `MC_PERF_LAYER` once; a file
that says off sets the variable in `main` before any thread starts; the screen shows "Restart the game to apply"). The hover text of each row says which.

**Alternatives.** Putting the options in `options.txt`: no, that file is vanilla's format and the launcher does not read it. Reading the file only when no
variable is set (as done) vs letting the file win: the launcher's settings must win in a launched game, or its checkboxes would do nothing. Making the
performance layer switchable at runtime: the core builds worker pools and caches from a `OnceLock`; not worth the risk for a toggle used for comparison.
Watching the file in the game for the launcher's edits: not done (the graphics file does not either; the launcher edits before a start).

**Evidence.** Unit tests: `ext_options` (file round trip against the sample, precedence flag > env > file > default, the launcher's exact flags give its
settings back, atomic save, the changes list, restart keys), `ext_rows`, `ext_screens`, `bg_fps` (cap set live), `stats_store` (the switch waits for the
world to be left), `launcher::ext_file` (sample, adoption, launch writes the file). The screens' look needs the PC GPU: not run (the user is playtesting);
screenshots left for the coordinator: `mc-client ... --open ext` and `--open ext:gameplay|graphics|performance|world|flight` (and `--open options`).
