//! "Add client update..." of the Files tab (SRV-UPDATE): copies a signed client update bundle (`.mcu`, made by `package_personal.py`) into the
//! server's `updates/` folder, after checking that it is signed by the key this program trusts. The server (extension `serve-client-updates`)
//! offers the newest bundle there to Rust clients that are too old for it; it looks at the folder again every half minute, no restart needed.

use mc_update::announce::clean_version;
use mc_update::bundle;
use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::bundle::testing::good_bundle;
    use mc_update::ed25519;

    const SEED: [u8; 32] = [71; 32];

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
