# THREADS-FIXES (follows threads-audit.md, 2026-11-11)

Fixed (one commit each, a test each): 1, 2, 3, 4, 5, 6, 9 (poison part), 11, 13.

Decisions:
- **1 Save and Quit.** The watchdog now judges a stopping server by the time since the stop (`MC_STOP_SECONDS`, default 120 s, the
  shutdown save does not beat); the client waits for the server thread for that limit + 15 s (`Handle::wait_stopped`), then
  `game_crashed` (hang report `crash-*-server-hang.txt`, client crash report, exit -1). The hung thread is NOT joined and its world is NOT
  saved from the client: that would race the thread that still owns it; the world keeps its last autosave. A thread that panicked while
  stopping is still joined as before (2 s grace after `crashed`). Not done: the non-blocking "Saving world" screen (the window still
  does not repaint during a long normal save); the audit's suggestion, left as a follow-up (touches 3 call sites in main.rs).
- **6 lod-close.** A rejoin of the same world waits (at most 20 s) on the frame thread for the previous background close of that root.
  Rare and bounded; the alternative is a data race on the mip files. The join at process exit (finding 6b) is not done.
- **9 sound state.** Only the poison part (`Mixer::st()` takes the state as left); the lock-free command queue is not done.
- **3 mic backoff.** 2 s doubling to 60 s after a failed open, reset on success; one opener thread at a time (a stuck driver call keeps
  the flag until it returns).

Not done (left for later): 7 (priority below 4 cores: needs a measurement, the load-hitch work measured the raise), 8 (painting
render pile-up), 10 (SFX decode on the frame thread), 12 (stall_stack suspend/unwind), 14 (Vulkan drop on the emu worker, unverified).
