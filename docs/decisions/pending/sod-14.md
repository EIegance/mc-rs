# SOD-14: GL "no error" context (`gl_no_error_context`)

Status: built, default off. Speed option only; the picture is the same.

## Decisions
- Key `gl_no_error_context`, Performance page, default `off`, applies on Restart. Env `MC_GFX_GL_NO_ERROR_CONTEXT`.
  Lives in `gfx_options` next to `renderer` (a context-creation key).
- Shown only with the OpenGL renderer (`.gl()`, like `section_graph_gl`). It is greyed while Vulkan runs, so the
  Performance page then says "Needs the OpenGL renderer." (symmetric with the Vulkan rows under OpenGL). The two
  existing settings-model assertions that listed the Performance page's status under Vulkan were updated for this.
- Mechanism: glutin 0.32.3 `ContextAttributesBuilder::with_robustness(Robustness::NoError)` (WGL / GLX / EGL no-error).
  glutin's WGL path errors when the display lacks `WGL_ARB_create_context_no_error` (its doc says it falls back; the code
  does not), so `gl_no_error::robustness` asks only when `display.supported_features()` has `CONTEXT_NO_ERROR`.
  Otherwise the normal context and one stderr line.
- Off: `robustness(false, _)` is `NotRobust`, glutin's default, so the vanilla attributes are unchanged.
- Nothing in the workspace calls `glGetError` / `GetError` (grep of `crates/`), so no logic reads the error flag.
  Caveat: a GL call that errors on the vanilla path is undefined under no-error; the identity scenes are the check.

## Evidence
- Identity (option on, `MC_GFX_GL_NO_ERROR_CONTEXT=on`, GL): explore, view_water, water, ents_nether, gui_chat,
  ents_items vs the oracle goldens: 0.000 % each (`SCREENS OK 6/6`). The run log has the no-error line.
- A/B (perf_bench, Rust GL, far view, 3 interleaved rounds off/on, main-thread cpu ms per frame):
  warm 0.76 / 0.77, spin 0.63 / 0.64, fly 0.93 / 0.94. Average fps differs by under 1 % except one 'on' round
  (-5 % in warm, round 3), which reads as PC noise. No measurable CPU gain on this machine.

## Open
- The gain is expected on drivers with heavier error checking; the user's PC and iGPUs are untested.
