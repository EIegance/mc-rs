package oracle;

import java.util.HashSet;
import java.util.List;
import java.util.Set;

import net.minecraft.server.world.ServerWorld;

/**
 * Population order oracle (ServerProbe mode {@code popworld <variant>}, suites worldpopvan / worldpopring).
 *
 * Chunk population depends on the ORDER chunks are loaded (a feature spills into the neighbour chunks and sees what
 * is already there; the big oak generator keeps per-biome state, D31). After the spawn area, a player is moved east
 * one chunk at a time along chunk z = -16 from chunk x = 42 to 56 (a teleport to the start), view radius 8, and the
 * chunks it would see are loaded through the chunk cache in the order of one of two models:
 *
 * <ul>
 * <li>{@code vanilla}: {@code ChunkMap.addPlayer} / {@code movePlayer}: the whole square (x outer, z inner) at the
 *     start, then at every step the chunks entering the view, x outer, z inner.</li>
 * <li>{@code ring}: the Rust sandbox's single-player loop: at every position the missing chunks nearest first
 *     (Chebyshev rings, x outer, z inner within a ring).</li>
 * </ul>
 *
 * The world is then saved and dumped as usual (worldchunk records), plus one {@code poploads} record with the number
 * of loads made.
 */
final class PopOrderProbe {
    static final int VIEW = 8;
    static final int START_X = 42, END_X = 56, Z = -16;

    private PopOrderProbe() {}

    static void load(ServerWorld w, String variant, List<String> lines) {
        Set<Long> seen = new HashSet<Long>();
        int[] n = {0};
        if (variant.equals("vanilla")) {
            for (int gx = START_X - VIEW; gx <= START_X + VIEW; gx++)
                for (int gz = Z - VIEW; gz <= Z + VIEW; gz++) get(w, seen, n, gx, gz);
            for (int cx = START_X + 1; cx <= END_X; cx++) {
                int ox = cx - 1;
                for (int gx = cx - VIEW; gx <= cx + VIEW; gx++)
                    for (int gz = Z - VIEW; gz <= Z + VIEW; gz++)
                        if (!within(gx, gz, ox, Z, VIEW)) get(w, seen, n, gx, gz);
            }
        } else if (variant.equals("ring")) {
            for (int cx = START_X; cx <= END_X; cx++)
                for (int r = 0; r <= VIEW; r++)
                    for (int dx = -r; dx <= r; dx++)
                        for (int dz = -r; dz <= r; dz++) {
                            if (Math.max(Math.abs(dx), Math.abs(dz)) != r) continue;
                            get(w, seen, n, cx + dx, Z + dz);
                        }
        } else {
            throw new IllegalArgumentException("popworld variant " + variant);
        }
        lines.add("poploads i:" + n[0]);
    }

    /** ChunkMap.isChunkWithinView. */
    private static boolean within(int cx, int cz, int px, int pz, int v) {
        int dx = cx - px, dz = cz - pz;
        if (dx < -v || dx > v) return false;
        return dz >= -v && dz <= v;
    }

    /** ChunkHolder's constructor (a new holder loads the chunk), or the sandbox's "not loaded yet" test. */
    private static void get(ServerWorld w, Set<Long> seen, int[] n, int x, int z) {
        if (!seen.add(((long) x << 32) ^ (z & 0xFFFFFFFFL))) return;
        w.chunkCache.loadChunk(x, z);
        n[0]++;
    }
}
