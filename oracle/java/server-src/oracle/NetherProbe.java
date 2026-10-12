package oracle;

import java.io.Writer;

import net.minecraft.server.world.ServerWorld;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.gen.chunk.NetherChunkGenerator;

/**
 * Nether raw generation oracle (suite worldnether): a fresh NetherChunkGenerator on the live server's Nether world
 * (worlds[1]: its biome source and seed), getChunk for a 13 x 13 square around (0, 0) and a few far chunks, in that
 * order (the generator's Random is reseeded per chunk, the carver per call: order does not matter, but it is kept).
 *
 *   netherraw i:cx i:cz x:blocks     32768 bytes, index x << 11 | z << 7 | y (y < 128)
 */
final class NetherProbe {

    private final Writer out;
    private final ServerWorld nether;

    NetherProbe(Writer out, ServerWorld nether) {
        this.out = out;
        this.nether = nether;
    }

    void run() throws Exception {
        NetherChunkGenerator gen = new NetherChunkGenerator(nether, nether.getSeed());
        java.util.List<int[]> chunks = new java.util.ArrayList<int[]>();
        for (int cx = -6; cx <= 6; cx++)
            for (int cz = -6; cz <= 6; cz++) chunks.add(new int[]{cx, cz});
        int[][] far = {{100, -37}, {-2000, 1500}, {31250, 31250}, {-58594, 12}, {7, -300000}};
        for (int[] f : far) chunks.add(f);
        StringBuilder hex = new StringBuilder();
        for (int[] c : chunks) {
            WorldChunk ch = gen.getChunk(c[0], c[1]);
            hex.setLength(0);
            for (int x = 0; x < 16; x++)
                for (int z = 0; z < 16; z++)
                    for (int y = 0; y < 128; y++) {
                        int b = ch.getBlockAt(x, y, z) & 255;
                        hex.append(Character.forDigit(b >> 4, 16)).append(Character.forDigit(b & 15, 16));
                    }
            out.write("netherraw i:" + c[0] + " i:" + c[1] + " x:" + hex + "\n");
        }
    }
}
