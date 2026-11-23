use super::*;
use std::cell::{Cell, RefCell};

fn put(p: &Path, data: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

fn sha(data: &[u8]) -> String {
    hex(&mc_update::sha::sha256(data))
}

/// An install with the old launcher and the new one staged the way INST-1 leaves it.
fn setup(dir: &Path) -> PathBuf {
    let inst = dir.join("install");
    put(&inst.join("mc-launcher.exe"), b"old launcher");
    put(&inst.join("mc-client.exe"), b"client");
    put(&staged_path(&inst, "mc-launcher.exe"), b"new launcher");
    inst
}

#[test]
fn it_waits_for_the_old_launcher_to_exit_then_swaps_and_restarts() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let polls = Cell::new(0);
    // (the old process "exits" after four looks)
    let in_use = |_: &Path| {
        polls.set(polls.get() + 1);
        polls.get() <= 4
    };
    let started = RefCell::new(Vec::new());
    let mut restart = |p: &Path| {
        // (the new launcher is what starts)
        assert_eq!(std::fs::read(p).unwrap(), b"new launcher");
        started.borrow_mut().push(p.to_path_buf());
        // (the new launcher says it is up)
        put(&staging(p.parent().unwrap()).join(STARTED_FILE), b"ok");
        Ok(())
    };
    let mut env = Env { in_use: &in_use, restart: &mut restart, wait: Duration::from_secs(10), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    apply(&inst, "mc-launcher.exe", &sha(b"new launcher"), &mut env).unwrap();
    assert!(polls.get() >= 5, "it looked until the process was gone");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"new launcher");
    assert!(!inst.join("mc-launcher.exe.old").exists(), "the old copy is deleted once the new one runs");
    assert!(!staged_path(&inst, "mc-launcher.exe").exists());
    assert_eq!(started.borrow().as_slice(), [inst.join("mc-launcher.exe")]);
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client", "other files are not touched");
}

#[test]
fn a_launcher_that_never_exits_leaves_everything_as_it_was() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let restarts = Cell::new(0);
    let mut restart = |_: &Path| {
        restarts.set(restarts.get() + 1);
        Ok(())
    };
    let mut env = Env { in_use: &|_| true, restart: &mut restart, wait: Duration::from_millis(30), poll: Duration::from_millis(2), started_wait: Duration::from_millis(20) };
    let e = apply(&inst, "mc-launcher.exe", &sha(b"new launcher"), &mut env).unwrap_err();
    assert!(e.contains("did not close"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher");
    assert!(staged_path(&inst, "mc-launcher.exe").is_file(), "still staged for another try");
    assert_eq!(restarts.get(), 0, "it is still running, nothing to start");
}

#[test]
fn a_staged_file_that_is_not_the_signed_one_is_never_installed() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let started = RefCell::new(Vec::new());
    let mut restart = |p: &Path| {
        started.borrow_mut().push(std::fs::read(p).unwrap());
        Ok(())
    };
    let mut env = Env { in_use: &|_| false, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    let e = apply(&inst, "mc-launcher.exe", &sha(b"something else"), &mut env).unwrap_err();
    assert!(e.contains("not the signed one"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher");
    // (the user closed the launcher for this: the old one comes back)
    assert_eq!(started.borrow().as_slice(), [b"old launcher".to_vec()]);
}

#[test]
fn a_new_launcher_that_does_not_start_is_rolled_back() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let started = RefCell::new(Vec::new());
    let mut restart = |p: &Path| {
        let content = std::fs::read(p).unwrap();
        let first = started.borrow().is_empty();
        started.borrow_mut().push(content);
        if first {
            Err(io::Error::other("not a valid program"))
        } else {
            Ok(())
        }
    };
    let mut env = Env { in_use: &|_| false, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    let e = apply(&inst, "mc-launcher.exe", &sha(b"new launcher"), &mut env).unwrap_err();
    assert!(e.contains("old one is back"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher");
    assert!(!inst.join("mc-launcher.exe.old").exists());
    assert_eq!(started.borrow().as_slice(), [b"new launcher".to_vec(), b"old launcher".to_vec()], "the new one was tried, then the old one started");
}

#[test]
fn a_missing_staged_file_is_an_error_not_a_panic() {
    let d = tempfile::tempdir().unwrap();
    let inst = d.path().join("install");
    put(&inst.join("mc-launcher.exe"), b"old launcher");
    let mut restart = |_: &Path| Ok(());
    let mut env = Env { in_use: &|_| false, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    assert!(apply(&inst, "mc-launcher.exe", &sha(b"x"), &mut env).is_err());
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher");
}

#[test]
fn cleanup_removes_the_helper_and_the_empty_staging_but_keeps_resumable_blobs() {
    let d = tempfile::tempdir().unwrap();
    let inst = d.path().join("install");
    let helper = inst.join(".staging").join(if cfg!(windows) { "launcher-updater.exe" } else { "launcher-updater" });
    put(&helper, b"copy");
    std::fs::create_dir_all(inst.join(".staging/files/sub")).unwrap();
    cleanup(&inst);
    assert!(!inst.join(".staging").exists(), "nothing left: the folder goes");
    put(&helper, b"copy");
    put(&inst.join(".staging/blobs/abc.part"), b"half");
    put(&staged_path(&inst, "mc-launcher.exe"), b"still waiting");
    cleanup(&inst);
    assert!(!helper.exists());
    assert!(inst.join(".staging/blobs/abc.part").is_file());
    assert!(staged_path(&inst, "mc-launcher.exe").is_file(), "a staged launcher that was not installed is kept");
}

#[test]
fn an_elevated_helper_starts_the_new_launcher_through_explorer_and_a_normal_one_directly() {
    let target = Path::new("C:/Program Files/X/mc-launcher.exe");
    let (prog, args) = restart_invocation(target, false);
    assert_eq!((prog.as_path(), args.len()), (target, 0));
    let (prog, args) = restart_invocation(target, true);
    assert_eq!(prog, PathBuf::from("explorer.exe"));
    assert_eq!(args, [target.as_os_str().to_owned()]);
}

#[test]
fn a_new_launcher_that_crashes_at_start_is_rolled_back_and_the_old_one_restarted() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let started = RefCell::new(Vec::new());
    // (the new launcher "starts" but never writes the marker and is not running afterwards)
    let mut restart = |p: &Path| {
        started.borrow_mut().push(std::fs::read(p).unwrap());
        Ok(())
    };
    let mut env = Env { in_use: &|_| false, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(30) };
    let e = apply(&inst, "mc-launcher.exe", &sha(b"new launcher"), &mut env).unwrap_err();
    assert!(e.contains("crashed at start"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher", "the previous launcher is back");
    assert!(!inst.join("mc-launcher.exe.old").exists());
    assert_eq!(started.borrow().as_slice(), [b"new launcher".to_vec(), b"old launcher".to_vec()]);
}

#[test]
fn a_new_launcher_that_still_runs_after_the_grace_is_kept_and_the_helper_deletes_the_rollback_copy() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let polls = Cell::new(0);
    // (the old one exits after the first look; the new one is then "running")
    let in_use = |_: &Path| {
        polls.set(polls.get() + 1);
        polls.get() > 1
    };
    let mut restart = |_: &Path| Ok(());
    let mut env = Env { in_use: &in_use, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    apply(&inst, "mc-launcher.exe", &sha(b"new launcher"), &mut env).unwrap();
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"new launcher");
    assert!(!inst.join("mc-launcher.exe.old").exists(), "the helper deletes it itself: in Program Files the new launcher cannot");
}

#[test]
fn a_new_launcher_that_exits_during_the_grace_is_rolled_back_even_without_the_started_file() {
    // installer audit 2026-11-22, finding 6: a crash after the first 15 s (here: after the first wait) still restores the old launcher
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let polls = Cell::new(0);
    // (old exits after the first look; the new one runs for the started_wait, then is gone)
    let in_use = |_: &Path| {
        polls.set(polls.get() + 1);
        polls.get() > 1 && polls.get() < 4
    };
    let mut restart = |_: &Path| Ok(());
    let mut env = Env { in_use: &in_use, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    let r = apply(&inst, "mc-launcher.exe", &sha(b"new launcher"), &mut env);
    assert!(r.is_err(), "{r:?}");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher", "the old launcher is back");
}

#[test]
fn a_staged_launcher_of_the_record_is_applied_again_unless_it_is_already_running() {
    use mc_update::suite::testing::*;
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    let key = mc_update::ed25519::public_key(&[5; 32]);
    let m = manifest_for("0.7.1", &[("mc-launcher.exe", b"new launcher".as_slice())]);
    let me = inst.join("mc-launcher.exe");
    // no record: nothing is applied from a guess
    assert_eq!(staged_launcher(&inst, "mc-launcher.exe", &me, Some(&key)), None);
    mc_update::suite::write_installed(&inst, &signed(&[5; 32], &m)).unwrap();
    assert_eq!(staged_launcher(&inst, "mc-launcher.exe", &me, Some(&key)), Some(sha(b"new launcher")));
    // the running launcher is already that file: the staged copy is a leftover
    let same = d.path().join("same.exe");
    put(&same, b"new launcher");
    assert_eq!(staged_launcher(&inst, "mc-launcher.exe", &same, Some(&key)), None);
    // a staged file that is not the record's is not applied
    put(&staged_path(&inst, "mc-launcher.exe"), b"tampered");
    assert_eq!(staged_launcher(&inst, "mc-launcher.exe", &me, Some(&key)), None);
}

#[test]
fn the_retry_at_start_is_bounded() {
    let d = tempfile::tempdir().unwrap();
    let inst = setup(d.path());
    for _ in 0..MAX_TRIES {
        assert!(take_try(&inst));
    }
    assert!(!take_try(&inst), "a helper that keeps failing does not loop forever");
    mark_started(&inst);
    assert!(inst.join(".staging").join(STARTED_FILE).is_file());
    assert!(take_try(&inst), "a launcher that came up resets the count");
}
