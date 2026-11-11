//! SPAWN-SONAR slice SN-2 (`docs/extensions/spawn-sonar/PLAN.md` section 3; extension `sonar`, default on; not vanilla): the scan job behind a Sonar's ping and its
//! `MCRS|Sonar` messages.
//!
//! A Sonar (the block, `mc_core::sonar`) asks for a ping by pushing its position on `World::sonar_requests`; after the world's tick [`Net::sonar_tick`] drains the queue:
//!
//! - **Overworld and the Deep only** (user 2026-11-11): a request from another dimension is dropped. **Off** (`sonar` false): the queue is emptied and nothing is sent.
//! - **No cooldown.** The fuel is the limit (the block burns redstone dust, `mc_core::sonar`). A request for a position whose job still runs is dropped, so a held
//!   right-click cannot pile jobs up; at most [`MAX_JOBS`] run at once (the oldest request goes first when the table is full).
//! - A job is made when a player of the world is within `radius + 32` of the block (the same ones get `Begin` at once, then the result); nobody there: no scan.
//! - **Budget**: [`CHUNKS_PER_TICK`] chunk columns per tick across all jobs, nearest first (a constant, not a setting: deterministic). A column is scanned only when it and its
//!   four neighbours are loaded; the others count as `skipped`. The job never loads or generates a chunk.
//! - When the last column is done: bins, pockets, then `Blobs` (at most 2000 a message), `Pockets` and `End` go to the recipients still in the world.

use crate::Net;
use mc_core::entity::Entity;
use mc_core::sonar::{self, Bin, SonarCell};
use mc_core::world::World;
use mc_net::sonar_channel::{self as ch, Blob, Msg};
use mc_net::packets::*;
use mc_net::packets_gen::*;

/// Chunk columns scanned per server tick, over all jobs (one column is 16 x 16 x about 200 cells: a few ms for the lot).
pub const CHUNKS_PER_TICK: usize = 8;
/// Jobs that can run at once.
pub const MAX_JOBS: usize = 8;
/// The ring's travel time and the time a blob stays, as `Begin` tells the client (ms).
pub const RING_MS: u16 = 2000;
pub const SHOW_MS: u16 = 8000;
/// Players this much farther than the radius still see the ping.
pub const RANGE_EXTRA: i32 = 32;

/// One running scan.
#[derive(Debug)]
pub struct Job {
    pub id: u16,
    pub center: (i32, i32, i32),
    chunks: Vec<(i32, i32)>,
    next: usize,
    cells: Vec<SonarCell>,
    skipped: u16,
    /// The connections that were told `Begin`.
    recipients: Vec<u32>,
}

impl Job {
    /// (columns done, columns in all).
    pub fn progress(&self) -> (usize, usize) {
        (self.next, self.chunks.len())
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
        let mut budget = CHUNKS_PER_TICK;
        let mut done: Vec<usize> = Vec::new();
        for ji in 0..self.sonar.jobs.len() {
            let job = &mut self.sonar.jobs[ji];
            while budget > 0 && job.next < job.chunks.len() {
                let (cx, cz) = job.chunks[job.next];
                job.next += 1;
                budget -= 1;
                if sonar::can_scan(world, cx, cz) {
                    sonar::scan_column(world, cx, cz, job.center, sonar::RADIUS, &mut job.cells);
                } else {
                    job.skipped = job.skipped.saturating_add(1);
                }
            }
            if job.next >= job.chunks.len() {
                done.push(ji);
            }
            if budget == 0 {
                break;
            }
        }
        for ji in done.into_iter().rev() {
            let job = self.sonar.jobs.remove(ji);
            self.sonar_finish(world, job);
        }
    }

    fn sonar_begin(&mut self, world: &mut World, center: (i32, i32, i32)) {
        if self.sonar.jobs.iter().any(|j| j.center == center) {
            return;
        }
        let reach = f64::from(sonar::RADIUS + RANGE_EXTRA);
        let (cx, cy, cz) = (f64::from(center.0) + 0.5, f64::from(center.1) + 0.5, f64::from(center.2) + 0.5);
        let mut recipients = Vec::new();
        for i in 0..self.players.len() {
            if !self.in_world(world, i) {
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
        self.sonar.jobs.push(Job { id, center, chunks: sonar::chunk_order(center, sonar::RADIUS), next: 0, cells: Vec::new(), skipped: 0, recipients });
    }

    fn sonar_finish(&mut self, world: &World, job: Job) {
        let (mut bins, edge) = sonar::bin_for_ping(&job.cells, job.center);
        let weights = sonar::pockets(&mut bins);
        let blobs: Vec<Blob> = bins.iter().map(|b| blob_of(b, edge)).collect();
        for chunk in blobs.chunks(ch::MAX_BLOBS) {
            self.sonar_send(world, &job.recipients, &Msg::Blobs { id: job.id, bin: edge as u8, blobs: chunk.to_vec() });
        }
        for chunk in weights.chunks(ch::MAX_POCKETS) {
            self.sonar_send(world, &job.recipients, &Msg::Pockets { id: job.id, weights: chunk.to_vec() });
        }
        self.sonar_send(world, &job.recipients, &Msg::End { id: job.id, bins: bins.len().min(usize::from(u16::MAX)) as u16, skipped: job.skipped });
    }

    /// One message to the recipients that are still connected and in the world.
    fn sonar_send(&mut self, world: &World, conns: &[u32], m: &Msg) {
        let Some(pkt) = payload(m) else { return };
        let tick = self.ticks;
        for &conn in conns {
            if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
                if self.in_world(world, i) {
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
