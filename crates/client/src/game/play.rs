//! Scripted checks of a server game (`MC_REMOTE_PLAY=<mode>`; the single-player game is a server game as well): the dispatcher. The
//! only mode is `d210:<what>` (`play_d210.rs`, `tools/scripts/check_d210.py`); the old scripted sandbox scenes (`MC_SANDBOX_PLAY`) went
//! with the sandbox (slice 1.7).

use super::*;

impl Game {
    /// The crosshair on a face of a block (the middle of it).
    pub(super) fn aim_block(&mut self, x: i32, y: i32, z: i32, face: usize) {
        self.target = Some(Hit { x, y, z, face, fx: 0.5, fy: if face == 1 { 1.0 } else { 0.5 }, fz: 0.5 });
    }

    pub(super) fn scripted_play(&mut self, mode: &str) {
        let (kind, arg) = mode.split_once(':').unwrap_or((mode, ""));
        match kind {
            "d210" => self.play_d210(arg),
            _ => {
                if self.age == 20 {
                    eprintln!("[play] unknown mode {mode}");
                }
            }
        }
    }
}
