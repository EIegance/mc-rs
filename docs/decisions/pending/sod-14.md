# SOD-14: GL "no error" context (`gl_no_error_context`)

Status: built, default off. Speed option only (not vanilla look, but the same picture by the spec).

## Decisions
- Key `gl_no_error_context`, Performance page, default `off`, applies on Restart, shown with the OpenGL renderer only (`.gl()`,
  like `section_graph_gl`). Environment `MC_GFX_GL_NO_ERROR_CONTEXT`. Lives in `gfx_options` next to `renderer` (a context-creation key).
- Mechanism: glutin 0.32.3 `ContextAttributesBuilder::with_robustness(Robustness::NoError)`, which maps to
  `WGL_CONTEXT_OPENGL_NO_ERROR_ARB` / `GLX` / `EGL` no-error. glutin's WGL path returns an error when the display lacks
  `WGL_ARB_create_context_no_error` (its doc says it falls back, the code does not), so `gl_no_error::robustness` asks only when
  `display.supported_features()` has `CONTEXT_NO_ERROR`. Otherwise the normal context, one stderr line.
- Off: `robustness(false, _)` is `NotRobust`, glutin's default, so the vanilla context attributes are unchanged.
- Nothing in the workspace calls `glGetError` / `GetError` (grep of `crates/`), so no logic depends on the error flag.
  Caveat: a GL call that errors in the vanilla path is undefined under no-error; the screen identity runs are the check.

## Open
- Pending: identity scenes (GL, option on vs off) and CPU frame A/B on a busy scene; numbers in the report.
- Driver coverage: NVIDIA on the user's PC is expected to advertise the WGL extension; Intel iGPU untested.
