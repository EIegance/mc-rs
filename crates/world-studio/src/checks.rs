//! S6: the checks behind the "Apply to this world" / "Enable custom world gen" buttons read and parse `level.dat` (and its backup) and open
//! `session.lock` exclusively. The buttons are drawn every frame, so the answer is kept for a moment instead of asking the disk 60 times a second
//! (and sitting on the lock a game that starts the world meets).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long an answer is trusted.
pub const TTL: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Apply,
    Enable,
}

#[derive(Default)]
pub struct Cache {
    entries: Vec<(Kind, PathBuf, Instant, bool)>,
}

impl Cache {
    /// The answer for `kind` / `folder`: the kept one when it is younger than [`TTL`], else `ask()` (and kept).
    pub fn get(&mut self, kind: Kind, folder: &Path, now: Instant, ask: impl FnOnce() -> bool) -> bool {
        if let Some(e) = self.entries.iter().find(|e| e.0 == kind && e.1 == folder) {
            if now.saturating_duration_since(e.2) < TTL {
                return e.3;
            }
        }
        let answer = ask();
        self.entries.retain(|e| !(e.0 == kind && e.1 == folder));
        self.entries.push((kind, folder.to_path_buf(), now, answer));
        answer
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

/// `check_apply(folder).is_ok()`, at most once a second.
pub fn apply_ok(folder: &Path) -> bool {
    CACHE.with(|c| c.borrow_mut().get(Kind::Apply, folder, Instant::now(), || mc_core::worldgen_upgrade::check_apply(folder, false).is_ok()))
}

/// `check_enable(folder).is_ok()`, at most once a second.
pub fn enable_ok(folder: &Path) -> bool {
    CACHE.with(|c| c.borrow_mut().get(Kind::Enable, folder, Instant::now(), || mc_core::worldgen_upgrade::check_enable(folder, false).is_ok()))
}

/// The world was changed by the Studio: the next check asks the disk.
pub fn invalidate() {
    CACHE.with(|c| c.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_kept_for_a_second_per_kind_and_folder() {
        let mut c = Cache::default();
        let t0 = Instant::now();
        let a = Path::new("a");
        let mut asked = 0;
        let ask = |v: bool, asked: &mut u32| {
            *asked += 1;
            v
        };
        assert!(c.get(Kind::Apply, a, t0, || ask(true, &mut asked)));
        // 60 frames inside the second: the disk is not asked again, even if its answer would be different now
        for k in 1..60 {
            assert!(c.get(Kind::Apply, a, t0 + Duration::from_millis(k * 16), || ask(false, &mut asked)));
        }
        assert_eq!(asked, 1);
        // another kind and another folder are asked on their own
        assert!(!c.get(Kind::Enable, a, t0, || ask(false, &mut asked)));
        assert!(!c.get(Kind::Apply, Path::new("b"), t0, || ask(false, &mut asked)));
        assert_eq!(asked, 3);
        // after the TTL, or after a clear, it asks again
        assert!(!c.get(Kind::Apply, a, t0 + TTL, || ask(false, &mut asked)));
        assert_eq!(asked, 4);
        c.clear();
        assert!(c.get(Kind::Apply, a, t0 + TTL, || ask(true, &mut asked)));
        assert_eq!(asked, 5);
    }
}
