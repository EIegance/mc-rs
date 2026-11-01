//! The cave x-ray's volume (ST-VK): the bookkeeping of a sparse brick grid ([`BrickMap`], pure CPU) and the GPU buffers it drives ([`Volume`]).
//!
//! The volume covers a region of `n x n` chunks and `y_bricks` brick rows. A brick is 16^3 cells of one byte (the class of the cell). Bricks with nothing but
//! solid rock are not stored: the table says EMPTY and the shader steps over them in one go. The table is laid out `(z * n + x) * y_bricks + y`, so a chunk's
//! column of bricks is contiguous and one small copy updates it.

use std::collections::HashMap;
use std::sync::Arc;

use ash::vk;

use super::pipes::Pipes;
use super::util::{self, GpuBuffer, HostBuffer};
use super::{SceneParams, VolumeChunk, VolumeSetup, XrayParams};
use crate::device::Device;
use crate::error::VkError;

/// Marks a table cell without a brick.
pub const EMPTY: u32 = 0xffff_ffff;
/// Cells per brick side.
pub const BRICK: u32 = 16;
/// Bytes of a brick.
pub const BRICK_BYTES: usize = 4096;
/// The most bricks the pool holds.
pub const MAX_POOL_BRICKS: u32 = 16384;

/// A change the GPU copy must make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Write `values` to the table from cell `first`.
    Table { first: u32, values: Vec<u32> },
    /// Write a brick's classes to pool slot `slot`.
    Pool { slot: u32, data: Vec<u8> },
}

/// Which table cell and pool slots hold what.
pub struct BrickMap {
    setup: VolumeSetup,
    table: Vec<u32>,
    free: Vec<u32>,
    pool_cap: u32,
    columns: HashMap<(i32, i32), Vec<u32>>,
    /// Bricks refused because the pool was full.
    pub dropped: usize,
}

impl BrickMap {
    pub fn new(setup: VolumeSetup) -> BrickMap {
        let cells = (setup.n * setup.n * setup.y_bricks) as usize;
        let pool_cap = (cells as u32).clamp(1, MAX_POOL_BRICKS);
        BrickMap { setup, table: vec![EMPTY; cells], free: (0..pool_cap).rev().collect(), pool_cap, columns: HashMap::new(), dropped: 0 }
    }

    pub fn setup(&self) -> VolumeSetup {
        self.setup
    }

    pub fn table_len(&self) -> usize {
        self.table.len()
    }

    pub fn pool_cap(&self) -> u32 {
        self.pool_cap
    }

    /// Bricks in use.
    pub fn live(&self) -> usize {
        (self.pool_cap as usize) - self.free.len()
    }

    pub fn table(&self) -> &[u32] {
        &self.table
    }

    fn column_index(&self, cx: i32, cz: i32) -> Option<usize> {
        let (lx, lz) = (cx - self.setup.cx0, cz - self.setup.cz0);
        let n = self.setup.n as i32;
        if lx < 0 || lz < 0 || lx >= n || lz >= n {
            return None;
        }
        Some((lz as usize * n as usize + lx as usize) * self.setup.y_bricks as usize)
    }

    fn release(&mut self, key: (i32, i32)) {
        if let Some(old) = self.columns.remove(&key) {
            self.free.extend(old.into_iter().filter(|s| *s != EMPTY));
        }
    }

    /// Replaces a chunk's bricks. A chunk outside the region gives no operations.
    pub fn set_chunk(&mut self, c: &VolumeChunk) -> Vec<Op> {
        let Some(first) = self.column_index(c.cx, c.cz) else { return Vec::new() };
        let yb = self.setup.y_bricks as usize;
        self.release((c.cx, c.cz));
        let mut ops = Vec::new();
        let mut col = vec![EMPTY; yb];
        for (by, data) in &c.bricks {
            let by = *by as usize;
            if by >= yb || data.len() != BRICK_BYTES {
                continue;
            }
            let Some(slot) = self.free.pop() else {
                self.dropped += 1;
                continue;
            };
            col[by] = slot;
            ops.push(Op::Pool { slot, data: data.clone() });
        }
        self.table[first..first + yb].copy_from_slice(&col);
        ops.push(Op::Table { first: first as u32, values: col.clone() });
        if col.iter().any(|s| *s != EMPTY) {
            self.columns.insert((c.cx, c.cz), col);
        }
        ops
    }

    /// Clears the chunks outside the rectangle `(x0, z0, x1, z1)` (chunk coordinates, inclusive).
    pub fn keep(&mut self, x0: i32, z0: i32, x1: i32, z1: i32) -> Vec<Op> {
        let gone: Vec<(i32, i32)> = self.columns.keys().filter(|k| k.0 < x0 || k.0 > x1 || k.1 < z0 || k.1 > z1).copied().collect();
        let yb = self.setup.y_bricks as usize;
        let mut ops = Vec::new();
        for k in gone {
            if let Some(first) = self.column_index(k.0, k.1) {
                self.release(k);
                self.table[first..first + yb].fill(EMPTY);
                ops.push(Op::Table { first: first as u32, values: vec![EMPTY; yb] });
            }
        }
        ops
    }
}

/// The volume on the GPU: a table and a pool of bricks, drawn by `studio_xray.wgsl`.
pub struct Volume {
    device: Arc<Device>,
    pipes: Arc<Pipes>,
    pub map: BrickMap,
    table: GpuBuffer,
    pool: GpuBuffer,
    descriptor_pool: vk::DescriptorPool,
    set1: vk::DescriptorSet,
    /// The table still has to be filled with EMPTY.
    fresh: bool,
}

impl Volume {
    pub fn new(device: &Arc<Device>, pipes: &Arc<Pipes>, setup: VolumeSetup) -> Result<Volume, VkError> {
        let map = BrickMap::new(setup);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let table = GpuBuffer::new(device, map.table_len() as u64 * 4, usage, "xray brick table")?;
        let pool = GpuBuffer::new(device, map.pool_cap() as u64 * BRICK_BYTES as u64, usage, "xray brick pool")?;
        let descriptor_pool = util::pool(device, 1, &[(vk::DescriptorType::STORAGE_BUFFER, 2)], false)?;
        let set1 = util::alloc_set(device, descriptor_pool, pipes.xray_set1_layout)?;
        util::write_buffer(device, set1, 0, vk::DescriptorType::STORAGE_BUFFER, table.buffer, table.size);
        util::write_buffer(device, set1, 1, vk::DescriptorType::STORAGE_BUFFER, pool.buffer, pool.size);
        Ok(Volume { device: device.clone(), pipes: pipes.clone(), map, table, pool, descriptor_pool, set1, fresh: true })
    }

    /// Records the copies of `ops` (staged at `*cursor` in `staging`, which the caller sized for them) into `cmd` (outside a rendering scope).
    pub fn apply(&mut self, cmd: vk::CommandBuffer, staging: &mut HostBuffer, cursor: &mut u64, ops: &[Op]) -> Result<(), VkError> {
        let d = self.device.raw();
        if self.fresh {
            // SAFETY: `cmd` is recording outside a rendering scope; the buffer is alive
            unsafe { d.cmd_fill_buffer(cmd, self.table.buffer, 0, vk::WHOLE_SIZE, EMPTY) };
            self.fresh = false;
        }
        for op in ops {
            let (dst, dst_off, bytes): (vk::Buffer, u64, Vec<u8>) = match op {
                Op::Table { first, values } => (self.table.buffer, *first as u64 * 4, values.iter().flat_map(|v| v.to_le_bytes()).collect()),
                Op::Pool { slot, data } => (self.pool.buffer, *slot as u64 * BRICK_BYTES as u64, data.clone()),
            };
            staging.write(*cursor, &bytes)?;
            let region = [vk::BufferCopy::default().src_offset(*cursor).dst_offset(dst_off).size(bytes.len() as u64)];
            // SAFETY: as above; the regions lie inside both buffers (the map hands out only valid cells and slots)
            unsafe { d.cmd_copy_buffer(cmd, staging.buffer, dst, &region) };
            *cursor += bytes.len().next_multiple_of(4) as u64;
        }
        Ok(())
    }

    /// The staging bytes `ops` need.
    pub fn staging_bytes(ops: &[Op]) -> u64 {
        ops.iter()
            .map(|o| match o {
                Op::Table { values, .. } => values.len() * 4,
                Op::Pool { data, .. } => data.len(),
            })
            .sum::<usize>() as u64
            + 8 * ops.len() as u64
    }

    /// Draws the volume over the finished scene (inside a rendering scope on the scene colour, no depth). `set0` is the frame's globals set.
    pub fn record(&self, cmd: vk::CommandBuffer, set0: vk::DescriptorSet, params: &SceneParams, x: &XrayParams) {
        let s = self.map.setup();
        let origin = [(s.cx0 * 16 - params.anchor.0) as f32, 0.0, (s.cz0 * 16 - params.anchor.1) as f32, 0.0];
        let mut push = [0u8; 48];
        for (i, v) in origin.iter().enumerate() {
            push[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in [s.n as i32, s.y_bricks as i32, s.n as i32, 0].iter().enumerate() {
            push[16 + i * 4..16 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in [x.fade, x.cave, x.fluid, x.ore].iter().enumerate() {
            push[32 + i * 4..32 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        let d = self.device.raw();
        // SAFETY: `cmd` is recording inside a rendering scope whose attachments match the pipeline; the sets are alive
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.xray);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.xray_layout, 0, &[set0, self.set1], &[]);
            d.cmd_push_constants(cmd, self.pipes.xray_layout, vk::ShaderStageFlags::FRAGMENT, 0, &push);
            d.cmd_draw(cmd, 3, 1, 0, 0);
        }
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        // SAFETY: the host waits for the device before it drops a scene
        unsafe { self.device.raw().destroy_descriptor_pool(self.descriptor_pool, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> VolumeSetup {
        VolumeSetup { cx0: -2, cz0: 3, n: 4, y_bricks: 8 }
    }

    fn chunk(cx: i32, cz: i32, rows: &[u32]) -> VolumeChunk {
        VolumeChunk { cx, cz, bricks: rows.iter().map(|r| (*r, vec![*r as u8 + 1; BRICK_BYTES])).collect() }
    }

    #[test]
    fn a_chunk_writes_its_column_in_one_contiguous_table_run() {
        let mut m = BrickMap::new(setup());
        assert_eq!(m.table_len(), 4 * 4 * 8);
        let ops = m.set_chunk(&chunk(-1, 4, &[0, 3]));
        // two bricks and one table run
        assert_eq!(ops.iter().filter(|o| matches!(o, Op::Pool { .. })).count(), 2);
        let run = ops.iter().find_map(|o| if let Op::Table { first, values } = o { Some((*first, values.clone())) } else { None }).unwrap();
        // lx = 1, lz = 1: (1 * 4 + 1) * 8
        assert_eq!(run.0, 40);
        assert_eq!(run.1.len(), 8);
        assert_ne!(run.1[0], EMPTY);
        assert_eq!(run.1[1], EMPTY);
        assert_ne!(run.1[3], EMPTY);
        assert_eq!(&m.table()[40..48], &run.1[..]);
        assert_eq!(m.live(), 2);
    }

    #[test]
    fn replacing_a_chunk_frees_its_old_bricks_and_clearing_it_frees_them_all() {
        let mut m = BrickMap::new(setup());
        m.set_chunk(&chunk(0, 3, &[1, 2, 3]));
        assert_eq!(m.live(), 3);
        m.set_chunk(&chunk(0, 3, &[5]));
        assert_eq!(m.live(), 1);
        let ops = m.set_chunk(&VolumeChunk { cx: 0, cz: 3, bricks: Vec::new() });
        assert_eq!(m.live(), 0);
        assert_eq!(ops.len(), 1);
        assert!(m.table().iter().all(|t| *t == EMPTY));
    }

    #[test]
    fn a_chunk_outside_the_region_or_a_bad_brick_is_ignored() {
        let mut m = BrickMap::new(setup());
        assert!(m.set_chunk(&chunk(40, 3, &[0])).is_empty());
        assert!(m.set_chunk(&chunk(-2, 2, &[0])).is_empty());
        // a brick row past the top and a short brick are skipped, the good one is kept
        let c = VolumeChunk { cx: 0, cz: 3, bricks: vec![(99, vec![1; BRICK_BYTES]), (1, vec![1; 10]), (2, vec![1; BRICK_BYTES])] };
        m.set_chunk(&c);
        assert_eq!(m.live(), 1);
    }

    #[test]
    fn keep_clears_the_columns_outside_the_rectangle() {
        let mut m = BrickMap::new(setup());
        for cx in -2..2 {
            m.set_chunk(&chunk(cx, 3, &[0, 1]));
        }
        assert_eq!(m.live(), 8);
        let ops = m.keep(-1, 3, 0, 3);
        assert_eq!(ops.len(), 2);
        assert_eq!(m.live(), 4);
    }

    #[test]
    fn a_full_pool_drops_bricks_instead_of_crashing() {
        let mut m = BrickMap::new(VolumeSetup { cx0: 0, cz0: 0, n: 1, y_bricks: 2 });
        assert_eq!(m.pool_cap(), 2);
        m.set_chunk(&chunk(0, 0, &[0, 1]));
        assert_eq!(m.live(), 2);
        // the same chunk again: the old bricks go back first, so it still fits
        m.set_chunk(&chunk(0, 0, &[0, 1]));
        assert_eq!(m.dropped, 0);
        // a second column that does not exist cannot add; a tall request beyond the pool drops
        let mut small = BrickMap::new(VolumeSetup { cx0: 0, cz0: 0, n: 1, y_bricks: 1 });
        small.set_chunk(&VolumeChunk { cx: 0, cz: 0, bricks: vec![(0, vec![1; BRICK_BYTES]), (0, vec![2; BRICK_BYTES])] });
        assert_eq!(small.dropped, 1);
    }

    #[test]
    fn staging_bytes_cover_every_operation() {
        let mut m = BrickMap::new(setup());
        let ops = m.set_chunk(&chunk(0, 3, &[0, 1]));
        assert!(Volume::staging_bytes(&ops) >= (2 * BRICK_BYTES + 8 * 4) as u64);
    }
}
