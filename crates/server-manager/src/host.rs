//! Where a server lives: this PC or a remote Linux host (plan section 4, "Host abstraction").
//!
//! The pages and the `App` maps are keyed by a plain `String`: a local profile's name as always, a remote server as `@<host id>/<name>`
//! ([`ProfileKey::encode`]). `profiles::valid_name` allows neither `@` nor `/`, so the two kinds never collide and every local code path
//! (profile folders, backups, imports) sees exactly the names it saw before. [`Proc`] is what runs behind a key.

use crate::remote::link::{HostLink, RemoteServer};
use mc_host::console::{CommandSender, Console, ServerProcess};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostId {
    Local,
    Remote(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProfileKey {
    pub host: HostId,
    pub name: String,
}

impl ProfileKey {
    pub fn local(name: &str) -> Self {
        ProfileKey { host: HostId::Local, name: name.to_string() }
    }

    pub fn remote(host: u32, name: &str) -> Self {
        ProfileKey { host: HostId::Remote(host), name: name.to_string() }
    }

    /// The string the `App` maps use.
    pub fn encode(&self) -> String {
        match self.host {
            HostId::Local => self.name.clone(),
            HostId::Remote(id) => format!("@{id}/{}", self.name),
        }
    }

    pub fn parse(key: &str) -> Self {
        match remote_of(key) {
            Some((id, name)) => ProfileKey::remote(id, name),
            None => ProfileKey::local(key),
        }
    }
}

/// `Some((host id, server name))` for a remote key.
pub fn remote_of(key: &str) -> Option<(u32, &str)> {
    let rest = key.strip_prefix('@')?;
    let (id, name) = rest.split_once('/')?;
    Some((id.parse().ok()?, name))
}

/// The shown name of a key: the server's own name.
pub fn display_name(key: &str) -> String {
    ProfileKey::parse(key).name
}

/// A server process of the Manager, or the Manager's handle on a server the host's agent runs.
pub enum Proc {
    Local(ServerProcess),
    Remote(RemoteProc),
}

pub struct RemoteProc {
    pub link: Arc<HostLink>,
    pub server: Arc<RemoteServer>,
    /// A stop was asked for here.
    pub stopping_since: Option<Instant>,
}

impl RemoteProc {
    pub fn new(link: Arc<HostLink>, server: Arc<RemoteServer>) -> Self {
        RemoteProc { link, server, stopping_since: None }
    }
}

impl Proc {
    pub fn is_local(&self) -> bool {
        matches!(self, Proc::Local(_))
    }

    pub fn console(&self) -> Arc<Mutex<Console>> {
        match self {
            Proc::Local(p) => Arc::clone(&p.console),
            Proc::Remote(r) => Arc::clone(&r.server.console),
        }
    }

    /// Sends a console line (the host echoes it into the console stream).
    pub fn send(&self, command: &str) -> bool {
        match self {
            Proc::Local(p) => p.send(command),
            Proc::Remote(r) => {
                let line = command.trim();
                if line.is_empty() || !r.link.connected() {
                    return false;
                }
                r.link.send_command(&r.server.name, line);
                true
            }
        }
    }

    /// The handle a backup thread saves through (a local server only: a remote one is backed up by its agent).
    pub fn sender(&self) -> Option<CommandSender> {
        match self {
            Proc::Local(p) => Some(p.sender()),
            Proc::Remote(_) => None,
        }
    }

    pub fn is_running(&mut self) -> bool {
        match self {
            Proc::Local(p) => p.is_running(),
            Proc::Remote(r) => r.server.status().alive(),
        }
    }

    /// Stopping, here or (for a remote server) as the agent reports it.
    pub fn stopping(&self) -> bool {
        match self {
            Proc::Local(p) => p.stopping_since.is_some(),
            Proc::Remote(r) => r.stopping_since.is_some() || r.server.status().status == "stopping",
        }
    }

    /// The server ended because it was asked to (a remote server that crashed did not).
    pub fn ended_on_request(&self) -> bool {
        match self {
            Proc::Local(p) => p.stopping_since.is_some(),
            Proc::Remote(r) => r.server.status().status != "crashed",
        }
    }

    pub fn exit_text(&mut self) -> Option<String> {
        match self {
            Proc::Local(p) => p.exit_text(),
            Proc::Remote(r) => Some(r.server.status().status),
        }
    }

    pub fn request_stop(&mut self) {
        match self {
            Proc::Local(p) => p.request_stop(),
            Proc::Remote(r) => {
                if r.stopping_since.is_none() {
                    r.stopping_since = Some(Instant::now());
                    r.link.call("server.stop", json!({"server": r.server.name}), "stop the server");
                }
            }
        }
    }

    /// A stop that went silent: the user is asked (a local server). The agent decides for a remote one: it ends a stop that stays silent for 90 s itself.
    pub fn stop_overdue(&mut self) -> bool {
        match self {
            Proc::Local(p) => p.stop_overdue(),
            Proc::Remote(_) => false,
        }
    }

    pub fn keep_waiting(&mut self) {
        if let Proc::Local(p) = self {
            p.keep_waiting();
        }
    }

    pub fn kill(&mut self) {
        match self {
            Proc::Local(p) => p.kill(),
            Proc::Remote(r) => r.link.call("server.kill", json!({"server": r.server.name}), "kill the server"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_never_collide_with_a_local_name() {
        let k = ProfileKey::remote(3, "main world");
        assert_eq!(k.encode(), "@3/main world");
        assert_eq!(ProfileKey::parse("@3/main world"), k);
        assert_eq!(ProfileKey::parse("survival"), ProfileKey::local("survival"));
        assert_eq!(remote_of("survival"), None);
        assert_eq!(remote_of("@x/y"), None);
        assert_eq!(display_name("@3/main world"), "main world");
        assert_eq!(display_name("survival"), "survival");
        // valid local names never start with '@' or contain '/'
        assert!(mc_host::profiles::valid_name("@3/main").is_err());
        assert!(mc_host::profiles::valid_name("@a").is_err());
    }
}
