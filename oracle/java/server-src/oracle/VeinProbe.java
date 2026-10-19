package oracle;

import java.io.IOException;
import java.io.Writer;
import java.util.Random;

import net.minecraft.block.Block;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.Vec3i;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.gen.feature.VeinFeature;

/**
 * Vein oracle (suite worldveins): {@code VeinFeature} (WorldGenMinable) placed on the real ServerWorld, many times,
 * in two fabricated volumes that the probe fills itself: 4x4 chunks of stone next to the spawn chunk (the overworld
 * ores, dirt, gravel and monster eggs) and 4x4 chunks of netherrack further out (quartz in the Nether's target).
 * Each vein's centre is in the middle chunk of its volume at x, z = chunk edge or interior, y = bottom, top or
 * anywhere, so every box it can reach lies inside the volume. The probe checks the box is pristine before the vein,
 * records the vein, then puts the changed cells back to the target block.
 *
 * <p>Records:
 * <pre>
 * veinsite i:&lt;target&gt; i:&lt;cx0&gt; i:&lt;cz0&gt;     the volume: chunks cx0..cx0+3, cz0..cz0+3 filled with target (meta 0)
 * veinop i:&lt;k&gt; i:&lt;block&gt; i:&lt;size&gt; i:&lt;replaceable&gt; i:&lt;x&gt; i:&lt;y&gt; i:&lt;z&gt; l:&lt;seed&gt; i:&lt;returned&gt; i:&lt;boxhash&gt; i:&lt;n&gt; l:&lt;next&gt;
 *     the box x-2..x+17, z-2..z+17, y-14..y+14 (clipped to 0..127), in x, y, z order: boxhash = h*31+id, h*31+meta over
 *     its cells after the vein (h starts at 1, int arithmetic); n = the changed cells; next = nextLong() of the Random
 *     after place
 * veincells i:&lt;k&gt; (i:&lt;x&gt; i:&lt;y&gt; i:&lt;z&gt; i:&lt;id&gt; i:&lt;meta&gt;)...   the changed cells of vein k, in box order (k % 16 == 0 only)
 * </pre>
 */
final class VeinProbe {

    static final int VEINS = 960;
    private static final int BOX_LOW = -2, BOX_HIGH = 17, BOX_Y = 14;

    private final Writer out;
    private final ServerWorld world;

    VeinProbe(Writer out, ServerWorld world) {
        this.out = out;
        this.world = world;
    }

    private void rec(String line) throws IOException {
        out.write(line);
        out.write('\n');
    }

    /** Fills the 4x4 chunks from cx0, cz0 with {@code block} (meta 0), every y 0..127. */
    private void fill(int cx0, int cz0, int block) {
        WorldChunk[] chunks = new WorldChunk[16];
        for (int i = 0; i < 16; i++) chunks[i] = world.getChunkAt(cx0 + i / 4, cz0 + i % 4);
        for (WorldChunk c : chunks)
            for (int lx = 0; lx < 16; lx++)
                for (int lz = 0; lz < 16; lz++)
                    for (int y = 0; y < 128; y++) c.setBlockWithMetadataAt(lx, y, lz, block, 0);
    }

    void run() throws Exception {
        Vec3i spawn = world.getSpawnPoint();
        int sx = spawn.x >> 4, sz = spawn.z >> 4;
        int stoneCx = sx - 1, stoneCz = sz - 1;
        int netherCx = sx + 3, netherCz = sz - 1;
        fill(stoneCx, stoneCz, Block.STONE.id);
        rec("veinsite i:" + Block.STONE.id + " i:" + stoneCx + " i:" + stoneCz);
        fill(netherCx, netherCz, Block.NETHERRACK.id);
        rec("veinsite i:" + Block.NETHERRACK.id + " i:" + netherCx + " i:" + netherCz);

        // {block, size} of the overworld veins (FeatureDecorator's and the biome's), replaceable stone
        int[][] stoneVeins = {{Block.COAL_ORE.id, 16}, {Block.IRON_ORE.id, 8}, {Block.GOLD_ORE.id, 8},
                {Block.REDSTONE_ORE.id, 7}, {Block.DIAMOND_ORE.id, 7}, {Block.LAPIS_ORE.id, 6}, {Block.DIRT.id, 32},
                {Block.GRAVEL.id, 32}, {Block.MONSTER_EGG.id, 8}};
        Random g = new Random(77L);
        int[] box = new int[0];
        int[] boxMeta = new int[0];
        for (int k = 0; k < VEINS; k++) {
            boolean nether = g.nextInt(8) == 0;
            int block, size, repl, cx0, cz0;
            if (nether) {
                block = Block.QUARTZ_ORE.id;
                size = 13;
                repl = Block.NETHERRACK.id;
                cx0 = netherCx;
                cz0 = netherCz;
            } else {
                int[] v = stoneVeins[g.nextInt(stoneVeins.length)];
                block = v[0];
                size = v[1];
                repl = Block.STONE.id;
                cx0 = stoneCx;
                cz0 = stoneCz;
            }
            // the centre chunk is the volume's second one in each axis: every box stays inside the volume
            int x = (cx0 + 1) * 16 + (g.nextInt(4) == 0 ? (g.nextBoolean() ? 0 : 15) : g.nextInt(16));
            int z = (cz0 + 1) * 16 + (g.nextInt(4) == 0 ? (g.nextBoolean() ? 0 : 15) : g.nextInt(16));
            int y;
            switch (g.nextInt(10)) {
                case 0: case 1: case 2: y = g.nextInt(4); break;
                case 3: y = 0; break;
                case 4: case 5: y = 124 + g.nextInt(4); break;
                case 6: y = 127; break;
                default: y = g.nextInt(128);
            }
            long seed = g.nextLong();

            int bx0 = x + BOX_LOW, bx1 = x + BOX_HIGH, bz0 = z + BOX_LOW, bz1 = z + BOX_HIGH;
            int by0 = Math.max(0, y - BOX_Y), by1 = Math.min(127, y + BOX_Y);
            int ny = by1 - by0 + 1, nz = bz1 - bz0 + 1, nx = bx1 - bx0 + 1;
            int cells = nx * ny * nz;
            if (box.length != cells) {
                box = new int[cells];
                boxMeta = new int[cells];
            }
            for (int bx = bx0; bx <= bx1; bx++)
                for (int by = by0; by <= by1; by++)
                    for (int bz = bz0; bz <= bz1; bz++) {
                        int i = ((bx - bx0) * ny + (by - by0)) * nz + (bz - bz0);
                        if (world.getBlock(bx, by, bz) != repl || world.getBlockMetadata(bx, by, bz) != 0)
                            throw new IllegalStateException("veins: box of vein " + k + " not pristine at " + bx + " " + by + " " + bz);
                    }

            Random rnd = new Random(seed);
            boolean ok = new VeinFeature(block, size, repl).place(world, rnd, x, y, z);

            int changed = 0;
            StringBuilder cellList = new StringBuilder();
            for (int bx = bx0; bx <= bx1; bx++)
                for (int by = by0; by <= by1; by++)
                    for (int bz = bz0; bz <= bz1; bz++) {
                        int i = ((bx - bx0) * ny + (by - by0)) * nz + (bz - bz0);
                        box[i] = world.getBlock(bx, by, bz);
                        boxMeta[i] = world.getBlockMetadata(bx, by, bz);
                        if (box[i] != repl) {
                            changed++;
                            if (box[i] != block) throw new IllegalStateException("veins: unexpected block " + box[i]);
                            cellList.append(" i:").append(bx).append(" i:").append(by).append(" i:").append(bz)
                                    .append(" i:").append(box[i]).append(" i:").append(boxMeta[i]);
                        }
                    }
            int h = 1;
            for (int i = 0; i < cells; i++) {
                h = 31 * h + box[i];
                h = 31 * h + boxMeta[i];
            }
            rec("veinop i:" + k + " i:" + block + " i:" + size + " i:" + repl + " i:" + x + " i:" + y + " i:" + z
                    + " l:" + seed + " i:" + (ok ? 1 : 0) + " i:" + h + " i:" + changed + " l:" + rnd.nextLong());
            if (k % 16 == 0) rec("veincells i:" + k + cellList);

            // put the changed cells back: the next vein sees a pristine volume
            for (int bx = bx0; bx <= bx1; bx++)
                for (int by = by0; by <= by1; by++)
                    for (int bz = bz0; bz <= bz1; bz++) {
                        int i = ((bx - bx0) * ny + (by - by0)) * nz + (bz - bz0);
                        if (box[i] != repl) world.setBlockWithMetadata(bx, by, bz, repl, 0, 2);
                    }
        }
    }
}
