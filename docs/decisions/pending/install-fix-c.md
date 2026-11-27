# INSTALL-FIX-C: Vulkan init crash guard (audit finding #4)

- Marker `vk-init.guard` in the game folder, written before `vk_backend::init`, removed after it returned (Ok or Err).
- Key = MC_VERSION | client exe mtime | `%SystemRoot%\System32\vulkan-1.dll` mtime (seconds). The exe mtime is added so a rebuild on the same version retries.
- A leftover marker with the same key = last try crashed in the driver: this start uses the existing GL fallback (`fall_back_to_gl`, so the title-screen note appears) and the log line says so.
- The marker is NOT removed on a skip: later starts keep using OpenGL until the build or the loader changes, or the player deletes the file (the note names it). Alternative (retry every second start) rejected: it would crash every other start.
- Guard off for `--screenshot`, `--scene`, menu-scene runs, and any `MC_VK_*` / `MC_SCENE_FBO` env var.
- A crash after init returned (later in the session) is not covered. No packet/format change, no COMPAT bump.
