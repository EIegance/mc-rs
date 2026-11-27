//! The config mirror (plan section 4): for one remote server a cache folder holds the files the Properties, Players (lists) and Extensions
//! pages edit; `ProfileView::load` runs on that folder unchanged. This module keeps the folder and the host's copies the same:
//!
//! * pull: `fs.text_get` of each file (on connect, then every few seconds); a file the user has not touched follows the host;
//! * push: a file whose content differs from what was last pulled / pushed goes up with `fs.text_put {if_sha256}`; the host answers
//!   `conflict` when it changed meanwhile: the host's copy replaces the local one and the user is told ("The file changed on the server; your edit was
//!   not saved"), like a local server's own rewrite winning.
//!
//! Nothing hooks the six save sites of the pages: a save writes the cache file, the push loop finds the difference.

use super::shared::SharedConn;
use mc_host::profiles::{SERVER_FILES, SETTINGS_FILE};
use mc_remote::{sha256_hex, Error};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The files of a server folder the Manager edits: the five of `profiles::SERVER_FILES`, `manager.json` and the extension parameter files.
pub fn mirrored_files() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SERVER_FILES.to_vec();
    v.push(SETTINGS_FILE);
    v.extend(mc_settings::ext_files::SPECS.iter().map(|s| s.file));
    v
}

/// What is known of the host's copy of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Known {
    /// Not looked at in this run: nothing is pushed (a stale cache file must not overwrite the host).
    Unknown,
    /// The host has no such file.
    Absent,
    /// The host's content has this sha256 (last pulled or pushed).
    Sha(String),
    /// Binary or too big for `fs.text_get`: not mirrored.
    Skip,
}

pub type Notes = Vec<(bool, String)>;

pub struct Mirror {
    server: String,
    dir: PathBuf,
    files: Vec<&'static str>,
    known: BTreeMap<&'static str, Known>,
    /// The content whose push the host refused (not a conflict): not retried until the file changes again.
    refused: BTreeMap<&'static str, String>,
}

struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The connection is gone (not just a refused request).
fn lost(e: &Error) -> bool {
    !matches!(e, Error::Remote { .. } | Error::Cancelled)
}

impl Mirror {
    pub fn new(server: &str, dir: PathBuf) -> Self {
        let files = mirrored_files();
        let known = files.iter().map(|f| (*f, Known::Unknown)).collect();
        let _ = std::fs::create_dir_all(&dir);
        Mirror { server: server.to_string(), dir, files, known, refused: BTreeMap::new() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn local(&self, f: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join(f)).ok()
    }

    fn args(&self, f: &str) -> serde_json::Value {
        json!({"server": self.server, "root": "server", "path": f})
    }

    /// No file was looked at yet (a server that appeared during the session): the next step is its first pull.
    pub fn needs_base(&self) -> bool {
        self.known.values().all(|k| *k == Known::Unknown)
    }

    /// How many files have local edits the host does not have yet.
    pub fn pending(&self) -> usize {
        self.files
            .iter()
            .filter(|f| match (self.known.get(*f), self.local(f)) {
                (Some(Known::Sha(s)), Some(b)) => sha256_hex(&b) != *s,
                (Some(Known::Absent), Some(_)) => true,
                _ => false,
            })
            .count()
    }

    /// Looks at every file on the host (the first call on a connection makes the host's copy the base; later calls bring in its changes).
    pub fn pull_all(&mut self, conn: &SharedConn, notes: &mut Notes) -> Result<(), Error> {
        for f in self.files.clone() {
            self.pull_file(conn, f, false, notes)?;
        }
        Ok(())
    }

    /// Sends every locally changed file.
    pub fn push_all(&mut self, conn: &SharedConn, notes: &mut Notes) -> Result<(), Error> {
        for f in self.files.clone() {
            self.push_file(conn, f, notes)?;
        }
        Ok(())
    }

    /// One file from the host: it replaces the local copy when the local copy is untouched (or `force`); a locally edited file stays pending.
    fn pull_file(&mut self, conn: &SharedConn, f: &'static str, force: bool, notes: &mut Notes) -> Result<(), Error> {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let t = conn.download("fs.text_get", self.args(f), Sink(buf.clone()));
        let prev = self.known.get(f).cloned().unwrap_or(Known::Unknown);
        let local = self.local(f);
        match t.wait() {
            Ok(_) => {
                let bytes = std::mem::take(&mut *buf.lock().unwrap_or_else(|e| e.into_inner()));
                let sha = sha256_hex(&bytes);
                if prev == Known::Sha(sha.clone()) {
                    return Ok(());
                }
                let local_sha = local.as_ref().map(|b| sha256_hex(b));
                let clean = match &prev {
                    Known::Sha(s) => local_sha.as_deref() == Some(s.as_str()),
                    Known::Absent => local.is_none(),
                    Known::Unknown | Known::Skip => true,
                };
                if clean || force || local_sha.as_deref() == Some(sha.as_str()) {
                    if local.as_deref() != Some(bytes.as_slice()) {
                        let _ = std::fs::create_dir_all(&self.dir);
                        if let Err(e) = mc_settings::file::write_atomic_bytes(&self.dir.join(f), &bytes) {
                            notes.push((false, format!("{f}: could not store the server's copy: {e}")));
                            return Ok(());
                        }
                    }
                    self.known.insert(f, Known::Sha(sha));
                    self.refused.remove(f);
                }
                // (a local edit and a changed host copy: the push finds the conflict and says so)
            }
            Err(Error::Remote { code, .. }) if code == "not_found" => {
                let clean = match &prev {
                    Known::Sha(s) => local.as_ref().map(|b| sha256_hex(b)).as_deref() == Some(s.as_str()),
                    _ => true,
                };
                if (clean || force) && local.is_some() {
                    let _ = std::fs::remove_file(self.dir.join(f));
                }
                self.known.insert(f, Known::Absent);
            }
            Err(Error::Remote { code, .. }) if code == "binary" || code == "too_large" => {
                self.known.insert(f, Known::Skip);
            }
            Err(Error::Remote { .. }) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn push_file(&mut self, conn: &SharedConn, f: &'static str, notes: &mut Notes) -> Result<(), Error> {
        let Some(bytes) = self.local(f) else { return Ok(()) };
        let sha = sha256_hex(&bytes);
        let mut args = self.args(f);
        match self.known.get(f) {
            Some(Known::Sha(s)) if *s == sha => return Ok(()),
            Some(Known::Sha(s)) => args["if_sha256"] = json!(s),
            Some(Known::Absent) => {}
            _ => return Ok(()),
        }
        if self.refused.get(f) == Some(&sha) {
            return Ok(());
        }
        let size = bytes.len() as u64;
        match conn.upload("fs.text_put", args, Cursor::new(bytes), size).wait() {
            Ok(_) => {
                self.known.insert(f, Known::Sha(sha));
                self.refused.remove(f);
            }
            Err(Error::Remote { code, .. }) if code == "conflict" => {
                notes.push((false, format!("{f}: the file changed on the server; your edit was not saved.")));
                self.pull_file(conn, f, true, notes)?;
            }
            Err(Error::Remote { code, msg }) => {
                notes.push((false, format!("{f} was not saved on the server ({code}: {msg}).")));
                self.refused.insert(f, sha);
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }
}

/// A connection failed in a way that ends the session (the link thread reconnects), as opposed to a request the host refused.
pub fn connection_lost(e: &Error) -> bool {
    lost(e)
}
