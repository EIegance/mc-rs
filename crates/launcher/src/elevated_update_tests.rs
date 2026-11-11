use super::*;
use std::cell::RefCell;

struct FakeElevator {
    result: Result<i32, ElevateError>,
    calls: RefCell<Vec<(PathBuf, Vec<String>)>>,
    /// Written to the error file while "running" (what the elevated step would leave).
    leaves: Option<(PathBuf, String)>,
}

impl FakeElevator {
    fn new(result: Result<i32, ElevateError>) -> Self {
        Self { result, calls: RefCell::new(Vec::new()), leaves: None }
    }
}

impl Elevator for FakeElevator {
    fn run_elevated_and_wait(&self, exe: &Path, args: &[String]) -> Result<i32, ElevateError> {
        self.calls.borrow_mut().push((exe.to_path_buf(), args.to_vec()));
        if let Some((p, t)) = &self.leaves {
            std::fs::write(p, t).unwrap();
        }
        match &self.result {
            Ok(c) => Ok(*c),
            Err(ElevateError::Declined) => Err(ElevateError::Declined),
            Err(ElevateError::Failed(e)) => Err(ElevateError::Failed(e.clone())),
        }
    }
}

#[test]
fn only_a_folder_the_user_cannot_write_to_needs_administrator_rights() {
    let t = tempfile::tempdir().unwrap();
    assert!(!needs_admin(t.path()), "a writable install (LocalAppData, a drive root) never asks");
    assert!(std::fs::read_dir(t.path()).unwrap().next().is_none(), "the probe file is gone again");
    assert!(needs_admin(&t.path().join("not-there")), "no folder to write in");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro = t.path().join("ro");
        std::fs::create_dir(&ro).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        // (a test run as root can write anywhere: then the probe must say so too)
        let can = std::fs::File::create(ro.join("x")).is_ok();
        assert_eq!(needs_admin(&ro), !can);
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn the_exit_codes_become_results_and_the_elevated_command_line_is_the_update_flag() {
    let t = tempfile::tempdir().unwrap();
    let exe = Path::new("C:/Program Files/Minecraft 1.6.4 RS/mc-launcher.exe");
    let ok = FakeElevator::new(Ok(EXIT_OK));
    assert_eq!(run_elevated_update(&ok, exe, t.path(), "http://localhost:25580"), Ok(Elevated { launcher_staged: false }));
    let calls = ok.calls.borrow();
    assert_eq!(calls.len(), 1, "one prompt");
    assert_eq!(calls[0].0, exe);
    assert_eq!(calls[0].1, [FLAG.to_string(), t.path().to_string_lossy().into_owned(), "http://localhost:25580".to_string()]);
    assert_eq!(run_elevated_update(&FakeElevator::new(Ok(EXIT_LAUNCHER_STAGED)), exe, t.path(), "b"), Ok(Elevated { launcher_staged: true }));
}

#[test]
fn a_failed_step_shows_its_reason_and_a_declined_prompt_changes_nothing() {
    let t = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(t.path().join("data")).unwrap();
    std::fs::write(t.path().join("install-info.json"), b"{}").unwrap();
    let exe = Path::new("mc-launcher.exe");
    // the reason the elevated step left (in the install folder: never in the user-writable data folder)
    let mut failing = FakeElevator::new(Ok(EXIT_FAILED));
    failing.leaves = Some((error_file(t.path()), "Close the game to install the update.\n".into()));
    assert_eq!(error_file(t.path()), t.path().join(ERROR_FILE));
    assert_eq!(run_elevated_update(&failing, exe, t.path(), "b").unwrap_err(), "Close the game to install the update.");
    // a stale file from an earlier run is not mistaken for this run's reason
    std::fs::write(error_file(t.path()), "old reason").unwrap();
    let e = run_elevated_update(&FakeElevator::new(Ok(7)), exe, t.path(), "b").unwrap_err();
    assert!(e.contains("code 7") && !e.contains("old reason"), "{e}");
    let declined = run_elevated_update(&FakeElevator::new(Err(ElevateError::Declined)), exe, t.path(), "b").unwrap_err();
    assert!(declined.contains("declined") && declined.contains("Update"), "{declined}");
    let broken = run_elevated_update(&FakeElevator::new(Err(ElevateError::Failed("no powershell".into()))), exe, t.path(), "b").unwrap_err();
    assert!(broken.contains("no powershell"), "{broken}");
}

#[test]
fn the_error_file_is_never_in_the_user_writable_data_folder() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(error_file(t.path()), t.path().join(ERROR_FILE));
    std::fs::write(t.path().join("install-info.json"), b"{}").unwrap();
    std::fs::create_dir_all(t.path().join("data")).unwrap();
    assert_eq!(error_file(t.path()).parent().unwrap(), t.path(), "a setup install too");
    // and the elevated main source writes only through error_file
    let src = include_str!("elevated_update.rs");
    assert!(!src[..src.rfind("#[cfg(test)]").unwrap()].contains("installed_data_dir"));
}

#[test]
fn the_elevated_step_runs_only_in_its_own_setup_made_folder() {
    let t = tempfile::tempdir().unwrap();
    let exe = t.path().join("mc-launcher.exe");
    std::fs::write(&exe, b"x").unwrap();
    assert!(check_target(t.path(), &exe).unwrap_err().contains("not an install made by the setup"));
    std::fs::write(t.path().join("install-info.json"), b"{}").unwrap();
    assert_eq!(check_target(t.path(), &exe), Ok(()));
    // another folder (even a made one) than the exe's own is refused
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("install-info.json"), b"{}").unwrap();
    assert!(check_target(other.path(), &exe).unwrap_err().contains("not the folder of this launcher"));
    assert!(check_target(&t.path().join("missing"), &exe).is_err());
    assert!(check_target(Path::new("/"), &exe).is_err());
}

#[test]
fn the_powershell_command_quotes_paths_with_spaces_and_quotes() {
    assert_eq!(ps_quote("it's"), "it''s");
    assert_eq!(quote_arg("C:\\Program Files\\Minecraft 1.6.4 RS"), "\"C:\\Program Files\\Minecraft 1.6.4 RS\"");
    assert_eq!(quote_arg("C:\\Program Files\\X\\"), "\"C:\\Program Files\\X\\\\\"", "a trailing backslash is doubled before the closing quote");
    assert_eq!(quote_arg("http://h:1"), "http://h:1");
    assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
    let script = elevate_script(Path::new("C:\\Program Files\\Minecraft 1.6.4 RS\\mc-launcher.exe"), &elevated_args(Path::new("C:\\Program Files\\Minecraft 1.6.4 RS"), "http://h:25580"));
    assert!(script.contains("-Verb RunAs") && script.contains("-Wait") && script.contains("exit $p.ExitCode"));
    assert!(script.contains("-FilePath 'C:\\Program Files\\Minecraft 1.6.4 RS\\mc-launcher.exe'"), "{script}");
    assert!(script.contains("--elevated-update \"C:\\Program Files\\Minecraft 1.6.4 RS\" http://h:25580'"), "{script}");
    assert!(script.contains("catch { exit 1223 }"));
}

/// Update audit 2026-11-11: the elevation helper starts PowerShell by its absolute system path (never a bare name an exe-folder plant could shadow).
#[test]
fn powershell_is_started_by_absolute_path() {
    let src = include_str!("elevated_update.rs");
    let prod = &src[..src.rfind("#[cfg(test)]").unwrap()];
    assert!(!prod.contains("Command::new(\"powershell"), "bare powershell");
    assert!(prod.contains("sysutil::powershell_exe()"));
}

#[test]
fn the_downgrade_request_rides_on_the_elevated_command_line() {
    let i = Path::new("C:\\Program Files\\X");
    assert_eq!(elevated_args(i, "b"), vec![FLAG.to_string(), i.to_string_lossy().into_owned(), "b".to_string()]);
    assert_eq!(elevated_args_with(i, "b", &Approved { allow_downgrade: true, manifest_sha256: None }).last().unwrap(), ALLOW_DOWNGRADE);
    let ok = FakeElevator::new(Ok(EXIT_OK));
    let t = tempfile::tempdir().unwrap();
    let ap = Approved { allow_downgrade: true, manifest_sha256: Some("cd".repeat(32)) };
    run_elevated_update_with(&ok, Path::new("l.exe"), t.path(), "b", &ap).unwrap();
    let args = ok.calls.borrow()[0].1.clone();
    assert!(args.contains(&ALLOW_DOWNGRADE.to_string()) && args.ends_with(&[MANIFEST_ARG.to_string(), "cd".repeat(32)]));
    assert_eq!(parse_approved(&args[3..]), ap);
}
