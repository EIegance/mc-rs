//! Static x25519 keys, their files, the fingerprint and the pair code.

use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zeroize::Zeroize;

pub const NOISE_XX_PSK3: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s";
pub const NOISE_IK: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

/// A static x25519 key pair. The secret is wiped on drop.
pub struct Keypair {
    secret: [u8; 32],
    public: [u8; 32],
}

impl Drop for Keypair {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

impl Clone for Keypair {
    fn clone(&self) -> Self {
        Keypair { secret: self.secret, public: self.public }
    }
}

impl std::fmt::Debug for Keypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keypair({})", fingerprint(&self.public))
    }
}

impl Keypair {
    pub fn generate() -> Result<Keypair> {
        let params = NOISE_IK.parse().map_err(|e: snow::Error| Error::Crypto(e.to_string()))?;
        let kp = snow::Builder::new(params).generate_keypair()?;
        Keypair::from_vecs(&kp.private, &kp.public)
    }

    fn from_vecs(secret: &[u8], public: &[u8]) -> Result<Keypair> {
        let secret: [u8; 32] = secret.try_into().map_err(|_| Error::Crypto("secret key is not 32 bytes".into()))?;
        let public: [u8; 32] = public.try_into().map_err(|_| Error::Crypto("public key is not 32 bytes".into()))?;
        Ok(Keypair { secret, public })
    }

    pub fn secret(&self) -> &[u8; 32] {
        &self.secret
    }

    pub fn public(&self) -> &[u8; 32] {
        &self.public
    }

    /// The 64 bytes a key file holds: secret, then public. (The Windows Manager wraps these with DPAPI before storing them.)
    pub fn to_bytes(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[..32].copy_from_slice(&self.secret);
        b[32..].copy_from_slice(&self.public);
        b
    }

    pub fn from_bytes(b: &[u8]) -> Result<Keypair> {
        if b.len() != 64 {
            return Err(Error::Crypto(format!("key file is {} bytes, expected 64", b.len())));
        }
        Keypair::from_vecs(&b[..32], &b[32..])
    }

    /// Reads a key file, or makes a new key and writes it (0600 on Unix) when the file does not exist. On Unix a key file that
    /// group or others can access (`mode & 0o077 != 0`) is refused, and so is a key folder they can write to (they could swap
    /// the file); a key folder this call creates is 0700.
    pub fn load_or_create(path: &Path) -> Result<Keypair> {
        check_key_dir(path)?;
        match std::fs::read(path) {
            Ok(mut b) => {
                let k = check_key_file_mode(path).and_then(|()| Keypair::from_bytes(&b));
                b.zeroize();
                k
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let k = Keypair::generate()?;
                let mut b = k.to_bytes();
                let r = write_private_file(path, &b);
                b.zeroize();
                r?;
                Ok(k)
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// Unix: refuses an existing key folder that group / others can write to. Other platforms: nothing to check.
fn check_key_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::metadata(dir) {
            if m.permissions().mode() & 0o022 != 0 {
                return Err(Error::Crypto(format!("key folder {} is writable by group or others (chmod 700 it)", dir.display())));
            }
        }
    }
    let _ = path;
    Ok(())
}

/// Unix: refuses a key file with any group / other permission bit.
fn check_key_file_mode(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(Error::Crypto(format!("key file {} has mode {:o}: group or others can access it (chmod 600 it)", path.display(), mode & 0o777)));
        }
    }
    let _ = path;
    Ok(())
}

/// `create_dir_all` whose new folders are 0700 on Unix whatever the umask (an existing folder is left as it is). Use it for
/// the folder that holds key files: `Keypair::load_or_create` refuses a group / world writable one.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)
}

/// Writes `bytes` to `path` so that no other user can read it at any moment: a temp file created 0600 (Unix), fsync, rename.
/// Parent folders are created (0700 on Unix). On Windows the file inherits the folder's ACL (the Manager's key is DPAPI-wrapped
/// anyway).
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            create_private_dir(dir)?;
        }
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// `ab12-cd34-ef56-7890`: the first 8 bytes of sha256(public key).
pub fn fingerprint(public: &[u8; 32]) -> String {
    let h = Sha256::digest(public);
    let hex = hex(&h[..8]);
    format!("{}-{}-{}-{}", &hex[0..4], &hex[4..8], &hex[8..12], &hex[12..16])
}

pub fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

// ---- the pair code ----

pub const CODE_TTL: Duration = Duration::from_secs(30 * 60);
pub const MAX_FAILURES: u32 = 10;
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Normalises what the user typed: upper case, `-` and spaces dropped, `O` is `0`, `I` and `L` are `1`. `None` unless the
/// result is 8 Crockford base32 symbols.
pub fn normalise_code(s: &str) -> Option<String> {
    let mut out = String::with_capacity(8);
    for c in s.chars() {
        let c = c.to_ascii_uppercase();
        let c = match c {
            '-' | ' ' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
            return None;
        }
        out.push(c);
    }
    (out.len() == 8).then_some(out)
}

/// `K7QF2MXD` -> `K7QF-2MXD`.
pub fn display_code(normalised: &str) -> String {
    if normalised.len() == 8 {
        format!("{}-{}", &normalised[..4], &normalised[4..])
    } else {
        normalised.to_owned()
    }
}

struct PcInner {
    code: String,
    expires: Instant,
    failures: u32,
    used: bool,
}

impl Drop for PcInner {
    fn drop(&mut self) {
        self.code.zeroize();
    }
}

/// One pair code with its rules: valid for a time, single use, burnt after 10 failed attempts. The agent daemon keeps one
/// of these per code it reads from `pair-code.json` and implements `AgentPolicy::pair_code` / `pair_failed` with it.
pub struct PairCode {
    inner: Mutex<PcInner>,
}

impl PairCode {
    /// A fresh random code (40 bits) valid for `ttl`; returns it and its display form (`K7QF-2MXD`).
    pub fn generate(ttl: Duration) -> Result<(PairCode, String)> {
        let mut b = [0u8; 5];
        getrandom::getrandom(&mut b).map_err(|e| Error::Crypto(format!("no randomness: {e}")))?;
        let bits = b.iter().fold(0u64, |a, &x| (a << 8) | x as u64);
        let code: String = (0..8).map(|i| ALPHABET[((bits >> (35 - 5 * i)) & 31) as usize] as char).collect();
        let shown = display_code(&code);
        Ok((PairCode::new(code, ttl), shown))
    }

    /// A code typed or read from a file (any spelling `normalise_code` accepts); `None` when malformed.
    pub fn from_text(text: &str, ttl: Duration) -> Option<PairCode> {
        normalise_code(text).map(|c| PairCode::new(c, ttl))
    }

    fn new(code: String, ttl: Duration) -> PairCode {
        PairCode { inner: Mutex::new(PcInner { code, expires: Instant::now() + ttl, failures: 0, used: false }) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PcInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The normalised code while it can still be used (not expired, not used, not burnt).
    pub fn secret(&self) -> Option<String> {
        let g = self.lock();
        (!g.used && g.failures < MAX_FAILURES && Instant::now() < g.expires).then(|| g.code.clone())
    }

    pub fn record_failure(&self) {
        self.lock().failures += 1;
    }

    pub fn mark_used(&self) {
        self.lock().used = true;
    }

    pub fn failures(&self) -> u32 {
        self.lock().failures
    }

    pub fn is_burnt(&self) -> bool {
        self.lock().failures >= MAX_FAILURES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_normalisation() {
        assert_eq!(normalise_code("k7qf-2mxd").as_deref(), Some("K7QF2MXD"));
        assert_eq!(normalise_code(" K7QF 2MXD ").as_deref(), Some("K7QF2MXD"));
        assert_eq!(normalise_code("O0I1-L1AB").as_deref(), Some("001111AB"));
        assert_eq!(normalise_code("K7QF-2MX"), None, "too short");
        assert_eq!(normalise_code("K7QF-2MXDD"), None, "too long");
        assert_eq!(normalise_code("K7QF-2MXU"), None, "U is not in the alphabet");
        assert_eq!(normalise_code("K7QF-2MX\u{e9}"), None);
        assert_eq!(display_code("K7QF2MXD"), "K7QF-2MXD");
    }

    #[test]
    fn generated_codes_are_valid_and_differ() {
        let (a, sa) = PairCode::generate(CODE_TTL).unwrap();
        let (b, sb) = PairCode::generate(CODE_TTL).unwrap();
        assert_eq!(sa.len(), 9);
        assert_eq!(normalise_code(&sa), a.secret());
        assert_ne!(sa, sb);
        assert!(b.secret().is_some());
    }

    #[test]
    fn code_expires_single_use_and_burns() {
        let c = PairCode::from_text("K7QF-2MXD", Duration::from_millis(60)).unwrap();
        assert!(c.secret().is_some());
        std::thread::sleep(Duration::from_millis(100));
        assert!(c.secret().is_none(), "expired");

        let c = PairCode::from_text("K7QF-2MXD", CODE_TTL).unwrap();
        c.mark_used();
        assert!(c.secret().is_none(), "single use");

        let c = PairCode::from_text("K7QF-2MXD", CODE_TTL).unwrap();
        for _ in 0..MAX_FAILURES - 1 {
            c.record_failure();
        }
        assert!(c.secret().is_some() && !c.is_burnt());
        c.record_failure();
        assert!(c.secret().is_none() && c.is_burnt(), "burnt after 10 failures");
    }

    #[test]
    fn fingerprint_shape() {
        let f = fingerprint(&[7u8; 32]);
        assert_eq!(f.len(), 19);
        assert_eq!(f.matches('-').count(), 3);
    }

    #[test]
    fn key_file_roundtrip_and_mode() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("state").join("agent.key");
        let a = Keypair::load_or_create(&p).unwrap();
        let b = Keypair::load_or_create(&p).unwrap();
        assert_eq!(a.public(), b.public());
        assert_eq!(a.secret(), b.secret());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "key file must be 0600");
        }
        assert!(Keypair::from_bytes(&[0u8; 10]).is_err());
        std::fs::write(&p, [1u8; 5]).unwrap();
        assert!(Keypair::load_or_create(&p).is_err(), "a damaged key file is an error, never silently replaced");
    }

    #[cfg(unix)]
    #[test]
    fn key_dir_is_0700_and_open_key_files_are_refused() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let root = tempfile::tempdir().unwrap();
        let outer = root.path().join("a");
        let dir = outer.join("keys");
        let p = dir.join("agent.key");
        Keypair::load_or_create(&p).unwrap();
        assert_eq!(mode(&dir), 0o700, "a key folder made by us is 0700");
        assert_eq!(mode(&outer), 0o700, "so is every folder made on the way");
        assert_eq!(mode(&p), 0o600);

        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(Keypair::load_or_create(&p).is_err(), "a group-readable key file is refused");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o604)).unwrap();
        assert!(Keypair::load_or_create(&p).is_err(), "a world-readable key file is refused");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(Keypair::load_or_create(&p).is_ok(), "0400 is fine");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(Keypair::load_or_create(&p).is_err(), "a group-writable key folder is refused");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Keypair::load_or_create(&p).is_ok(), "a readable but not writable folder is fine (the file is 0600)");
    }

    #[test]
    fn write_private_file_replaces_and_is_0600() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("paired.json");
        write_private_file(&p, b"one").unwrap();
        write_private_file(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
