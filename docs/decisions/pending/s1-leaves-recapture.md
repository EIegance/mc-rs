## D-pending: the 2000x1125 leaves scenes are captured offscreen when the window cannot be that size (S1)

**Symptom.** After the 2026-10-16 wipe of `oracle/golden/screens`, recapturing `leaves_big`, `leaves_big_lerp`, `leaves_big_step` and
`leaves_big_yaw` (width=2000 height=1125, commit 1cfd40a4) gave a vanilla.png whose right 556 px were black (the image was 1444 px wide
of 2000), so the port differed by 27.8 % (mean 45, max 255) on every re-render. The port was not wrong: the old captures matched at 0.000 %.

**Cause (capture environment).** The PC's primary monitor is now a portrait 1440x2560 "Virtual Desktop Monitor". Windows clamps a
top-level window to the desktop plus borders (the drawable was 1444 px wide), the LWJGL window of `SceneShot` is created at 2000x1125,
`Display.getWidth()` still reports 2000 and `glReadPixels` returns black beyond the real surface. Scenes at 854x480 are unaffected.
(client.log of the capture printed no hint; `Display.getDesktopDisplayMode()` says 1440x2560.)

**Fix.** `SceneShot`: when the scene is larger than the desktop (or `SCENESHOT_FBO=1`; `=0` forbids it) the frames from the pause on are
drawn into a framebuffer object of the scene's size (RGBA8 colour, 24-bit depth renderbuffers, EXT_framebuffer_object) and read from it;
it refuses with a clear message if the GPU's largest renderbuffer is smaller. `chunks.txt` gets a `# offscreen WxH` line. `screens.py`
passes `MC_SCENE_FBO=1` to `mc-client` for such a golden, and the port draws every frame of that run into the same kind of framebuffer
object (`bind_offscreen_framebuffer`; `render-gl` binds `GL_EXT_framebuffer_object`).

**Why the port draws offscreen too.** An FBO capture is not pixel-identical to a window capture on this GPU: the original in an FBO vs
the port in a window differs in isolated pixels (13 px of 410k on `sunset`, 95 px on `leaves_big`: shared triangle edges / depth ties,
max 93), identically on every run; depth format (D24, D32, D24S8), RGB8 vs RGBA8 and GL_DITHER do not change it. With both sides in an
FBO the result is identical: `sunset` forced with `SCENESHOT_FBO=1` gave 0.000 % (the temporary capture was deleted again).

**Alternatives dropped.** An undecorated window (`-Dorg.lwjgl.opengl.Window.undecorated=true`): still clamped. Tiling the frame with
shifted viewports: `GameRenderer.render` calls `glViewport(0, 0, width, height)` itself every frame. A smaller scene size: the leaf
shimmer report is about this size, and another desktop would clamp it again. A per-scene mask: hides real differences.

**Evidence.** `python -I tools/scripts/screens.py all` -> `SCREENS OK 170/170` (the four leaves scenes recaptured, `# offscreen` set).
Re-checking pairs of window captures of `sunset` showed run-to-run differences of a few hundred pixels: the natural mobs wander (random
per run) and the port renders the world of that same run, so only `all` after a capture is meaningful, never a stale `rust.png`.
