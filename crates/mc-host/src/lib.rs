//! The server-folder logic without a UI: shared by the Server Manager (`server-manager`) and the Linux agent (`mc-agent`).
//! No eframe / egui / rfd here: this crate also builds for `x86_64-unknown-linux-musl`. Windows-only bits sit behind `cfg(windows)`.

pub mod console;
pub mod launch;
pub mod layout;
pub mod lists;
pub mod profiles;
pub mod props;
pub mod worlds;
