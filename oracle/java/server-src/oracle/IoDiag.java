package oracle;

import java.util.List;

import net.minecraft.server.world.ServerWorld;

/**
 * Diagnostics of the chunk-save race (PlayerProbe calls it only with {@code -Doracle.diag}: this class must not be
 * loaded otherwise - a class loaded from the jar draws two identity hashes on the loading thread): after each tick, {@code diag i:tick i:saveQueue
 * i:queuedChunks l:registered l:completed i:h1 i:h2 i:h3 i:h4} - the AnvilChunkStorage queue sizes, the File IO
 * Thread's task counters and four fresh identity hashes of this thread (HotSpot's per-thread xorshift state: four
 * consecutive outputs let a script count how many identity hashes the thread generated between two ticks).
 */
final class IoDiag {
    private IoDiag() {}

    /** Four fresh identity hashes of this thread at a labelled point: {@code dsample <label> i:h1 i:h2 i:h3 i:h4}. */
    static void sample(List<String> lines, String label) {
        StringBuilder sb = new StringBuilder("dsample " + label);
        for (int k = 0; k < 4; k++) sb.append(" i:").append(System.identityHashCode(new Object()));
        lines.add(sb.toString());
    }

    static void record(ServerWorld world, List<String> lines, int tick) throws Exception {
        java.lang.reflect.Field fs = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "storage");
        fs.setAccessible(true);
        Object storage = fs.get(world.chunkCache);
        java.lang.reflect.Field fq = Names.field(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "chunkSaveQueue");
        fq.setAccessible(true);
        java.lang.reflect.Field fc = Names.field(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "queuedChunks");
        fc.setAccessible(true);
        java.lang.reflect.Field fl = Names.field(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "lock");
        fl.setAccessible(true);
        int q, c;
        synchronized (fl.get(storage)) {
            q = ((List<?>) fq.get(storage)).size();
            c = ((java.util.Set<?>) fc.get(storage)).size();
        }
        java.lang.reflect.Field fr = Names.field(net.minecraft.world.chunk.storage.io.ChunkIo.class, "registered");
        fr.setAccessible(true);
        java.lang.reflect.Field fd = Names.field(net.minecraft.world.chunk.storage.io.ChunkIo.class, "completed");
        fd.setAccessible(true);
        Object io = net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE;
        StringBuilder sb = new StringBuilder("diag i:" + tick + " i:" + q + " i:" + c + " l:" + fr.getLong(io) + " l:" + fd.getLong(io));
        for (int k = 0; k < 4; k++) sb.append(" i:").append(System.identityHashCode(new Object()));
        lines.add(sb.toString());
    }
}
