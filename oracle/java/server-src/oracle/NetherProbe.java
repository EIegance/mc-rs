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
 *
 * Then a fresh FortressStructure (own empty saved data) over chunks -40..40 around (0, 0) as getChunk calls it, its
 * starts in the HashMap's order (structmap / structstart, as StructureProbe), and 300 starts made directly from a
 * seeded Random at chunks anywhere (structlayout Fortress seed cx cz nbt nextLong-after).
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
        net.minecraft.world.gen.structure.FortressStructure fs = new net.minecraft.world.gen.structure.FortressStructure();
        Names.field(net.minecraft.world.gen.structure.StructureFeature.class, "savedData").set(fs, new net.minecraft.world.gen.feature.SavedFeatureData("Fortress"));
        out.write("structgrid i:-40 i:-40 i:40 i:40\n");
        for (int cx = -40; cx <= 40; cx++)
            for (int cz = -40; cz <= 40; cz++) fs.place(null, nether, cx, cz, null);
        @SuppressWarnings("unchecked")
        java.util.Map<Long, net.minecraft.world.gen.structure.StructureStart> map = (java.util.Map<Long, net.minecraft.world.gen.structure.StructureStart>)
                Names.field(net.minecraft.world.gen.structure.StructureFeature.class, "structures").get(fs);
        out.write("structmap Fortress i:" + map.size() + "\n");
        for (net.minecraft.world.gen.structure.StructureStart st : map.values())
            out.write("structstart Fortress i:" + st.getChunkX() + " i:" + st.getChunkZ() + " x:" + nbtHex(st.toNbt(st.getChunkX(), st.getChunkZ())) + "\n");
        java.util.Random g = new java.util.Random(20131002L);
        for (int k = 0; k < 300; k++) {
            long seed = g.nextLong();
            int cx = g.nextInt(2001) - 1000, cz = g.nextInt(2001) - 1000;
            java.util.Random rnd = new java.util.Random(seed);
            net.minecraft.world.gen.structure.StructureStart st = new net.minecraft.world.gen.structure.FortressStructure.Start(nether, rnd, cx, cz);
            out.write("structlayout Fortress l:" + seed + " i:" + cx + " i:" + cz + " x:" + nbtHex(st.toNbt(cx, cz)) + " l:" + rnd.nextLong() + "\n");
        }
    }

    private static String nbtHex(net.minecraft.nbt.NbtCompound n) throws java.io.IOException {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        StringBuilder sb = new StringBuilder();
        for (byte x : bo.toByteArray()) sb.append(Character.forDigit(x >> 4 & 15, 16)).append(Character.forDigit(x & 15, 16));
        return sb.toString();
    }
}
