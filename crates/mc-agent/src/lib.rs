//! RM-2: the Linux agent of the remote server manager (docs/extensions/remote-manager/PLAN.md sections 2, 3, 5).
//!
//! * [`cli`]: `install / pair / unpair / status / uninstall / run`.
//! * [`daemon`]: the listener (`mc-remote`'s `Acceptor`), the policy over the state files, the supervisor and the op dispatcher.
//! * [`state`]: the files under `/var/lib/mc-agent` (`config.json`, `servers/<name>.json`, `paired.json`, `pair-code.json`).
//! * [`supervisor`]: `mc_serve` per server: start / stop / kill / restart, crash backoff, boot, the numbered console ring.
//! * [`ops`]: the op table RM-3 (fs, worlds, backups) and RM-7 (update) add one line to.
//!
//! Builds for `x86_64-unknown-linux-musl`; the unix-only parts (user lookup, signals) are behind `cfg(unix)`.

pub mod backup;
pub mod cli;
pub mod daemon;
pub mod fs_api;
pub mod ops;
pub mod restore;
pub mod state;
pub mod supervisor;
pub mod update;
pub mod worlds_api;
pub mod zips;
