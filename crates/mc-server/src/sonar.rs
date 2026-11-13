//! SPAWN-SONAR slice SN-2 (`docs/extensions/spawn-sonar/PLAN.md` section 3; extension `sonar`, default off since SN-3 (the client view) is not built; not vanilla): the scan job
//! behind a Sonar's ping and its `MCRS|Sonar` messages.
//!
//! A Sonar (the block, `mc_core::sonar`) asks for a ping by pushing its position on `World::sonar_requests`; after the world's tick [`Net::sonar_tick`] drains the queue:
//!
//! - **Overworld and the Deep only** (user 2026-11-11): a request from another dimension is dropped. **Off** (`sonar` false): the queue is emptied and nothing is sent.
//! - **No cooldown.** The fuel is the limit (the block burns redstone dust, `mc_core::sonar`). A request for a position whose job still runs is dropped, so a held
//!   right-click cannot pile jobs up; at most [`MAX_JOBS`] run at once (the oldest request goes first when the table is full).
//! - A job is made when a player of the world that **registered `MCRS|Sonar`** is within `radius + 32` of the block (the same ones get `Begin` at once, then the result); nobody
//!   there: no scan. A client that did not list the channel is sent no byte of it (and gets a note block for the Sonar: `sonar_sub`).
//! - **Budget** (a constant, not a setting: deterministic): the whole job is spread over ticks, nearest columns first. A tick reads at most [`CELLS_PER_TICK`] cells
//!   across all jobs (a stack of the column costs its height; a column that is not scanned costs [`SKIP_COST`]), bins at most [`BIN_CELLS_PER_TICK`] cells and sends at most
//!   [`MSGS_PER_TICK`] messages. A column is scanned only when it and its four neighbours are loaded; the others count as `skipped`. The job never loads or generates a chunk.
//! - When the last column is done: bins (again at the coarse size when there are too many), pockets, then `Blobs` (at most [`BLOBS_PER_MSG`] a message), `Pockets` (at
//!   most [`POCKETS_PER_MSG`]) and `End` go to the recipients still in the world.

use std::collections::VecDeque;

use crate::Net;
use mc_core::entity::Entity;
use mc_core::sonar::{self, Bin, Binner, SonarCell};
use mc_core::world::World;
use mc_net::packets::*;
use mc_net::sonar_channel::{self as ch, Blob, Msg};

/// Cells (block reads) scanned per server tick, over all jobs. About a quarter of a millisecond to a millisecond of the tick thread; a full ping (radius 128) is some
/// minutes of ticks over a big open area and a few seconds in a normal cave world.
pub const CELLS_PER_TICK: i64 = 24_000;
/// What a column that cannot be scanned (a neighbour is not loaded) costs of the tick's budget.
pub const SKIP_COST: i64 = 64;
/// Cells added to the bins per tick (one hash update each).
pub const BIN_CELLS_PER_TICK: usize = 12_000;
/// Messages sent per tick, over all jobs.
pub const MSGS_PER_TICK: usize = 2;
/// Blobs and pockets in one message (6 KB and 6 KB; the channel allows 2000 and 6000).
pub const BLOBS_PER_MSG: usize = 500;
pub const POCKETS_PER_MSG: usize = 1500;
/// Jobs that can run at once.
pub const MAX_JOBS: usize = 8;
/// The ring's travel time and the time a blob stays, as `Begin` tells the client (ms).
pub const RING_MS: u16 = 2000;
pub const SHOW_MS: u16 = 8000;
/// Players this much farther than the radius still see the ping.
pub const RANGE_EXTRA: i32 = 32;

/// Where a job is.
#[derive(Debug)]
enum Phase {
    /// Reading columns.
    Scan,
    /// Adding the cells to the bins (`coarse`: the second pass, at the coarse size).
    Bin { coarse: bool, at: usize, binner: Binner },
    /// The messages still to send.
    Send(VecDeque<Msg>),
}

/// One running scan.
#[derive(Debug)]
pub struct Job {
    pub id: u16,
    pub center: (i32, i32, i32),
    chunks: Vec<(i32, i32)>,
    next: usize,
    /// The next stack of column `next`.
    col: usize,
    cells: Vec<SonarCell>,
    skipped: u16,
    /// The budget units the scan has used so far (cells read, [`SKIP_COST`] a column left out).
    pub used: i64,
    /// The connections that were told `Begin`.
    recipients: Vec<u32>,
    phase: Phase,
}

impl Job {
    /// (columns done, columns in all).
    pub fn progress(&self) -> (usize, usize) {
        (self.next, self.chunks.len())
    }

    /// Whether the scan is over and the result is being binned or sent.
    pub fn scanned(&self) -> bool {
        !matches!(self.phase, Phase::Scan)
    }
}

/// What one tick may still do.
struct Budget {
    scan: i64,
    bin: usize,
    msgs: usize,
}

impl Job {
    /// This tick's share of the job: scans, bins and builds the messages, and returns the messages to send now. `done` is set when nothing is left.
    fn advance(&mut self, world: &mut World, b: &mut Budget, done: &mut bool) -> Vec<Msg> {
        let mut out = Vec::new();
        loop {
            match &mut self.phase {
                Phase::Scan => {
                    while b.scan > 0 && self.next < self.chunks.len() {
                        let (cx, cz) = self.chunks[self.next];
                        let before = b.scan;
                        if self.col == 0 && !sonar::can_scan(world, cx, cz) {
                            self.skipped = self.skipped.saturating_add(1);
                            self.next += 1;
                            b.scan -= SKIP_COST;
                            self.used += SKIP_COST;
                            continue;
                        }
                        self.col = sonar::scan_column_budget(world, cx, cz, self.center, sonar::RADIUS, self.col, &mut b.scan, &mut self.cells);
                        self.used += before - b.scan;
                        if self.col >= 256 {
                            self.col = 0;
                            self.next += 1;
                        }
                    }
                    if self.next < self.chunks.len() {
                        return out;
                    }
                    self.phase = Phase::Bin { coarse: false, at: 0, binner: Binner::new(self.center, sonar::BIN) };
                }
                Phase::Bin { coarse, at, binner } => {
                    let n = b.bin.min(self.cells.len() - *at);
                    binner.add(&self.cells[*at..*at + n]);
                    *at += n;
                    b.bin -= n;
                    if *at < self.cells.len() {
                        return out;
                    }
                    if !*coarse && binner.len() > sonar::MAX_BINS {
                        self.phase = Phase::Bin { coarse: true, at: 0, binner: Binner::new(self.center, sonar::BIN_COARSE) };
                        continue;
                    }
                    let edge = if *coarse { sonar::BIN_COARSE } else { sonar::BIN };
                    let Phase::Bin { binner, .. } = std::mem::replace(&mut self.phase, Phase::Send(VecDeque::new())) else { unreachable!() };
                    let mut bins = binner.finish();
                    self.cells = Vec::new();
                    let weights = sonar::pockets(&mut bins);
                    self.phase = Phase::Send(self.messages(&bins, &weights, edge));
                }
                Phase::Send(q) => {
                    while b.msgs > 0 {
                        let Some(m) = q.pop_front() else { break };
                        out.push(m);
                        b.msgs -= 1;
                    }
                    *done = q.is_empty();
                    return out;
                }
            }
        }
    }

    /// `Blobs`, `Pockets` and `End`, each message a few KB.
    fn messages(&self, bins: &[Bin], weights: &[u32], edge: i32) -> VecDeque<Msg> {
        let mut q = VecDeque::new();
        let blobs: Vec<Blob> = bins.iter().map(|b| blob_of(b, edge)).collect();
        for chunk in blobs.chunks(BLOBS_PER_MSG) {
            q.push_back(Msg::Blobs { id: self.id, bin: edge as u8, blobs: chunk.to_vec() });
        }
        for chunk in weights.chunks(POCKETS_PER_MSG) {
            q.push_back(Msg::Pockets { id: self.id, weights: chunk.to_vec() });
        }
        q.push_back(Msg::End { id: self.id, bins: bins.len().min(usize::from(u16::MAX)) as u16, skipped: self.skipped });
        q
    }
}

/// The jobs and the next ping id.
#[derive(Debug, Default)]
pub struct SonarState {
    pub jobs: Vec<Job>,
    next_id: u16,
}

fn payload(m: &Msg) -> Option<CustomPayload> {
    let data = ch::encode(m)?;
    Some(CustomPayload { channel: mc_net::JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) })
}

impl Net {
    /// `REGISTER` from player `idx`: when it lists `MCRS|Sonar` it knows the Sonar block: from now on it gets the block itself (not a note block) and the ping data. What
    /// it was sent before the `REGISTER` (the chunks may go out first) had the Sonar as a note block, so the Sonars it holds and in its inventory are sent again.
    pub(crate) fn sonar_register(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if self.players[idx].sonar_registered || !data.is_some_and(ch::registers) {
            return;
        }
        self.players[idx].sonar_registered = true;
        if !sonar::active() || !self.in_world(world, idx) {
            return;
        }
        let (tick, eid) = (self.ticks, self.players[idx].eid);
        let spots: Vec<(i32, i32, i32)> = world.be_list.clone();
        for (x, y, z) in spots {
            let key = (x >> 4, z >> 4);
            let held = self.chunk_map.holders.get(&key).is_some_and(|h| h.players.contains(&eid)) && !self.players[idx].pending_chunks.contains(&key);
            if held && world.get_block(x, y, z) == sonar::SONAR {
                let pkt = crate::data::block_update(world, x, y, z);
                self.send(idx, tick, &pkt);
            }
        }
        let holds = match world.entity_map.get(&eid) {
            Some(Entity::Player(p)) => {
                let m = p.open_menu.as_ref().unwrap_or(&p.menu);
                (0..m.slots()).any(|s| mc_core::menu::slot_of(&p.inventory, m, s).is_some_and(|i| i.id == sonar::SONAR)) || p.inventory.cursor.as_ref().is_some_and(|i| i.id == sonar::SONAR)
            }
            _ => false,
        };
        if holds {
            self.send_menu_contents(world, idx);
        }
    }

    /// After the world's tick: new jobs from the world's requests, then this tick's share of the scans. `world` is the dimension just ticked.
    pub(crate) fn sonar_tick(&mut self, world: &mut World) {
        let requests = std::mem::take(&mut world.sonar_requests);
        if !sonar::active() {
            self.sonar.jobs.clear();
            return;
        }
        if world.dimension != 0 {
            return;
        }
        for pos in requests {
            self.sonar_begin(world, pos);
        }
        let mut budget = Budget { scan: CELLS_PER_TICK, bin: BIN_CELLS_PER_TICK, msgs: MSGS_PER_TICK };
        let mut jobs = std::mem::take(&mut self.sonar.jobs);
        let mut keep = Vec::with_capacity(jobs.len());
        for mut job in jobs.drain(..) {
            // (a job nobody that can read it is connected for any more is not finished)
            job.recipients.retain(|&c| self.players.iter().any(|p| p.conn == c && p.sonar_registered));
            if job.recipients.is_empty() {
                continue;
            }
            let mut done = false;
            let msgs = job.advance(world, &mut budget, &mut done);
            for m in &msgs {
                self.sonar_send(world, &job.recipients, m);
            }
            if !done {
                keep.push(job);
            }
        }
        self.sonar.jobs = keep;
    }

    fn sonar_begin(&mut self, world: &mut World, center: (i32, i32, i32)) {
        if self.sonar.jobs.iter().any(|j| j.center == center) {
            return;
        }
        let reach = f64::from(sonar::RADIUS + RANGE_EXTRA);
        let (cx, cy, cz) = (f64::from(center.0) + 0.5, f64::from(center.1) + 0.5, f64::from(center.2) + 0.5);
        let mut recipients = Vec::new();
        for i in 0..self.players.len() {
            // (only a client that knows the channel is sent the ping: the others get nothing, and a ping nobody can read is not scanned)
            if !self.in_world(world, i) || !self.players[i].sonar_registered {
                continue;
            }
            if let Some(Entity::Player(p)) = world.entity_map.get(&self.players[i].eid) {
                let (dx, dy, dz) = (p.base.x - cx, p.base.y - cy, p.base.z - cz);
                if dx * dx + dy * dy + dz * dz <= reach * reach {
                    recipients.push(self.players[i].conn);
                }
            }
        }
        if recipients.is_empty() {
            return;
        }
        if self.sonar.jobs.len() >= MAX_JOBS {
            self.sonar.jobs.remove(0);
        }
        let id = self.sonar.next_id;
        self.sonar.next_id = self.sonar.next_id.wrapping_add(1);
        let begin = Msg::Begin { id, x: center.0, y: center.1, z: center.2, radius: sonar::RADIUS as u8, ring_ms: RING_MS, show_ms: SHOW_MS };
        self.sonar_send(world, &recipients, &begin);
        self.sonar.jobs.push(Job { id, center, chunks: sonar::chunk_order(center, sonar::RADIUS), next: 0, col: 0, cells: Vec::new(), skipped: 0, used: 0, recipients, phase: Phase::Scan });
    }

    /// One message to the recipients that are still connected, registered and in the world.
    fn sonar_send(&mut self, world: &World, conns: &[u32], m: &Msg) {
        let Some(pkt) = payload(m) else { return };
        let tick = self.ticks;
        for &conn in conns {
            if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
                if self.in_world(world, i) && self.players[i].sonar_registered {
                    self.send(i, tick, &pkt);
                }
            }
        }
    }
}

/// A bin as a blob: its fill (255 is a bin of light-0 cells only) and its centroid.
pub fn blob_of(b: &Bin, edge: i32) -> Blob {
    let full = 8 * edge * edge * edge;
    Blob {
        bx: b.bx,
        by: b.by,
        bz: b.bz,
        centroid: b.centroid,
        fill: ((b.eighths * 255 + full as u32 / 2) / full as u32).clamp(1, 255) as u8,
        inner: b.inner,
        pocket: b.pocket,
    }
}
