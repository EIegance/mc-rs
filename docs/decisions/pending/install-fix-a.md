# INSTALL-FIX-A (audit 2026-11-27 findings #2, #3 box)

- `start_failure_text` is one shared pure function in `mc_update::sysutil` (`GpuKind::OpenGl` / `Vulkan` picks the wording), not one per app: same text
  shape everywhere, one test. Brief said "per app"; the apps only differ by the kind.
- `show_error_box` is skipped under `cfg(test)`, `MC_NO_FOCUS` (bgproc.py sets it) and `MC_NO_ERROR_BOX`, so unattended test windows never block.
  The installer, Server Manager and World Studio each map their `run_native` / `vkhost::run` Err to the box and exit 1. The launcher is package B.
- Installer `main` is now a wrapper (`harden_dll_search` stays its first line) around `run()`; the Server Manager `main` likewise (edit limited to
  that split). The elevated "Start now" uses `sysutil::windows_tool("explorer.exe")` through the new `start_launcher` helper.
- Not done (user question in the audit): wgpu fallback for the GUI apps. No COMPAT bump (no packet / id / format change).
