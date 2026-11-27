//! mc-installer: the setup of Minecraft 1.6.4 RS (INST-4/5) - `Minecraft-1.6.4-RS-Setup.exe`. One program in two forms: with the signed suite appended
//! (the offline installer, tools/scripts/make_installer.py) it installs from itself; without (the web setup, also served by the Server Manager at
//! `/setup.exe`) it downloads the suite from the update host. A copy of it is the installed `uninstall.exe`. Design: docs/extensions/installer/PLAN.md.

#![windows_subsystem = "windows"]

mod cli;
mod folders;
mod import_ui;
mod install;
mod os;
mod payload;
mod setup_ui;
mod uninstall;
mod uninstall_copy;
mod uninstall_ui;

use cli::Mode;
use eframe::egui;
use os::{Scope, NAME};
use portable_import as import;
use setup_ui::{SetupApp, SharedOs};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The window icon: the launcher's art when the build had the icon directory (build-support/icon.rs), 256x256 RGBA8.
#[cfg(mcrs_window_icon)]
const WINDOW_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window-icon.rgba"));

fn window(title: &str, size: [f32; 2], make: impl FnOnce(&egui::Context) -> Box<dyn eframe::App> + 'static) -> eframe::Result {
    let viewport = egui::ViewportBuilder::default().with_title(title).with_inner_size(size).with_min_inner_size([520.0, 380.0]);
    #[cfg(mcrs_window_icon)]
    let viewport = viewport.with_icon(egui::IconData { rgba: WINDOW_ICON_RGBA.to_vec(), width: 256, height: 256 });
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("mc-installer", options, Box::new(move |cc| Ok(make(&cc.egui_ctx))))
}

fn main() {
    // (an elevated setup runs from Downloads: no DLL from there or from the current folder at run time; update audit 2026-11-11)
    mc_update::sysutil::harden_dll_search();
    if let Err(e) = run() {
        // (a windows-subsystem exe has no stderr: without a graphics driver the user would see nothing; audit 2026-11-27 #3)
        let text = mc_update::sysutil::start_failure_text(mc_update::sysutil::GpuKind::OpenGl, &e.to_string());
        mc_update::sysutil::show_error_box(&format!("{NAME} Setup"), &text);
        std::process::exit(1);
    }
}

fn run() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let os: SharedOs = Arc::new(os::WinOs);
    match cli::parse(&args) {
        Mode::Setup(a) => window(&format!("{NAME} Setup"), [660.0, 500.0], move |ctx| Box::new(SetupApp::new(ctx, os, a))),
        Mode::Uninstall => uninstall_stage_one(os),
        Mode::UninstallRun(dir) => {
            let exe = std::env::current_exe().ok();
            let o = os.clone();
            let r = window(&format!("Uninstall {NAME}"), [620.0, 380.0], move |_| Box::new(uninstall_ui::UninstallApp::new(o, dir, None)));
            // (the temp copy deletes itself after it has exited)
            if let Some(exe) = exe {
                if uninstall_copy::is_copy(&exe) {
                    os.delete_file_later(&exe);
                }
            }
            r
        }
        Mode::Import => {
            let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
            let drives = os.fixed_drives();
            window(&format!("Import into {NAME}"), [660.0, 500.0], move |ctx| Box::new(uninstall_ui::ImportApp::new(ctx, &drives, &dir)))
        }
    }
}

/// `uninstall.exe --uninstall`: asks for administrator rights if the install needs them, then runs a copy of itself from the temp folder (a
/// program cannot delete the file it runs from) and exits.
fn uninstall_stage_one(os: SharedOs) -> eframe::Result {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir: PathBuf = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut error = None;
    if let Some(info) = install::read_info(&dir) {
        if info.scope == Scope::Machine && !os.is_elevated() {
            match os.relaunch_elevated(&["--uninstall".to_string()]) {
                Ok(()) => return Ok(()),
                Err(os::Elevate::Declined) => error = Some("Administrator rights were declined; they are needed to remove a Program Files install.".to_string()),
                Err(os::Elevate::Failed(e)) => error = Some(format!("Could not ask for administrator rights: {e}")),
            }
        } else {
            // (an elevated uninstall copies into an admin-only folder, never the user's temp: update audit 2026-11-11)
            let copy = uninstall_copy::make(&exe, os.is_elevated(), &uninstall_copy::windows_temp(), &std::env::temp_dir()).ok();
            if let Some(tmp) = copy {
                let cwd = tmp.parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
                if os.start(&tmp, &["--uninstall-run".to_string(), dir.to_string_lossy().into_owned()], &cwd).is_ok() {
                    return Ok(());
                }
            }
            // (could not make the copy: the window runs here and cannot delete this file itself)
        }
    }
    window(&format!("Uninstall {NAME}"), [620.0, 380.0], move |_| Box::new(uninstall_ui::UninstallApp::new(os, dir, error)))
}
