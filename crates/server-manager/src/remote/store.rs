//! The Manager's side of the remote files (plan section 2): `<data>/remote/hosts.json` (the paired hosts), `<data>/remote/manager.key`
//! (this PC's x25519 key; on Windows wrapped with DPAPI for the current user) and the config mirror's cache folders.

use mc_remote::Keypair;
use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

/// One paired host.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HostEntry {
    pub id: u32,
    pub name: String,
    pub address: String,
    pub port: u16,
    /// The agent's static key, lower-case hex (what `Conn::connect` pins).
    pub agent_pub: String,
    /// `ab12-cd34-ef56-7890`, shown on the Host tab.
    pub fingerprint: String,
    pub paired_unix: u64,
}

impl HostEntry {
    pub fn agent_key(&self) -> Option<[u8; 32]> {
        unhex32(&self.agent_pub)
    }

    /// The first address `address:port` resolves to (looked up at every connect: a host may change its address).
    pub fn resolve(&self) -> std::io::Result<SocketAddr> {
        (self.address.as_str(), self.port).to_socket_addrs()?.next().ok_or_else(|| std::io::Error::other(format!("{} does not resolve", self.address)))
    }
}

pub fn hex(b: &[u8]) -> String {
    mc_remote::keys::hex(b)
}

pub fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// `data_dir` = the Manager's data folder (the parent of `servers`).
    pub fn new(data_dir: &Path) -> Self {
        Store { dir: data_dir.join("remote") }
    }

    pub fn hosts_path(&self) -> PathBuf {
        self.dir.join("hosts.json")
    }

    pub fn load_hosts(&self) -> Vec<HostEntry> {
        std::fs::read(self.hosts_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_hosts(&self, hosts: &[HostEntry]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let text = serde_json::to_vec_pretty(hosts).map_err(|e| e.to_string())?;
        mc_settings::file::write_atomic_bytes(&self.hosts_path(), &text).map_err(|e| format!("{}: {e}", self.hosts_path().display()))
    }

    pub fn next_id(hosts: &[HostEntry]) -> u32 {
        hosts.iter().map(|h| h.id).max().map_or(1, |m| m + 1)
    }

    /// The mirror's cache folder of one remote server: `<data>/remote/<host id>/<server>/`.
    pub fn cache_dir(&self, host: u32, server: &str) -> PathBuf {
        self.dir.join(host.to_string()).join(server)
    }

    pub fn host_dir(&self, host: u32) -> PathBuf {
        self.dir.join(host.to_string())
    }

    pub fn key_path(&self) -> PathBuf {
        self.dir.join("manager.key")
    }

    /// This PC's key: read (and unwrapped), or made and stored at the first pairing. One key per Windows user, shared by all hosts.
    pub fn manager_key(&self) -> Result<Keypair, String> {
        let path = self.key_path();
        if let Ok(raw) = std::fs::read(&path) {
            let plain = dpapi::unprotect(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
            return Keypair::from_bytes(&plain).map_err(|e| format!("{}: {e}", path.display()));
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let key = Keypair::generate().map_err(|e| e.to_string())?;
        let wrapped = dpapi::protect(&key.to_bytes()).map_err(|e| format!("could not protect the key: {e}"))?;
        mc_remote::write_private_file(&path, &wrapped).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(key)
    }
}

/// Windows: DPAPI (`CryptProtectData`, the current user). Elsewhere (the test VM): the plain bytes (the file is 0600).
#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        len: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(input: *const DataBlob, desc: *const u16, entropy: *const DataBlob, reserved: *const c_void, prompt: *const c_void, flags: u32, out: *mut DataBlob) -> i32;
        fn CryptUnprotectData(input: *const DataBlob, desc: *mut *mut u16, entropy: *const DataBlob, reserved: *const c_void, prompt: *const c_void, flags: u32, out: *mut DataBlob) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 1;

    fn run(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
        let input = DataBlob { len: bytes.len() as u32, data: bytes.as_ptr() as *mut u8 };
        let mut out = DataBlob { len: 0, data: std::ptr::null_mut() };
        // SAFETY: `input` points at `bytes` for the call; on success `out` holds a LocalAlloc'd buffer that is copied and freed below.
        let ok = unsafe {
            if protect {
                CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            }
        };
        if ok == 0 || out.data.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // SAFETY: DPAPI returned `out.len` readable bytes at `out.data`.
        let v = unsafe { std::slice::from_raw_parts(out.data, out.len as usize).to_vec() };
        // SAFETY: the buffer was allocated by DPAPI for us (LocalAlloc), freed once.
        unsafe { LocalFree(out.data as *mut c_void) };
        Ok(v)
    }

    pub fn protect(bytes: &[u8]) -> Result<Vec<u8>, String> {
        run(bytes, true)
    }

    pub fn unprotect(bytes: &[u8]) -> Result<Vec<u8>, String> {
        run(bytes, false)
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(bytes: &[u8]) -> Result<Vec<u8>, String> {
        Ok(bytes.to_vec())
    }

    pub fn unprotect(bytes: &[u8]) -> Result<Vec<u8>, String> {
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_the_key_round_trip() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(t.path());
        assert!(s.load_hosts().is_empty());
        let e = HostEntry { id: 1, name: "vps1".into(), address: "127.0.0.1".into(), port: 25590, agent_pub: hex(&[7u8; 32]), fingerprint: "aa".into(), paired_unix: 5 };
        s.save_hosts(std::slice::from_ref(&e)).unwrap();
        assert_eq!(s.load_hosts(), vec![e.clone()]);
        assert_eq!(e.agent_key(), Some([7u8; 32]));
        assert_eq!(Store::next_id(&[e]), 2);
        let k1 = s.manager_key().unwrap();
        let k2 = s.manager_key().unwrap();
        assert_eq!(k1.public(), k2.public(), "the key is made once");
        assert_eq!(s.cache_dir(3, "main"), t.path().join("remote").join("3").join("main"));
    }
}
