"""Product-code survivors of s12b_queue.py, rerun against the unit tests (-k integrated)."""
MUTS = [
    ('crates/mc-server/src/lib.rs', '                if !memory && self.contain_packet_panic(world, conn, &*payload) {', '                if !memory || self.contain_packet_panic(world, conn, &*payload) {'),
    ('crates/mc-server/src/lib.rs', '        if memory && handled_count >= MEMORY_PACKETS_PER_TICK - 1 {', '        if memory || handled_count >= MEMORY_PACKETS_PER_TICK - 1 {'),
    ('crates/mc-server/src/lib.rs', '        if memory && queue_empty {', '        if memory || queue_empty {'),
]
