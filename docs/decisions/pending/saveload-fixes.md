# saveload-fixes (2026-11-25): data safety, from fable-saveload-1125.md

Data safety, not gameplay: no setting. Vanilla 1.6.4 had M1 and M2 as well (an unreadable level.dat / player file was "no file");
these are deliberate deviations for our own version.

- M1 (`Host::open_impl`): only "not found" means no level.dat. Any other read error is retried (4 reads, 150 ms apart,
  `mc_core::atomic_io::read_existing`), then `Host::open` returns an `Err` (dedicated server: logged, exit; single player: the
  existing startup-error path). level.dat / level.dat_old that exist but cannot be decoded (and no loadable copy) refuse too;
  the files are never touched. Not done: the "region/ but no level.dat" heuristic (an imported region folder is legitimate).
- M2: `Net::can_login` refuses a player whose `players/NAME.dat` exists but cannot be read ("Try again in a moment"). A login
  that gets there anyway (memory connection, race) joins without data and `unreadable_player_files` blocks writing that file.
- M3: `Host::shutdown` (stop, Ctrl+C, crash save) saves with `force = true`, ignoring `save-off`. `save-off` still keeps the
  autosave away. Server Manager backup: `console::with_save_off` sends `save-on` from a drop guard (every exit path).
- Should-fix done: S1 (region read retried before its panic), S5 (`write_atomic` retries a refused rename 4 times).
- Left: S2, S3, S4, S6-S10 (see the report).
