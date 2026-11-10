//! ART-MANAGE M5: "Prune unreferenced" (`art prune`), built on the uses scan ([`crate::art_scan`]). It moves the files no place of the world uses to the trash
//! (`removed_by` = [`BY_PRUNE`]: the owners may still restore them, and everybody may upload the same bytes again; the trash purge deletes them after `ca-trash-days`).
//!
//! A file is pruned only when ALL of this holds: it is live; the last scan counted no use of it; the scan is not older than a day and read everything it met (an unreadable
//! chunk could hold a use); the file was uploaded before the scan started, and at least `grace` days ago (7 by default, never less than one: art that was just made and
//! has not been hung yet is safe); and it is not what a fallback or another file's "show instead" names.

use crate::art_net::ArtState;
use crate::art_store::{State, BY_PRUNE, DAY_SECS};
use mc_net::art_channel::{DiscFallback, Kind, PaintingFallback};

/// Days a file must be older than to be pruned, unless the operator says another number (at least [`MIN_GRACE_DAYS`]).
pub const GRACE_DAYS: u32 = 7;
pub const MIN_GRACE_DAYS: u32 = 1;
/// The scan prune stands on must be this young (seconds).
pub const SCAN_MAX_AGE_SECS: u64 = DAY_SECS;

/// One file that would be pruned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub hash: String,
    pub bytes: u64,
    pub created: u64,
    pub painting: bool,
    pub title: String,
    pub owners: Vec<String>,
}

/// What `art prune` would do now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrunePlan {
    pub grace_days: u32,
    pub candidates: Vec<Candidate>,
    /// Live files with at least one use.
    pub used: usize,
    /// Unused live files that are too new (or uploaded after the scan started).
    pub recent: usize,
    /// Unused live files a fallback or a "show instead" names.
    pub protected: usize,
}

impl PrunePlan {
    pub fn bytes(&self) -> u64 {
        self.candidates.iter().map(|c| c.bytes).sum()
    }
}

impl ArtState {
    /// The files `art prune` would move to the trash now. `Err` says why there is no safe answer (no scan, an old scan, a scan that could not read everything).
    pub fn prune_plan(&self, grace_days: u32) -> Result<PrunePlan, String> {
        let store = self.store().ok_or("Custom Art is off: turn on ca-enabled to use art.")?;
        let uses = self.uses().ok_or("There is no scan yet: run art scan first.")?;
        let now = self.now();
        let age = now.saturating_sub(uses.scanned_at);
        if age > SCAN_MAX_AGE_SECS {
            return Err(format!("The last scan is {} hours old: run art scan again (prune needs one from the last day).", age / 3600));
        }
        if uses.unreadable > 0 {
            return Err(format!("The last scan could not read {} chunk(s) or player file(s), so its counts may miss uses: run art scan again.", uses.unreadable));
        }
        let grace = grace_days.max(MIN_GRACE_DAYS);
        let mut keep: std::collections::HashSet<String> = store.rows().filter_map(|r| r.instead.clone()).collect();
        if let PaintingFallback::Image(h) = self.painting_fallback() {
            keep.insert(mc_net::art_channel::hex(&h));
        }
        if let DiscFallback::Sound(h) = self.disc_fallback() {
            keep.insert(mc_net::art_channel::hex(&h));
        }
        let mut plan = PrunePlan { grace_days: grace, ..PrunePlan::default() };
        for r in store.rows().filter(|r| r.state == State::Live) {
            if uses.count(&r.hash) > 0 {
                plan.used += 1;
            } else if keep.contains(&r.hash) {
                plan.protected += 1;
            } else if r.created.saturating_add(grace as u64 * DAY_SECS) > now || r.created >= uses.scanned_at {
                plan.recent += 1;
            } else {
                plan.candidates.push(Candidate { hash: r.hash.clone(), bytes: r.bytes, created: r.created, painting: r.kind() == Kind::Painting, title: r.title.clone(), owners: r.owners.clone() });
            }
        }
        plan.candidates.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.hash.cmp(&b.hash)));
        Ok(plan)
    }

    /// Moves the planned files to the trash (every client is told to drop them). Returns how many went; an error stops at the first file that fails.
    pub fn prune(&mut self, plan: &PrunePlan) -> Result<usize, String> {
        let now = self.now();
        let mut done = 0;
        for c in &plan.candidates {
            let store = self.store_mut().ok_or("Custom Art is off")?;
            match store.trash(&c.hash, BY_PRUNE, now) {
                Ok(true) => {
                    self.push_revoked(&c.hash);
                    done += 1;
                }
                Ok(false) => {}
                Err(e) => return Err(format!("Could not move {} to the trash: {e} ({done} file(s) moved before)", c.hash)),
            }
        }
        Ok(done)
    }
}
