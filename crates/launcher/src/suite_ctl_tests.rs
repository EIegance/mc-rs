use super::*;
use mc_update::suite::testing::*;
use mc_update::suite::SuiteManifest;
use mc_update::{ed25519, sha};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const SEED: [u8; 32] = [77; 32];

fn key() -> [u8; 32] {
    ed25519::public_key(&SEED)
}

/// A tiny HTTP host on 127.0.0.1 serving a folder laid out like the Server Manager's (`manifest.json`, `manifest.sig`, `files/<sha>`).
struct Host {
    base: String,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Host {
    fn start(dir: PathBuf) -> Host {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let base = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let join = std::thread::spawn(move || {
            while !stop2.load(Ordering::Relaxed) {
                let Ok((mut s, _)) = l.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                }
                match std::fs::read(dir.join(path.trim_start_matches('/'))) {
                    Ok(data) => {
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len());
                        let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&data));
                    }
                    Err(_) => {
                        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });
        Host { base, stop, join: Some(join) }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn put(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

const V1: [(&str, &[u8]); 3] = [("mc-launcher.exe", b"launcher v1"), ("mc-client.exe", b"client v1"), ("old/gone.txt", b"gone soon")];
const V2: [(&str, &[u8]); 3] = [("mc-launcher.exe", b"launcher v2"), ("mc-client.exe", b"client v2 NEW"), ("docs/new.txt", b"new file")];

fn manifest(version: &str, files: &[(&str, &[u8])], notes: &str) -> SuiteManifest {
    let mut m = manifest_for(version, files);
    m.notes = notes.into();
    m
}

fn host_with(dir: &Path, m: &SuiteManifest, files: &[(&str, &[u8])]) -> Host {
    write_host_dir(dir, &SEED, m, files);
    Host::start(dir.to_path_buf())
}

fn install_v1(dir: &Path, record: bool) -> PathBuf {
    let inst = dir.join("install");
    for (p, d) in V1 {
        put(&inst, p, d);
    }
    put(&inst, "data/saves/w/level.dat", b"PRECIOUS");
    if record {
        suite::write_installed(&inst, &signed(&SEED, &manifest("0.6.1", &V1, ""))).unwrap();
    }
    inst
}

#[test]
fn addresses_become_base_urls() {
    assert_eq!(base_url("minecraft.boak.website:25580").unwrap(), "http://minecraft.boak.website:25580");
    assert_eq!(base_url("  localhost:25580/ ").unwrap(), "http://localhost:25580");
    assert_eq!(base_url("http://10.0.0.5:9000").unwrap(), "http://10.0.0.5:9000");
    assert_eq!(base_url("example.org").unwrap(), "http://example.org:25580", "no port: the host's default");
    assert_eq!(base_url("[::1]:25580").unwrap(), "http://[::1]:25580");
    assert!(base_url("").is_err());
    assert!(base_url("   ").is_err());
    assert!(base_url("https://example.org:25580").is_err(), "the host is plain http");
    assert!(base_url("a b:1").is_err());
    assert!(base_url("host:1/path").is_err());
    assert_eq!(base_url(DEFAULT_SOURCE).unwrap(), "http://minecraft.boak.website:25580");
}

#[test]
fn a_source_checkout_is_not_a_suite_install() {
    let d = tempfile::tempdir().unwrap();
    assert!(is_suite_install(d.path()));
    put(d.path(), "Cargo.toml", b"[workspace]");
    assert!(!is_suite_install(d.path()));
}

#[test]
fn the_install_waits_while_another_app_of_the_suite_runs() {
    let d = tempfile::tempdir().unwrap();
    let inst = d.path();
    for (_, stem) in mc_update::suite_update::APPS {
        put(inst, &exe_file(stem), b"exe");
    }
    let none = |_: &Path| false;
    assert!(running_apps(inst, &none).is_empty());
    assert_eq!(blocked_by(&[]), None);
    let studio_and_server = |p: &Path| p.ends_with(exe_file("mc-world-studio")) || p.ends_with(exe_file("mc_serve"));
    let running = running_apps(inst, &studio_and_server);
    assert_eq!(running, ["World Studio", "the dedicated server (mc_serve)"]);
    let text = blocked_by(&running).unwrap();
    assert!(text.contains("World Studio") && text.contains("mc_serve") && text.starts_with("Close "), "{text}");
}

#[test]
fn apps_that_are_not_installed_never_block() {
    let d = tempfile::tempdir().unwrap();
    // (a probe that says "running" for everything still finds nothing: exe_in_use needs the file)
    assert!(running_apps(d.path(), &exe_in_use).is_empty());
}

#[cfg(unix)]
#[test]
fn a_really_running_exe_is_detected_and_freed_when_it_exits() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join(exe_file("mc-client"));
    std::fs::copy("/bin/sleep", &exe).unwrap();
    assert!(!exe_in_use(&exe));
    let mut child = std::process::Command::new(&exe).arg("30").spawn().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(exe_in_use(&exe));
    assert_eq!(running_apps(d.path(), &exe_in_use), ["the game (mc-client)"]);
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!exe_in_use(&exe));
}

#[test]
fn starting_a_missing_app_is_an_error_naming_it() {
    let d = tempfile::tempdir().unwrap();
    let e = start_app(d.path(), SERVER_MANAGER).unwrap_err();
    assert!(e.contains("mc-server-manager"), "{e}");
}

#[test]
fn a_newer_suite_is_offered_with_its_notes_and_size() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "Faster chunks\nNew launcher");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let c = check(&inst, &base_url(&host.base).unwrap(), Some(&key()), false).unwrap();
    let Check::Available(a) = c else { panic!("expected an update, got {c:?}") };
    assert_eq!(a.version, "0.6.2");
    assert_eq!(a.notes, "Faster chunks\nNew launcher");
    assert_eq!(a.changed, 3, "launcher, client and the new doc");
    assert_eq!(a.removed, 1, "old/gone.txt is in the record");
    assert_eq!(a.download_bytes, (b"launcher v2".len() + b"client v2 NEW".len() + b"new file".len()) as u64);
}

#[test]
fn the_same_suite_is_up_to_date_cheaply_and_fully() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m1 = manifest("0.6.1", &V1, "");
    let host = host_with(&d.path().join("host"), &m1, &V1);
    let base = base_url(&host.base).unwrap();
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::UpToDate { version, .. } if version == "0.6.1"));
    assert!(matches!(check(&inst, &base, Some(&key()), true).unwrap(), Check::UpToDate { .. }));
    // a damaged file: the cheap check trusts the record, "Check now" (full) finds it
    put(&inst, "mc-client.exe", b"client v1 broken");
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::UpToDate { .. }));
    assert!(matches!(check(&inst, &base, Some(&key()), true).unwrap(), Check::Available(a) if a.changed == 1));
}

/// Audit 2026-11-27 #5: an antivirus program removed a program; the record still equals the host's manifest, so the cheap check said "up to date".
#[test]
fn the_cheap_check_reports_a_missing_program_as_an_update_to_fetch() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m1 = manifest("0.6.1", &V1, "");
    let host = host_with(&d.path().join("host"), &m1, &V1);
    let base = base_url(&host.base).unwrap();
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::UpToDate { .. }));
    std::fs::remove_file(inst.join("mc-client.exe")).unwrap();
    match check(&inst, &base, Some(&key()), false).unwrap() {
        Check::Available(a) => assert_eq!((a.changed, a.removed), (1, 0), "just the removed file"),
        other => panic!("{other:?}"),
    }
    // restored: up to date again
    put(&inst, "mc-client.exe", b"client v1");
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::UpToDate { .. }));
}

#[test]
fn an_install_without_a_record_gets_one_when_it_is_exactly_the_hosts_suite() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), false);
    let m1 = manifest("0.6.1", &V1, "");
    let host = host_with(&d.path().join("host"), &m1, &V1);
    let base = base_url(&host.base).unwrap();
    assert!(suite::read_installed(&inst, Some(&key())).is_none());
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::UpToDate { .. }));
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.1");
}

#[test]
fn an_unsigned_or_unreachable_host_and_a_keyless_build_are_errors_not_updates() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let other = ed25519::public_key(&[1; 32]);
    assert!(check(&inst, &base, Some(&other), false).is_err(), "signed by someone else");
    assert!(check(&inst, &base, None, false).is_err(), "a build without a key takes nothing");
    drop(host);
    assert!(check(&inst, &base, Some(&key()), false).is_err(), "nobody listening");
}

#[test]
fn the_update_installs_writes_the_record_and_stages_the_launcher() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "n");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let Check::Available(a) = check(&inst, &base, Some(&key()), false).unwrap() else { panic!() };
    let mut last = None;
    let out = run_update(&inst, &|_| false, &base, &a, Some(&key()), Some("mc-launcher.exe"), &AtomicBool::new(false), &mut |p| last = Some(p.clone())).unwrap();
    assert!(last.is_some());
    assert!(out.launcher_staged);
    assert_eq!(out.report.deferred, ["mc-launcher.exe"]);
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
    assert_eq!(std::fs::read(inst.join("docs/new.txt")).unwrap(), b"new file");
    assert!(!inst.join("old/gone.txt").exists(), "the record said it was ours");
    assert_eq!(std::fs::read(inst.join("data/saves/w/level.dat")).unwrap(), b"PRECIOUS");
    assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"launcher v1", "the running launcher is not overwritten");
    // the record is the new manifest
    let rec = suite::read_installed(&inst, Some(&key())).unwrap();
    assert_eq!(rec.manifest.version, "0.6.2");
    assert_eq!(rec.manifest_bytes, a.verified.manifest_bytes);
    // the self-update step finishes the job
    let sha_new = sha::hex(&sha::sha256(b"launcher v2"));
    let started = std::cell::RefCell::new(Vec::new());
    let mut restart = |p: &Path| {
        started.borrow_mut().push(std::fs::read(p).unwrap());
        put(&inst, ".staging/launcher-started.ok", b"ok");
        Ok(())
    };
    let mut env = crate::self_update::Env { in_use: &|_| false, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    crate::self_update::apply(&inst, "mc-launcher.exe", &sha_new, &mut env).unwrap();
    assert_eq!(started.borrow().as_slice(), [b"launcher v2".to_vec()]);
    // and the next check finds nothing to do
    assert!(matches!(check(&inst, &base, Some(&key()), true).unwrap(), Check::UpToDate { .. }));
}

#[test]
fn nothing_is_installed_while_another_app_runs() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let Check::Available(a) = check(&inst, &base, Some(&key()), false).unwrap() else { panic!() };
    put(&inst, &exe_file("mc-world-studio"), b"studio");
    let running = |p: &Path| p.ends_with(exe_file("mc-world-studio"));
    let e = run_update(&inst, &running, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert!(e.contains("World Studio"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1", "untouched");
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.1", "no new record");
    // closed: it goes through
    run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
}

#[test]
fn a_first_install_into_a_folder_without_a_record_writes_one_and_deletes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), false);
    put(&inst, "my-notes.txt", b"mine");
    let m2 = manifest("0.6.2", &V2, "");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let Check::Available(a) = check(&inst, &base, Some(&key()), false).unwrap() else { panic!() };
    assert_eq!(a.removed, 0);
    run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert!(inst.join("old/gone.txt").exists() && inst.join("my-notes.txt").exists());
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.2");
}

#[test]
fn a_source_checkout_is_never_updated() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    put(&inst, "Cargo.toml", b"[workspace]");
    let m2 = manifest("0.6.2", &V2, "");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let Check::Available(a) = check(&inst, &base, Some(&key()), false).unwrap() else { panic!() };
    assert!(run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).is_err());
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1");
}

#[test]
fn sizes_read_like_a_download_dialog() {
    assert_eq!(size_text(0), "0 B");
    assert_eq!(size_text(1023), "1023 B");
    assert_eq!(size_text(1536), "1.5 KB");
    assert_eq!(size_text(200 << 20), "200.0 MB");
}

// ---- INST polish: the elevated update step of a Program Files install (elevated_update.rs) ----

#[test]
fn the_elevated_step_installs_like_the_normal_path_and_starts_the_helper_for_a_new_launcher() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "n");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let mut helper_calls: Vec<(String, String)> = Vec::new();
    let staged = crate::elevated_update::elevated_inner(&inst, &base, Some(&key()), Some("mc-launcher.exe"), &mut |rel, sha| {
        helper_calls.push((rel.to_string(), sha.to_string()));
        Ok(())
    })
    .unwrap();
    assert!(staged, "the launcher's own file changed: the helper must run");
    assert_eq!(helper_calls, [("mc-launcher.exe".to_string(), sha::hex(&sha::sha256(b"launcher v2")))]);
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
    assert_eq!(std::fs::read(inst.join("data/saves/w/level.dat")).unwrap(), b"PRECIOUS");
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.2", "the record is written by the elevated step");
    // the helper (here: the test) swaps the staged launcher in; then nothing is left to do and no helper starts
    let sha_new = sha::hex(&sha::sha256(b"launcher v2"));
    let mut restart = |_: &Path| {
        put(&inst, ".staging/launcher-started.ok", b"ok");
        Ok(())
    };
    let mut env = crate::self_update::Env { in_use: &|_| false, restart: &mut restart, wait: Duration::from_secs(1), poll: Duration::from_millis(1), started_wait: Duration::from_millis(20) };
    crate::self_update::apply(&inst, "mc-launcher.exe", &sha_new, &mut env).unwrap();
    let again = crate::elevated_update::elevated_inner(&inst, &base, Some(&key()), Some("mc-launcher.exe"), &mut |_, _| panic!("no helper for an up-to-date install"));
    assert_eq!(again, Ok(false));
}

#[test]
fn the_elevated_step_without_a_launcher_change_starts_no_helper_and_refuses_bad_input() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    // the launcher file is the same in both versions
    let v2: [(&str, &[u8]); 3] = [("mc-launcher.exe", b"launcher v1"), ("mc-client.exe", b"client v2 NEW"), ("old/gone.txt", b"gone soon")];
    let m2 = manifest("0.6.2", &v2, "");
    let host = host_with(&d.path().join("host"), &m2, &v2);
    let base = base_url(&host.base).unwrap();
    let no_helper = &mut |_: &str, _: &str| -> Result<(), String> { panic!("no helper") };
    // a build without a key, a host signed by someone else: errors with a reason, nothing touched
    let inst2 = install_v1(&d.path().join("two"), true);
    assert!(crate::elevated_update::elevated_inner(&inst2, &base, None, None, no_helper).unwrap_err().contains("no update key"));
    let other = ed25519::public_key(&[1; 32]);
    assert!(crate::elevated_update::elevated_inner(&inst2, &base, Some(&other), None, no_helper).is_err());
    assert_eq!(std::fs::read(inst2.join("mc-client.exe")).unwrap(), b"client v1");
    assert_eq!(crate::elevated_update::elevated_inner(&inst, &base, Some(&key()), Some("mc-launcher.exe"), no_helper), Ok(false));
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
    drop(host);
    assert!(crate::elevated_update::elevated_inner(&inst2, &base, Some(&key()), None, no_helper).is_err(), "nobody listening");
    // a helper that cannot start is reported (the files are in; a second try finishes the launcher)
    let host2 = host_with(&d.path().join("host2"), &manifest("0.6.3", &V2, ""), &V2);
    let base2 = base_url(&host2.base).unwrap();
    let e = crate::elevated_update::elevated_inner(&inst2, &base2, Some(&key()), Some("mc-launcher.exe"), &mut |_, _| Err("no copy".into())).unwrap_err();
    assert!(e.contains("could not replace itself") && e.contains("no copy"), "{e}");
}

// ---- update audit 2026-11-11, finding 4: rollback ----

/// An installed record `at` sequence 200, and a host serving an older signed manifest (sequence 100, the one an attacker replays).
fn rollback_setup(d: &Path, host_version: &str, host_seq: u64, record_seq: u64) -> (PathBuf, Host) {
    let inst = d.join("install");
    for (p, data) in V2 {
        put(&inst, p, data);
    }
    let mut rec = manifest("0.6.5", &V2, "");
    rec.sequence = record_seq;
    suite::write_installed(&inst, &signed(&SEED, &rec)).unwrap();
    let mut old = manifest(host_version, &V1, "old build");
    old.sequence = host_seq;
    (inst, host_with(&d.join("host"), &old, &V1))
}

#[test]
fn an_older_signed_manifest_is_not_an_update_and_is_not_installed() {
    let d = tempfile::tempdir().unwrap();
    let (inst, host) = rollback_setup(d.path(), "0.6.4", 100, 200);
    let base = base_url(&host.base).unwrap();
    for full in [false, true] {
        let c = check(&inst, &base, Some(&key()), full).unwrap();
        let Check::Older(a) = c else { panic!("an older build is not an update: {c:?}") };
        assert!(a.downgrade && a.version == "0.6.4");
    }
    // even when the caller hands the older build to run_update as a plain update, the engine refuses it (the files stay)
    let Check::Older(mut a) = check(&inst, &base, Some(&key()), true).unwrap() else { panic!() };
    a.downgrade = false;
    let e = run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert!(e.contains("older than the installed"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.5");
}

#[test]
fn an_older_build_installs_only_when_the_user_asked_for_it() {
    let d = tempfile::tempdir().unwrap();
    let (inst, host) = rollback_setup(d.path(), "0.6.4", 100, 200);
    let base = base_url(&host.base).unwrap();
    let Check::Older(a) = check(&inst, &base, Some(&key()), true).unwrap() else { panic!() };
    run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1");
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.4");
}

#[test]
fn the_same_build_and_newer_builds_still_update_and_repair_as_before() {
    let d = tempfile::tempdir().unwrap();
    // a newer sequence (also over a legacy record without one) is an update
    let (inst, host) = rollback_setup(d.path(), "0.6.6", 300, 200);
    let base = base_url(&host.base).unwrap();
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::Available(a) if !a.downgrade));
    drop(host);
    let d2 = tempfile::tempdir().unwrap();
    let (inst2, host2) = rollback_setup(d2.path(), "0.6.6", 5, 0);
    assert!(matches!(check(&inst2, &base_url(&host2.base).unwrap(), Some(&key()), false).unwrap(), Check::Available(_)), "sequenced beats legacy");
    // the very same manifest as the record: up to date, and a damaged file is repaired (an equal manifest is not a downgrade)
    let d3 = tempfile::tempdir().unwrap();
    let inst3 = install_v1(d3.path(), true);
    let host3 = host_with(&d3.path().join("host"), &manifest("0.6.1", &V1, ""), &V1);
    let base3 = base_url(&host3.base).unwrap();
    put(&inst3, "mc-client.exe", b"client v1 broken");
    assert!(matches!(check(&inst3, &base3, Some(&key()), true).unwrap(), Check::Available(a) if a.changed == 1 && !a.downgrade));
}

#[test]
fn a_replayed_legacy_manifest_without_a_sequence_is_older_than_a_sequenced_record() {
    let d = tempfile::tempdir().unwrap();
    let (inst, host) = rollback_setup(d.path(), "0.6.9", 0, 200);
    assert!(matches!(check(&inst, &base_url(&host.base).unwrap(), Some(&key()), true).unwrap(), Check::Older(_)));
}

#[test]
fn the_elevated_step_refuses_an_older_build_unless_it_was_requested() {
    let d = tempfile::tempdir().unwrap();
    let (inst, host) = rollback_setup(d.path(), "0.6.4", 100, 200);
    let base = base_url(&host.base).unwrap();
    let e = crate::elevated_update::elevated_inner(&inst, &base, Some(&key()), None, &mut |_, _| panic!("no helper")).unwrap_err();
    assert!(e.contains("older"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
    let ok = crate::elevated_update::elevated_inner_with(&inst, &base, Some(&key()), None, &crate::elevated_update::Approved { allow_downgrade: true, manifest_sha256: None }, &mut |_, _| panic!("no helper"));
    assert_eq!(ok, Ok(false));
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1");
}

#[test]
fn the_elevated_step_installs_only_the_manifest_the_user_approved() {
    use crate::elevated_update::{elevated_inner_with, Approved};
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "n");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    // the user approved some other manifest (the host changed its build in between): nothing is touched
    let wrong = Approved { allow_downgrade: false, manifest_sha256: Some("00".repeat(32)) };
    let e = elevated_inner_with(&inst, &base, Some(&key()), None, &wrong, &mut |_, _| panic!("no helper")).unwrap_err();
    assert!(e.contains("changed"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1");
    // the approval of exactly this manifest installs it
    let Check::Available(a) = check(&inst, &base, Some(&key()), true).unwrap() else { panic!() };
    let right = Approved::of(&a);
    assert!(right.manifest_sha256.is_some() && !right.allow_downgrade);
    assert_eq!(elevated_inner_with(&inst, &base, Some(&key()), None, &right, &mut |_, _| panic!("no helper")), Ok(false));
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
}

/// Update audit 2026-11-15, finding 4: an install in Program Files refuses a normal user "access denied" for every executable, running or not.
#[test]
fn only_a_sharing_violation_means_the_program_runs() {
    #[cfg(windows)]
    {
        assert!(mc_update::swap::is_busy_error(&std::io::Error::from_raw_os_error(32)), "ERROR_SHARING_VIOLATION");
        assert!(!mc_update::swap::is_busy_error(&std::io::Error::from_raw_os_error(5)), "ERROR_ACCESS_DENIED says nothing");
    }
    #[cfg(not(windows))]
    {
        assert!(mc_update::swap::is_busy_error(&std::io::Error::from_raw_os_error(26)), "ETXTBSY");
        assert!(!mc_update::swap::is_busy_error(&std::io::Error::from_raw_os_error(13)), "EACCES says nothing");
    }
    assert!(!mc_update::swap::is_busy_error(&std::io::Error::other("x")));
    let d = tempfile::tempdir().unwrap();
    assert!(!exe_in_use(&d.path().join("missing.exe")));
    std::fs::write(d.path().join("idle.exe"), b"x").unwrap();
    assert!(!exe_in_use(&d.path().join("idle.exe")), "a file nobody runs is writable");
}

#[test]
fn an_app_started_during_the_download_blocks_the_swap_of_the_launchers_update() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let Check::Available(a) = check(&inst, &base, Some(&key()), false).unwrap() else { panic!() };
    put(&inst, &exe_file("mc-world-studio"), b"studio");
    // (nothing runs at the start-of-update check, which looks at every app once; World Studio is started after it)
    let looks = std::cell::Cell::new(0);
    let studio_later = |p: &Path| {
        looks.set(looks.get() + 1);
        looks.get() > mc_update::suite_update::APPS.len() && p.ends_with(exe_file("mc-world-studio"))
    };
    let e = run_update(&inst, &studio_later, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert!(e.contains("World Studio") && e.starts_with("Close "), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1", "nothing was swapped");
    assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "0.6.1");
}

#[test]
fn a_second_launcher_cannot_update_while_the_first_holds_the_lock() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m2 = manifest("0.6.2", &V2, "");
    let host = host_with(&d.path().join("host"), &m2, &V2);
    let base = base_url(&host.base).unwrap();
    let Check::Available(a) = check(&inst, &base, Some(&key()), false).unwrap() else { panic!() };
    let first = suite_update::UpdateLock::acquire(&inst).unwrap();
    let e = run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert!(e.contains("already running"), "{e}");
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1");
    drop(first);
    run_update(&inst, &|_| false, &base, &a, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap();
}

#[test]
fn files_a_server_update_replaced_can_be_restored_from_the_suite() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m1 = manifest("0.6.1", &V1, "");
    let host = host_with(&d.path().join("host"), &m1, &V1);
    let base = base_url(&host.base).unwrap();
    // a server-offered bundle put a newer client in
    put(&inst, "mc-client.exe", b"client from a server bundle");
    put(&inst, "bundle-applied.txt", format!("mc-client.exe {}
", sha::hex(&sha::sha256(b"client from a server bundle"))).as_bytes());
    // (cheap check: trusts the record; the full check hides the file as "not damaged" but offers to restore it)
    assert!(matches!(check(&inst, &base, Some(&key()), false).unwrap(), Check::UpToDate { restore: None, .. }));
    let Check::UpToDate { restore: Some(r), .. } = check(&inst, &base, Some(&key()), true).unwrap() else { panic!("no restore offered") };
    assert_eq!((r.changed, r.removed, r.downgrade), (1, 0, false));
    assert_eq!(r.download_bytes, b"client v1".len() as u64);
    run_update(&inst, &|_| false, &base, &r, Some(&key()), None, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1", "the suite's own file is back");
    // a clean install offers nothing
    assert!(matches!(check(&inst, &base, Some(&key()), true).unwrap(), Check::UpToDate { restore: None, .. }));
}

#[test]
fn a_launcher_that_is_not_the_manifests_is_not_up_to_date_even_with_a_matching_record() {
    let d = tempfile::tempdir().unwrap();
    let inst = install_v1(d.path(), true);
    let m1 = manifest("0.6.1", &V1, "");
    assert!(launcher_file_current(&inst, &m1.clone(), Some("mc-launcher.exe")), "the file is the manifest's");
    put(&inst, "mc-launcher.exe", b"launcher from before the failed self-update");
    assert!(!launcher_file_current(&inst, &m1, Some("mc-launcher.exe")), "the record says new, the file is old: not current");
    assert!(launcher_file_current(&inst, &m1, None), "a launcher outside the install folder is not judged");
    assert!(launcher_file_current(&inst, &m1, Some("not-in-the-manifest.exe")));
}
