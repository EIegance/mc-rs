## D-pending: STAGE-DIRECT stages terrain bytes in a paged ring written by the mesh workers; on UMA the GPU copy stays

**What.** Design `docs/extensions/perf/STAGE-DIRECT-DESIGN.md` (CLIENT-PLAN-3 item 5, with GP-6's terrain part). One persistently mapped,
host-coherent `CpuToGpu` buffer per `Terrain`, cut into 16 KiB pages; a lease (any pages, not contiguous) is reserved and written by the worker
that made the layer and carried in `CompactLayer.staged`; the render thread only records ring -> arena copies and retires the lease with the
frame's tag. Reservations take a mutex among the workers; returns go through a never-blocking mpsc send, so the render thread never locks the
ring. A full ring, a mismatch or a main-thread mesh takes today's staging path in the same frame. On integrated GPUs the ring is GP-6's
"in place" staging; the GPU copy ring -> arena is kept.

**Why.** Pages instead of a FIFO: leases end out of order (evicted guesses, budget deferrals, replaced sections) and a FIFO would stall behind
its oldest hole. Mutex, not lock-free: < 1 us critical section among below-normal workers; what matters is that the render thread (the
limiter, woken late on busy machines) never waits on a preempted worker. Copy kept on UMA: the arena range is chosen on the render thread in
stream order and arenas move on growth; worker-side placement would lose the "same ranges, same frame" T0 proof and race growth.
