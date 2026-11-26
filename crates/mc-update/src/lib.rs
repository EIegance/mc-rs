//! SRV-UPDATE: a Rust client that is too old for a server updates itself from that server, through the server's own IP and port.
//! Design: `docs/extensions/server-updates.md`.
//!
//! - [`build_stamp`]: WORLD-STAMP, the build version a world was saved by and the warning for a world from a newer build.
//! - [`bundle`]: the signed update bundle (`.mcu`, a zip of the manifest, its ed25519 signature and our own binaries), its checks and the staging.
//! - [`ed25519`], [`sha`]: the signature check and the hashes, no dependencies.
//! - [`announce`]: the fields the server adds to its server-list answer (compat, version, size, bundle hash).
//! - [`probe`]: asking a server (the server-list ping) whether it offers an update; [`job`]: the player's download, check and hand-over to the
//!   updater, shared by the game and the launcher.
//! - [`proto`]: the pre-login download request on the game port (resumable by offset) and the client's download.
//! - [`server`]: the server's side: the `updates/` folder, the newest signed bundle, the per-IP limits.
//! - [`suite`], [`suite_update`]: INST-1, the signed manifest of the whole installed suite and the delta update from a host (`/files/<sha256>`).
//! - [`sysutil`]: absolute paths of the system tools and the safe DLL search rule, for the elevated programs (update audit 2026-11-11).
//! - [`swap`]: the file swap with rollback, and the updater's main (the launcher runs it with `--apply-update`).
//!
//! The one rule that makes all of this safe: **a bundle is accepted only if its manifest is signed by the owner's key** (the public key is
//! baked into the build from `update_pubkey.txt`; a build without one refuses every update), and every file only if it matches the signed
//! manifest's size and sha256. Nothing in the transport (the ping, the download) is trusted.

pub mod addr;
pub mod announce;
pub mod build_stamp;
pub mod bundle;
pub mod ed25519;
pub mod job;
pub mod probe;
pub mod proto;
pub mod server;
pub mod sha;
pub mod suite;
pub mod suite_update;
pub mod swap;
pub mod sysutil;

/// The compatibility number of this build. **Bump it when a client must update to play on a server of this build** (a new block, a new or
/// changed packet, a changed world format): a server announces its own number and a client whose number is lower is offered the update.
/// Joining is never refused over a different compat (user 2026-11-11): an older client simply lacks the new features, a newer one connects
/// normally; the number only drives the update offer. `tools/scripts/update_sign.py` reads this line to stamp the bundles.
pub const COMPAT: u32 = 55;

/// The most bytes of a bundle a server serves and a client takes.
pub const MAX_BUNDLE_BYTES: u64 = 200 << 20;

/// The owner's public key, baked in (`update_pubkey.txt`: 64 hex digits; empty in a dev build).
pub const PUBKEY_TEXT: &str = include_str!("../update_pubkey.txt");

/// The public key of this build, or None (a build without one refuses every update).
pub fn embedded_pubkey() -> Option<[u8; 32]> {
    parse_pubkey(PUBKEY_TEXT)
}

/// 64 hex digits (surrounding space allowed) to a key.
pub fn parse_pubkey(text: &str) -> Option<[u8; 32]> {
    sha::unhex32(text.trim())
}

/// What went wrong.
#[derive(Debug)]
pub enum UpdateError {
    /// The build has no public key: it refuses every update.
    NoPublicKey,
    Io(String),
    Zip(String),
    /// The manifest's signature is missing or does not match the key.
    BadSignature,
    BadManifest(String),
    /// A file of the bundle is not what the manifest says, or has a name that may not be installed.
    BadFile(String),
    /// The downloaded bundle is not the one announced (hash).
    Hash(String),
    /// The bundle is valid but not an update for this build (compat), or too big.
    Refused(String),
    /// The server's bundle changed during the download.
    Changed,
    Cancelled,
    /// The server answered badly or not at all.
    Server(String),
    /// The server's address does not connect: the text is the whole message ("couldn't reach host:port: reason").
    Unreachable(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::NoPublicKey => write!(f, "this build has no update key, so it cannot take updates"),
            UpdateError::Io(e) => write!(f, "file error: {e}"),
            UpdateError::Zip(e) => write!(f, "the update file is damaged: {e}"),
            UpdateError::BadSignature => write!(f, "the update is not signed by the owner's key"),
            UpdateError::BadManifest(e) => write!(f, "bad update manifest: {e}"),
            UpdateError::BadFile(e) => write!(f, "bad file in the update: {e}"),
            UpdateError::Hash(e) => write!(f, "the download is damaged: {e}"),
            UpdateError::Refused(e) => write!(f, "{e}"),
            UpdateError::Changed => write!(f, "the server's update changed during the download"),
            UpdateError::Cancelled => write!(f, "cancelled"),
            UpdateError::Server(e) => write!(f, "server: {e}"),
            UpdateError::Unreachable(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for UpdateError {}

impl From<std::io::Error> for UpdateError {
    fn from(e: std::io::Error) -> Self {
        UpdateError::Io(e.to_string())
    }
}

impl From<zip::result::ZipError> for UpdateError {
    fn from(e: zip::result::ZipError) -> Self {
        UpdateError::Zip(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_build_has_no_key_and_a_key_parses() {
        assert_eq!(parse_pubkey(""), None);
        assert_eq!(parse_pubkey("  \n"), None);
        assert_eq!(parse_pubkey("nothex"), None);
        let hex = "03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8";
        assert_eq!(parse_pubkey(&format!("{hex}\n")).map(|k| sha::hex(&k)), Some(hex.to_string()));
    }

    #[test]
    fn the_compat_line_is_what_the_signing_script_reads() {
        // tools/scripts/update_sign.py: re.search(r"pub const COMPAT: u32 = (\d+);", lib.rs)
        let src = include_str!("lib.rs");
        assert!(src.lines().any(|l| l.starts_with("pub const COMPAT: u32 = ") && l.ends_with(';')));
    }
}
