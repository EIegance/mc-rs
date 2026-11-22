//! GP-6, the iGPU memory path: on a unified-memory device (the CPU and the GPU share one memory) the vertex arenas are made in memory the CPU can map
//! (DEVICE_LOCAL | HOST_VISIBLE | HOST_COHERENT) and a section's bytes are written straight into its range, without the staging buffer and the
//! `vkCmdCopyBuffer` behind it. Discrete GPUs keep the `GpuOnly` arenas and the staged copies (a mapped arena there is PCIe memory: slower to draw from).
//!
//! Switches (diagnostics, not settings): `MC_CP3_OFF=gp6` puts the staged path back on every device; `MC_GP6_FORCE_UMA=1` takes the in-place path on any
//! device that has a mappable device-local memory type (the RTX's resizable BAR, for the tests of the path on a machine without an iGPU).

use gpu_allocator::MemoryLocation;

use crate::caps::Caps;

/// Whether a device is unified-memory: an integrated GPU (or a software one, lavapipe) whose DEVICE_LOCAL | HOST_VISIBLE | HOST_COHERENT memory
/// is the device-local heap itself (`dl_hv_coherent_heap`: the largest heap holding such a type, `largest_dl_heap`: the largest DEVICE_LOCAL heap).
/// An AMD APU whose carve-out is a second, smaller heap is not taken: its mappable window is not where the arenas would live.
pub fn is_uma(integrated_or_software: bool, dl_hv_coherent_heap: u64, largest_dl_heap: u64) -> bool {
    integrated_or_software && dl_hv_coherent_heap > 0 && dl_hv_coherent_heap >= largest_dl_heap
}

/// The decision of the in-place path from the switches and the device: `off` is `MC_CP3_OFF` has `gp6`, `force` is `MC_GP6_FORCE_UMA=1`.
pub fn decide(off: bool, force: bool, uma: bool, dl_hv_coherent_heap: u64) -> bool {
    if off {
        return false;
    }
    if force {
        return dl_hv_coherent_heap > 0;
    }
    uma
}

/// [`decide`] for a device, with the switches read from the environment.
pub fn in_place(caps: &Caps) -> bool {
    let off = std::env::var("MC_CP3_OFF").is_ok_and(|v| v.split(',').any(|s| s.trim() == "gp6"));
    let force = std::env::var("MC_GP6_FORCE_UMA").is_ok_and(|v| v == "1");
    decide(off, force, caps.memory.uma, caps.memory.device_local_host_coherent_bytes)
}

/// Where a vertex arena is made: `CpuToGpu` (DEVICE_LOCAL | HOST_VISIBLE | HOST_COHERENT where the device has it) for the in-place path, else `GpuOnly`.
pub fn arena_location(in_place: bool) -> MemoryLocation {
    if in_place {
        MemoryLocation::CpuToGpu
    } else {
        MemoryLocation::GpuOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn an_integrated_gpu_whose_mappable_memory_is_the_device_heap_is_uma() {
        assert!(is_uma(true, 8 * GIB, 8 * GIB));
        // a discrete GPU with a resizable BAR has the window but is not one memory
        assert!(!is_uma(false, 16 * GIB, 16 * GIB));
        // an APU with a small carve-out heap that holds the mappable type: the heap is smaller than the largest device-local one
        assert!(!is_uma(true, GIB / 4, 2 * GIB));
        // nothing mappable
        assert!(!is_uma(true, 0, 8 * GIB));
    }

    #[test]
    fn the_switches_decide_over_the_device() {
        assert!(decide(false, false, true, GIB));
        assert!(!decide(false, false, false, GIB));
        // the off switch wins over everything
        assert!(!decide(true, true, true, GIB));
        // the force needs a mappable device-local type
        assert!(decide(false, true, false, GIB));
        assert!(!decide(false, true, false, 0));
    }

    #[test]
    fn the_arena_location_follows_the_path() {
        assert!(matches!(arena_location(true), MemoryLocation::CpuToGpu));
        assert!(matches!(arena_location(false), MemoryLocation::GpuOnly));
    }
}
