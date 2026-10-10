package oracle;

import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;
import java.util.Random;
import java.util.TreeSet;

import net.minecraft.block.Block;
import net.minecraft.block.material.Material;
import net.minecraft.server.world.ScheduledTick;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.Vec3i;
import net.minecraft.world.gen.feature.BlockPatchFeature;
import net.minecraft.world.gen.feature.ClayPatchFeature;
import net.minecraft.world.gen.feature.Feature;
import net.minecraft.world.gen.feature.VeinFeature;

/**
 * Feature oracle (suite worldfeatures), on the real ServerWorld right after spawn generation: individual
 * worldgen features placed with a seeded Random at chosen positions, recording the effect after each placement.
 *
 * featchunk <cx> <cz> <x:>                     the 7x7 chunks around the site (as LightProbe, Entities emptied)
 * featticks ticks <block x y z time priority>...  the world's scheduled ticks in the 7x7 area, TreeSet order
 * featop <i> <kind> <a> <b> <x> <y> <z> <seed> <returned> <hash> ticks <block x y z time priority>...
 *   kind vein: VeinFeature(a = block, b = size); sandpatch: BlockPatchFeature(b = size, a = block) at
 *   y = getSurfaceHeight (as FeatureDecorator); clay: ClayPatchFeature(b = size) at getSurfaceHeight.
 *   hash as LightProbe over the 5x5 chunks; ticks: the 7x7 area's ticks after the placement, TreeSet order.
 * feattime <time>                               world time set after recording (before the placements)
 * featsched <k> <x> <y> <z> <block> <delay> <priority> ticks ...   ServerWorld.scheduleTick, then the area's ticks
 */
final class FeatureProbe {

    private final Writer out;
    private final ServerWorld world;
    private final LightProbe chunks;

    FeatureProbe(Writer out, ServerWorld world) throws Exception {
        this.out = out;
        this.world = world;
        this.chunks = new LightProbe(out, world);
    }

    private void rec(String line) throws IOException {
        out.write(line);
        out.write('\n');
    }

    @SuppressWarnings("unchecked")
    private String ticks(int sx, int sz) throws Exception {
        Field f = ServerWorld.class.getDeclaredField("scheduledTicksInOrder");
        f.setAccessible(true);
        int x0 = (sx - 3) * 16, x1 = (sx + 4) * 16, z0 = (sz - 3) * 16, z1 = (sz + 4) * 16;
        StringBuilder sb = new StringBuilder("ticks");
        for (ScheduledTick t : (TreeSet<ScheduledTick>) f.get(world)) {
            if (t.x >= x0 && t.x < x1 && t.z >= z0 && t.z < z1) {
                sb.append(" i:").append(t.block).append(" i:").append(t.x).append(" i:").append(t.y).append(" i:")
                        .append(t.z).append(" l:").append(t.time).append(" i:").append(t.priority);
            }
        }
        return sb.toString();
    }

    private boolean waterAtSurface(int x, int z) {
        int y = world.getSurfaceHeight(x, z);
        return y > 0 && world.getMaterial(x, y, z) == Material.WATER;
    }

    void run() throws Exception {
        Vec3i spawn = world.getSpawnPoint();
        int scx = spawn.x >> 4, scz = spawn.z >> 4;
        int sx = Integer.MIN_VALUE, sz = 0;
        search:
        for (int r = 0; r <= 8; r++) {
            for (int dx = -r; dx <= r; dx++) {
                for (int dz = -r; dz <= r; dz++) {
                    if (Math.max(Math.abs(dx), Math.abs(dz)) != r) continue;
                    int cx = scx + dx, cz = scz + dz;
                    boolean clean = true;
                    for (int ax = -3; ax <= 3 && clean; ax++)
                        for (int az = -3; az <= 3 && clean; az++)
                            clean = world.getChunkAt(cx + ax, cz + az).blockEntities.isEmpty();
                    if (!clean) continue;
                    int water = 0;
                    for (int x = cx * 16 - 8; x < cx * 16 + 24; x++)
                        for (int z = cz * 16 - 8; z < cz * 16 + 24; z++)
                            if (waterAtSurface(x, z)) water++;
                    if (water >= 20) {
                        sx = cx;
                        sz = cz;
                        break search;
                    }
                }
            }
        }
        if (sx == Integer.MIN_VALUE) throw new IllegalStateException("no site with surface water and no block entities");
        for (int ax = -3; ax <= 3; ax++)
            for (int az = -3; az <= 3; az++)
                rec("featchunk i:" + (sx + ax) + " i:" + (sz + az) + " " + chunks.chunkNbtPublic(sx + ax, sz + az));
        rec("featticks " + ticks(sx, sz));
        // a non-zero world time, so new ticks get time = delay + time (review: time was 0)
        long time = 1000000007L;
        world.getData().setTime(time);
        rec("feattime l:" + time);

        Random g = new Random(33L);
        int[][] veins = {{Block.DIRT.id, 32}, {Block.GRAVEL.id, 32}, {Block.COAL_ORE.id, 16}, {Block.IRON_ORE.id, 8},
                {Block.GOLD_ORE.id, 8}, {Block.REDSTONE_ORE.id, 7}, {Block.DIAMOND_ORE.id, 7}, {Block.LAPIS_ORE.id, 6}};
        int op = 0;
        for (int k = 0; k < 160; k++) {
            int kind = g.nextInt(4); // 0,1 vein; 2 sand/gravel patch; 3 clay
            int x = sx * 16 + g.nextInt(16), z = sz * 16 + g.nextInt(16);
            long seed = g.nextLong();
            String desc;
            Feature f;
            int y;
            if (kind <= 1) {
                int[] v = veins[g.nextInt(veins.length)];
                y = g.nextInt(4) == 0 ? g.nextInt(16) : g.nextInt(128);
                f = new VeinFeature(v[0], v[1]);
                desc = "vein i:" + v[0] + " i:" + v[1];
            } else {
                // patches only do anything in water: prefer water columns
                for (int t = 0; t < 40 && !waterAtSurface(x, z); t++) {
                    x = sx * 16 + g.nextInt(16);
                    z = sz * 16 + g.nextInt(16);
                }
                y = world.getSurfaceHeight(x, z);
                if (kind == 2) {
                    boolean sand = g.nextBoolean();
                    int block = sand ? Block.SAND.id : Block.GRAVEL.id;
                    int size = sand ? 7 : 6;
                    f = new BlockPatchFeature(size, block);
                    desc = "sandpatch i:" + block + " i:" + size;
                } else {
                    f = new ClayPatchFeature(4);
                    desc = "clay i:" + Block.CLAY.id + " i:4";
                }
            }
            boolean ok = f.place(world, new Random(seed), x, y, z);
            rec("featop i:" + op + " " + desc + " i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + ticks(sx, sz));
            op++;
        }

        // Direct ServerWorld.scheduleTick calls: priorities, duplicates at existing tick positions, lit/unlit
        // pairs that Block.areEqual treats as one block, different blocks at one position, block 0, delays <= 0.
        int[] ids = {12, 13, 75, 76, 93, 94, 149, 150, 1, 0, 8, 10};
        for (int k = 0; k < 150; k++) {
            int x, y, z;
            if (k % 3 == 0) { // at a position that already has a tick
                @SuppressWarnings("unchecked")
                TreeSet<ScheduledTick> all = (TreeSet<ScheduledTick>) tickField().get(world);
                ScheduledTick[] arr = all.toArray(new ScheduledTick[0]);
                ScheduledTick t = arr[g.nextInt(arr.length)];
                x = t.x;
                y = t.y;
                z = t.z;
            } else {
                x = sx * 16 + g.nextInt(16);
                z = sz * 16 + g.nextInt(16);
                y = g.nextInt(3) == 0 ? g.nextInt(260) - 2 : 60 + g.nextInt(10);
            }
            int b = ids[g.nextInt(ids.length)];
            int delay = g.nextInt(50) - 5;
            int priority = g.nextInt(5) - 2;
            world.scheduleTick(x, y, z, b, delay, priority);
            rec("featsched i:" + k + " i:" + x + " i:" + y + " i:" + z + " i:" + b + " i:" + delay + " i:" + priority + " "
                    + ticks(sx, sz));
        }
    }

    private static Field tickField() throws Exception {
        Field f = ServerWorld.class.getDeclaredField("scheduledTicksInOrder");
        f.setAccessible(true);
        return f;
    }
}
