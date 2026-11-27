# render-fix-bd: PKG-B (relaunch after a lost GPU device) and PKG-D (hi-res memory), audit render-robust-audit-1127

PKG-B (F1), coordinator decision while the user slept (recommended option; the user to confirm in the morning):
- A lost / hung Vulkan device (`VkError::is_fatal_for_device`) saves the world, then relaunches the client (`current_exe`, original args) into the same
  world (`--integrated DIR`) or server (`--connect host:port`) with `MC_VK_LOST=<n>;<first unix s>`. Other frame errors still just exit (1).
- 3 losses within 10 minutes: the relaunched process runs on OpenGL (`MC_GFX_RENDERER=gl` set before the options are read) for that run only;
  the next manual start is Vulkan again (nothing is written to the settings file). Chat line once in the world either way.
- Setting `relaunch_after_gpu_reset` (default on, `.store()` + `.vk()` row, Performance > Diagnostics, no env alias), client-only. The label is
  "Relaunch on GPU Reset" ("Relaunch After GPU Reset" is 6 px too wide for the button with its value).
- The target is cleared when the player leaves the world / server or is at the title screen: a loss there relaunches to the title.
- Not done: a debug key for `simulate_device_lost` (the pure functions are tested instead); the old process does not end its crash-watch session
  cleanly (as before for `exit_saving`).

PKG-D (F6): `hires_shot::fits` / `plan` also take the free physical memory (12 B/pixel, 50 % share; Windows `GlobalMemoryStatusEx` available physical,
Linux `MemAvailable`); the readback buffer in `hires_capture` is reserved with `try_reserve_exact`: failure says "Failed to save: not enough memory".
The `.to_vec()` in render-vk `read_frame` is PKG-A's file and stays as it is.
