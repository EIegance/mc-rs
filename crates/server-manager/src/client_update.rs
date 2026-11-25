//! "Add client update..." of the Files tab (SRV-UPDATE): copies a signed client update bundle (`.mcu`, made by `package_personal.py`) into the
//! server's `updates/` folder, after checking that it is signed by the key this program trusts. The server (extension `serve-client-updates`)
//! offers the newest bundle there to Rust clients that are too old for it; it looks at the folder again every half minute, no restart needed.

use mc_update::announce::clean_version;
use mc_update::bundle;
use mc_update::server::{read_downloads, Offer, UpdateServer};
use std::path::Path;
use std::sync::Arc;

/// The server (as `mc_serve` builds it) for a profile folder: its own `updates/` folder and the one of the install the manager runs from.
pub fn update_server(server_dir: &Path, install_dir: Option<&Path>) -> Arc<UpdateServer> {
    let mut u = UpdateServer::new(server_dir.join(mc_update::server::FOLDER), mc_update::COMPAT, mc_update::embedded_pubkey());
    if let Some(i) = install_dir {
        u = u.with_install_dir(i.join(mc_update::server::FOLDER));
    }
    u
}

/// What the card on the profile's main page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardInfo {
    /// `serve-client-updates` (default on).
    pub enabled: bool,
    /// This build has an update key (a dev build serves nothing).
    pub keyed: bool,
    pub offer: Option<Offer>,
    /// Completed downloads of the offered version.
    pub updated: u64,
}

pub fn card_info(srv: &UpdateServer, enabled: bool, keyed: bool) -> CardInfo {
    // (the manager looks at the folders itself: the server's own check is the same code)
    srv.refresh();
    let offer = if keyed { srv.offer() } else { None };
    let updated = offer.as_ref().map_or(0, |o| read_downloads(srv.dir()).get(&o.version).copied().unwrap_or(0));
    CardInfo { enabled, keyed, offer, updated }
}

/// "Client update: offering v0.6.23 (from this install) - 3 players updated".
pub fn card_text(c: &CardInfo) -> String {
    if !c.keyed {
        return "Client update: this build has no update key, so nothing can be offered.".into();
    }
    match (&c.offer, c.enabled) {
        (None, true) => "Client update: nothing to offer yet (a new build's zip brings one, or use Add client update...).".into(),
        (None, false) => "Client update: off.".into(),
        (Some(o), enabled) => {
            let from = if o.from_install { "from this install" } else { "added by hand" };
            let who = match c.updated {
                0 => "no player has updated yet".to_string(),
                1 => "1 player updated".to_string(),
                n => format!("{n} players updated"),
            };
            if enabled {
                format!("Client update: offering v{} ({from}) - {who}", o.version)
            } else {
                format!("Client update: off (would offer v{}, {from}) - {who}", o.version)
            }
        }
    }
}

/// The value of `serve-client-updates` in the file (absent: the default, on).
pub fn serving(value: Option<&str>) -> bool {
    value.is_none_or(|v| !v.trim().eq_ignore_ascii_case("false"))
}

/// Copies the bundle `src` into `<server dir>/updates/` under a name made from its version and commit; returns the line to show.
pub fn add_client_update(server_dir: &Path, src: &Path, pubkey: Option<&[u8; 32]>) -> Result<String, String> {
    if src.extension().is_none_or(|e| !e.eq_ignore_ascii_case("mcu")) {
        return Err("That is not a client update (.mcu).".into());
    }
    let len = std::fs::metadata(src).map_err(|e| e.to_string())?.len();
    if len > mc_update::MAX_BUNDLE_BYTES {
        return Err(format!("The update is {} MB; the limit is {} MB.", len >> 20, mc_update::MAX_BUNDLE_BYTES >> 20));
    }
    let v = bundle::open_verified(src, pubkey).map_err(|e| format!("Not added: {e}."))?;
    let m = &v.manifest;
    let commit: String = m.commit.chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect();
    let name = format!("update-{}-{}.mcu", clean_version(&m.version), commit);
    let dir = server_dir.join(mc_update::server::FOLDER);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.part"));
    std::fs::copy(src, &tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())?;
    Ok(format!("Added {name}: v{} (compat {}, {} MB). Clients that are too old are offered it when they join.", m.version, m.compat, len.div_ceil(1 << 20).max(1)))
}

/// "Clear old updates" for the install's `updates/` folder: the signed `.mcu` bundles; the one the server offers (the newest by (compat, version),
/// like `UpdateServer::best`) and the one before it in that order are kept. Only bundles that verify with this program's key are candidates: any
/// other file in the folder is left alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BundleClear {
    /// The bundle file kept: the one on offer ("" when there are at most two signed bundles).
    pub kept: String,
    /// The bundle file kept besides it: the one before it ("" when there is none).
    pub previous: String,
    /// Bundle files to delete, with their bytes (sorted by name).
    pub files: Vec<(String, u64)>,
}

impl BundleClear {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|(_, b)| b).sum()
    }
}

pub fn plan_clear_bundles(dir: &Path, pubkey: Option<&[u8; 32]>) -> BundleClear {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return BundleClear::default();
    };
    // the server's order (`UpdateServer::best`): compat, then version, then the newer file; the name makes it deterministic
    type Key = (u32, (u32, u32, u32), std::time::SystemTime, String);
    let mut found: Vec<(Key, u64)> = rd
        .flatten()
        .filter(|e| e.path().is_file() && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("mcu")))
        .filter_map(|e| {
            let v = bundle::open_verified(&e.path(), pubkey).ok()?;
            let meta = e.metadata().ok()?;
            let key = (v.manifest.compat, mc_update::server::version_tuple(&v.manifest.version), meta.modified().unwrap_or(std::time::UNIX_EPOCH), e.file_name().to_string_lossy().into_owned());
            Some((key, meta.len()))
        })
        .collect();
    if found.len() < 3 {
        return BundleClear::default();
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let kept = found[0].0 .3.clone();
    let previous = found[1].0 .3.clone();
    let mut files: Vec<(String, u64)> = found.into_iter().skip(2).map(|(k, s)| (k.3, s)).collect();
    files.sort();
    BundleClear { kept, previous, files }
}

/// Applies a plan from [`plan_clear_bundles`]; refuses when the folder changed since. Returns the bytes freed.
pub fn clear_bundles(dir: &Path, plan: &BundleClear, pubkey: Option<&[u8; 32]>) -> Result<u64, String> {
    if plan.is_empty() {
        return Ok(0);
    }
    if plan_clear_bundles(dir, pubkey) != *plan {
        return Err("The client updates changed since the list was made. Open Clear old updates again.".into());
    }
    let (mut freed, mut failed) = (0u64, 0usize);
    for (name, size) in &plan.files {
        if *name == plan.kept || *name == plan.previous || name.contains(['/', '\\']) {
            continue;
        }
        match std::fs::remove_file(dir.join(name)) {
            Ok(()) => freed += size,
            Err(_) => failed += 1,
        }
    }
    if failed > 0 {
        return Err(format!("{failed} client update files could not be deleted (the kept ones are {} and {}).", plan.kept, plan.previous));
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::bundle::testing::good_bundle;
    use mc_update::ed25519;

    const SEED: [u8; 32] = [71; 32];

    #[test]
    fn clearing_the_bundles_keeps_the_live_and_the_previous_one_and_leaves_foreign_files() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("updates");
        std::fs::create_dir_all(&dir).unwrap();
        good_bundle(&dir.join("client-0.6.23.mcu"), &SEED, "0.6.23", 2);
        good_bundle(&dir.join("update-0.7.1-abcd1234.mcu"), &SEED, "0.7.1", 2);
        good_bundle(&dir.join("update-0.6.30-abcd1234.mcu"), &SEED, "0.6.30", 2);
        // signed by another key, not ours: left alone; and a note
        good_bundle(&dir.join("foreign.mcu"), &[9; 32], "9.9.9", 2);
        std::fs::write(dir.join("notes.txt"), b"keep").unwrap();
        let pk = ed25519::public_key(&SEED);
        let plan = plan_clear_bundles(&dir, Some(&pk));
        assert_eq!((plan.kept.as_str(), plan.previous.as_str()), ("update-0.7.1-abcd1234.mcu", "update-0.6.30-abcd1234.mcu"), "0.7.1 is newer than 0.6.30 by number");
        assert_eq!(plan.files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["client-0.6.23.mcu"]);
        let freed = clear_bundles(&dir, &plan, Some(&pk)).unwrap();
        assert!(freed > 0 && freed == plan.bytes());
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["foreign.mcu", "notes.txt", "update-0.6.30-abcd1234.mcu", "update-0.7.1-abcd1234.mcu"]);
        assert!(plan_clear_bundles(&dir, Some(&pk)).is_empty(), "nothing left to clear");
        // with no key this build trusts nothing: nothing is planned
        assert!(plan_clear_bundles(&dir, None).is_empty());
    }

    /// The server offers the newest by (compat, version): a higher compat with a lower version number is the live bundle and must not be cleared.
    #[test]
    fn the_bundle_on_offer_is_never_cleared_even_when_its_version_number_is_lower() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("updates");
        std::fs::create_dir_all(&dir).unwrap();
        let pk = ed25519::public_key(&SEED);
        good_bundle(&dir.join("live.mcu"), &SEED, "0.6.30", 3);
        good_bundle(&dir.join("big-number.mcu"), &SEED, "0.7.1", 2);
        good_bundle(&dir.join("older.mcu"), &SEED, "0.7.0", 2);
        good_bundle(&dir.join("oldest.mcu"), &SEED, "0.6.1", 2);
        let srv = mc_update::server::UpdateServer::new(dir.clone(), 2, Some(pk));
        let on_offer = srv.offer().unwrap().file_name;
        assert_eq!(on_offer, "live.mcu", "the server offers the higher compat");
        let plan = plan_clear_bundles(&dir, Some(&pk));
        assert_eq!((plan.kept.as_str(), plan.previous.as_str()), ("live.mcu", "big-number.mcu"));
        assert_eq!(plan.files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["older.mcu", "oldest.mcu"]);
        clear_bundles(&dir, &plan, Some(&pk)).unwrap();
        assert!(dir.join("live.mcu").is_file() && dir.join("big-number.mcu").is_file());
        assert!(!dir.join("older.mcu").exists() && !dir.join("oldest.mcu").exists());
        let srv = mc_update::server::UpdateServer::new(dir.clone(), 2, Some(pk));
        assert_eq!(srv.offer().unwrap().file_name, on_offer, "the offer did not change");
    }

    #[test]
    fn one_signed_bundle_clears_nothing_and_a_changed_folder_refuses() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("updates");
        std::fs::create_dir_all(&dir).unwrap();
        let pk = ed25519::public_key(&SEED);
        good_bundle(&dir.join("only.mcu"), &SEED, "0.7.1", 2);
        assert!(plan_clear_bundles(&dir, Some(&pk)).is_empty());
        good_bundle(&dir.join("older.mcu"), &SEED, "0.6.1", 2);
        assert!(plan_clear_bundles(&dir, Some(&pk)).is_empty(), "the live one and the one before it are both kept");
        good_bundle(&dir.join("oldest.mcu"), &SEED, "0.5.1", 2);
        let plan = plan_clear_bundles(&dir, Some(&pk));
        assert_eq!(plan.files.len(), 1);
        good_bundle(&dir.join("newer.mcu"), &SEED, "0.8.0", 2);
        assert!(clear_bundles(&dir, &plan, Some(&pk)).unwrap_err().contains("changed since"));
        assert!(dir.join("older.mcu").is_file() && dir.join("only.mcu").is_file(), "the refused clear deleted nothing");
        assert!(clear_bundles(&d.path().join("missing"), &BundleClear::default(), Some(&pk)).unwrap() == 0);
    }

    #[test]
    fn a_signed_bundle_is_copied_into_the_updates_folder() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("anything.mcu");
        good_bundle(&src, &SEED, "0.7.1", 2);
        let server = d.path().join("server");
        let pk = ed25519::public_key(&SEED);
        let msg = add_client_update(&server, &src, Some(&pk)).unwrap();
        assert!(msg.contains("v0.7.1") && msg.contains("compat 2"), "{msg}");
        let copy = server.join("updates").join("update-0.7.1-abcd1234.mcu");
        assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&src).unwrap());
        assert!(std::fs::read_dir(server.join("updates")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part")));
    }

    #[test]
    fn the_card_shows_the_offer_its_source_and_the_players_updated() {
        let d = tempfile::tempdir().unwrap();
        let install = d.path().join("app");
        let server = d.path().join("servers").join("a");
        std::fs::create_dir_all(install.join("updates")).unwrap();
        good_bundle(&install.join("updates").join("client-0.6.23.mcu"), &SEED, "0.6.23", 1);
        let srv = UpdateServer::new(server.join("updates"), 1, Some(ed25519::public_key(&SEED))).with_install_dir(install.join("updates"));
        let c = card_info(&srv, true, true);
        assert_eq!(card_text(&c), "Client update: offering v0.6.23 (from this install) - no player has updated yet");
        srv.record_download("0.6.23");
        srv.record_download("0.6.23");
        srv.record_download("0.6.23");
        srv.record_download("0.6.1");
        assert_eq!(card_text(&card_info(&srv, true, true)), "Client update: offering v0.6.23 (from this install) - 3 players updated");
        assert!(card_text(&card_info(&srv, false, true)).starts_with("Client update: off (would offer v0.6.23"));
        let own = d.path().join("hand.mcu");
        good_bundle(&own, &SEED, "0.6.30", 1);
        add_client_update(&server, &own, Some(&ed25519::public_key(&SEED))).unwrap();
        let t = card_text(&card_info(&srv, true, true));
        assert!(t.contains("v0.6.30 (added by hand)") && t.contains("no player has updated yet"), "{t}");
        assert!(card_text(&card_info(&srv, true, false)).contains("no update key"));
    }

    #[test]
    fn an_empty_install_and_server_folder_offer_nothing_and_the_switch_reads_the_file() {
        let d = tempfile::tempdir().unwrap();
        let srv = update_server(&d.path().join("s"), Some(&d.path().join("app")));
        let c = card_info(&srv, true, true);
        assert_eq!(c.offer, None);
        assert!(card_text(&c).contains("nothing to offer"));
        assert!(serving(None) && serving(Some("true")) && !serving(Some("false")) && !serving(Some(" FALSE ")));
    }

    #[test]
    fn an_unsigned_or_foreign_or_misnamed_file_is_not_added() {
        let d = tempfile::tempdir().unwrap();
        let server = d.path().join("server");
        let src = d.path().join("u.mcu");
        good_bundle(&src, &SEED, "0.7.1", 2);
        let other = ed25519::public_key(&[72; 32]);
        assert!(add_client_update(&server, &src, Some(&other)).unwrap_err().contains("not signed"));
        assert!(add_client_update(&server, &src, None).unwrap_err().contains("no update key"), "a build without a key adds nothing");
        let junk = d.path().join("junk.mcu");
        std::fs::write(&junk, b"not a zip").unwrap();
        assert!(add_client_update(&server, &junk, Some(&ed25519::public_key(&SEED))).is_err());
        let zip = d.path().join("pack.zip");
        std::fs::write(&zip, b"x").unwrap();
        assert!(add_client_update(&server, &zip, None).unwrap_err().contains(".mcu"));
        assert!(!server.join("updates").exists(), "nothing was created");
    }
}
