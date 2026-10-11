package oracle;

import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;
import java.util.Random;
import java.util.TreeSet;

import net.minecraft.block.Block;
import net.minecraft.block.FallingBlock;
import net.minecraft.world.gen.structure.MineshaftStart;
import net.minecraft.world.gen.structure.StrongholdPieces;
import net.minecraft.world.gen.structure.StrongholdStructure;
import net.minecraft.world.gen.structure.TemplePieces;
import net.minecraft.world.gen.structure.StructurePiece;
import net.minecraft.world.gen.structure.StructureBox;
import net.minecraft.world.gen.structure.StructureStart;
import net.minecraft.block.material.Material;
import net.minecraft.server.world.ScheduledTick;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.Vec3i;
import net.minecraft.world.gen.feature.BirchTreeFeature;
import net.minecraft.world.gen.feature.BlockPatchFeature;
import net.minecraft.world.gen.feature.BushFeature;
import net.minecraft.world.gen.feature.GiantTreeFeature;
import net.minecraft.world.gen.feature.HugeMushroomFeature;
import net.minecraft.world.gen.feature.LargeOakTreeFeature;
import net.minecraft.world.gen.feature.LakeFeature;
import net.minecraft.world.gen.feature.DungeonFeature;
import net.minecraft.block.entity.BlockEntity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.world.gen.feature.LiquidFallFeature;
import net.minecraft.world.gen.feature.LiquidPocketFeature;
import net.minecraft.world.gen.feature.PineTreeFeature;
import net.minecraft.world.gen.feature.SpruceTreeFeature;
import net.minecraft.world.gen.feature.SwampTreeFeature;
import net.minecraft.world.gen.feature.TreeFeature;
import net.minecraft.world.gen.feature.CactusFeature;
import net.minecraft.world.gen.feature.ClayPatchFeature;
import net.minecraft.world.gen.feature.DeadBushFeature;
import net.minecraft.world.gen.feature.Feature;
import net.minecraft.world.gen.feature.LilyPadFeature;
import net.minecraft.world.gen.feature.PlantFeature;
import net.minecraft.world.gen.feature.PumpkinPatchFeature;
import net.minecraft.world.gen.feature.SugarcaneFeature;
import net.minecraft.world.gen.feature.TallPlantFeature;
import net.minecraft.world.gen.feature.VeinFeature;

/**
 * Feature oracle (suite worldfeatures), on the real ServerWorld right after spawn generation: individual
 * worldgen features placed with a seeded Random at chosen positions, recording the effect after each placement.
 *
 * featchunk <cx> <cz> <x:>                     the 7x7 chunks around the site (as LightProbe, Entities emptied)
 * featloaded <cx cz>...                        other loaded chunks around the site (not captured)
 * featticks ticks <block x y z time priority>...  the world's scheduled ticks in the 7x7 area, TreeSet order; both
 *                                               tick sets are then rebuilt from exactly these (HashSet.add, TreeSet.add
 *                                               in this order) so the JDK 8 HashSet layout is reproducible
 * feattime <time>                               world time set after recording (before the placements)
 * featop <i> <kind> <a> <b> <x> <y> <z> <seed> <returned> <hash> <tickcount> <tickhash> <next>
 *   kinds: vein (VeinFeature(a = block, b = size)), sandpatch (BlockPatchFeature(b = size, a = block)), clay
 *   (ClayPatchFeature(b)), plant (PlantFeature(a)), tallplant (TallPlantFeature(a, b = variant)), deadbush
 *   (DeadBushFeature(a)), sugarcane, cactus, pumpkin, lilypad (a, b unused).
 *   hash: as LightProbe over the 5x5 chunks. tickhash: h = 31*h + v over the 7x7 area's ticks in TreeSet order,
 *   v = block, x, y, z, (int)(time ^ time >>> 32), priority. next: nextLong() of the feature's Random after
 *   place (proves how many values the feature drew; 0 for setblock).
 * featsched <k> <x> <y> <z> <block> <delay> <priority> <tickcount> <tickhash>    ServerWorld.scheduleTick
 * featbiome <x0> <z0> <x1> <z1> <id>          chunk biome bytes of columns x0..x1, z0..z1 set to id (lakes)
 * featprepm <x> <y> <z> <id> <meta>          as featprep, with metadata
 * featfallimm <0|1>                          FallingBlock.fallImmediately set (as during population) / cleared
 * featbes <op> <count> <nbt> <n> (<item> <damage> <total>)...   after a dungeon: every block entity in the 7x7 area in
 *                                             map order, each writeNbt as uncompressed NBT, concatenated; then the
 *                                             dungeon-loot item entities' totals per (item, damage)
 * featendticks ticks ...                         the area's ticks at the end, TreeSet order
 */
final class FeatureProbe {

    private final Writer out;
    private final ServerWorld world;
    private final LightProbe chunks;
    private int sx, sz;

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
    private static TreeSet<ScheduledTick> allTicks(ServerWorld world) throws Exception {
        return (TreeSet<ScheduledTick>) Names.field(ServerWorld.class, "scheduledTicksInOrder").get(world);
    }

    private boolean inArea(ScheduledTick t) {
        return t.x >= (sx - 3) * 16 && t.x < (sx + 4) * 16 && t.z >= (sz - 3) * 16 && t.z < (sz + 4) * 16;
    }

    private String ticks() throws Exception {
        StringBuilder sb = new StringBuilder("ticks");
        for (ScheduledTick t : allTicks(world)) {
            if (inArea(t)) {
                sb.append(" i:").append(t.block).append(" i:").append(t.x).append(" i:").append(t.y).append(" i:")
                        .append(t.z).append(" l:").append(t.time).append(" i:").append(t.priority);
            }
        }
        return sb.toString();
    }

    private String tickHash() throws Exception {
        int h = 1, n = 0;
        for (ScheduledTick t : allTicks(world)) {
            if (!inArea(t)) continue;
            n++;
            h = 31 * h + t.block;
            h = 31 * h + t.x;
            h = 31 * h + t.y;
            h = 31 * h + t.z;
            h = 31 * h + (int) (t.time ^ t.time >>> 32);
            h = 31 * h + t.priority;
        }
        return "i:" + n + " i:" + h;
    }

    private boolean waterAtSurface(int x, int z) {
        int y = world.getSurfaceHeight(x, z);
        return y > 0 && world.getMaterial(x, y, z) == Material.WATER;
    }

    void run() throws Exception {
        Vec3i spawn = world.getSpawnPoint();
        int scx = spawn.x >> 4, scz = spawn.z >> 4;
        sx = Integer.MIN_VALUE;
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
        // Rebuild both tick sets from the area's ticks only, inserted in TreeSet order (HashSet.add, then TreeSet.add),
        // so the HashSet's JDK 8 layout (buckets, tree bins) is reproducible from the recorded list (D28).
        java.util.List<ScheduledTick> keep = new java.util.ArrayList<ScheduledTick>();
        for (ScheduledTick t : allTicks(world)) if (inArea(t)) keep.add(t);
        java.util.HashSet<ScheduledTick> hs = new java.util.HashSet<ScheduledTick>();
        TreeSet<ScheduledTick> ts = new TreeSet<ScheduledTick>();
        for (ScheduledTick t : keep) {
            hs.add(t);
            ts.add(t);
        }
        Names.field(ServerWorld.class, "scheduledTicks").set(world, hs);
        Names.field(ServerWorld.class, "scheduledTicksInOrder").set(world, ts);
        rec("featticks " + ticks());
        // every other chunk the server has loaded around the site (the Rust world treats them as loaded but not
        // captured: isAreaLoaded checks see them, reading one is refused)
        StringBuilder loaded = new StringBuilder("featloaded");
        for (int cx = sx - 24; cx <= sx + 24; cx++)
            for (int cz = sz - 24; cz <= sz + 24; cz++)
                if ((Math.abs(cx - sx) > 3 || Math.abs(cz - sz) > 3) && LightProbe.loaded(world, cx, cz))
                    loaded.append(" i:").append(cx).append(" i:").append(cz);
        rec(loaded.toString());
        // a non-zero world time, so new ticks get time = delay + time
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
            Random rnd = new Random(seed);
            boolean ok = f.place(world, rnd, x, y, z);
            rec("featop i:" + op + " " + desc + " i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }

        // Plants: positions as the decorator picks them (top of the column or a random height), sometimes forced
        // to water-edge or underground columns so sugar cane, lily pads, cactus on sand and shaded mushrooms occur.
        for (int k = 0; k < 240; k++) {
            int kind = g.nextInt(10);
            int plantId = 0;
            if (kind <= 1) {
                int[] pids = {Block.YELLOW_FLOWER.id, Block.RED_FLOWER.id, Block.BROWN_MUSHROOM.id, Block.RED_MUSHROOM.id};
                plantId = pids[g.nextInt(pids.length)];
            }
            boolean mushroom = plantId == Block.BROWN_MUSHROOM.id || plantId == Block.RED_MUSHROOM.id;
            int[] pos = mushroom && g.nextBoolean() ? caveSite(g) : site(kind, g);
            int x = pos[0], y = pos[1], z = pos[2];
            long seed = g.nextLong();
            Feature f;
            String desc;
            switch (kind) {
                case 0: case 1:
                    f = new PlantFeature(plantId);
                    desc = "plant i:" + plantId + " i:0";
                    break;
                case 2: case 3: {
                    int variant = g.nextInt(3) == 0 ? 2 : 1;
                    f = new TallPlantFeature(Block.TALLGRASS.id, variant);
                    desc = "tallplant i:" + Block.TALLGRASS.id + " i:" + variant;
                    break;
                }
                case 4: f = new DeadBushFeature(Block.DEADBUSH.id); desc = "deadbush i:" + Block.DEADBUSH.id + " i:0"; break;
                case 5: f = new CactusFeature(); desc = "cactus i:0 i:0"; break;
                case 6: f = new SugarcaneFeature(); desc = "sugarcane i:0 i:0"; break;
                case 7: case 8: f = new PumpkinPatchFeature(); desc = "pumpkin i:0 i:0"; break;
                default: f = new LilyPadFeature(); desc = "lilypad i:0 i:0"; break;
            }
            Random rnd = new Random(seed);
            boolean ok = f.place(world, rnd, x, y, z);
            rec("featop i:" + op + " " + desc + " i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }

        // Leaves removed next to leaves without the decay flag (LeavesBlock.onRemoved flags them, metadata | 8).
        int removed = 0;
        for (int t = 0; t < 20000 && removed < 25; t++) {
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12, y = 55 + g.nextInt(40);
            if (world.getBlock(x, y, z) != Block.LEAVES.id) continue;
            boolean unflagged = false;
            for (int dx = -1; dx <= 1; dx++)
                for (int dy = -1; dy <= 1; dy++)
                    for (int dz = -1; dz <= 1; dz++)
                        if ((dx | dy | dz) != 0 && world.getBlock(x + dx, y + dy, z + dz) == Block.LEAVES.id
                                && (world.getBlockMetadata(x + dx, y + dy, z + dz) & 8) == 0) unflagged = true;
            if (!unflagged) continue;
            boolean ok = world.setBlockWithMetadata(x, y, z, 0, 0, 2);
            rec("featop i:" + op + " setblock i:0 i:0 i:" + x + " i:" + y + " i:" + z + " l:0 z:" + (ok ? 1 : 0) + " i:"
                    + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:0");
            op++;
            removed++;
        }

        // Trees on grass (as the decorator: y = getHeight), all small kinds; a = base height for the jungle tree.
        for (int k = 0; k < 150; k++) {
            int kind = g.nextInt(7);
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12;
            int y = Math.min(world.getHeight(x, z), 100);
            // Prepare the spot (most of this beach has no open grass): grass below, the space above cleared.
            // featprep <x> <y> <z> <id>: World.setBlockWithMetadata(x, y, z, id, 0, 2), not hashed individually.
            if (g.nextInt(5) != 0) {
                prep(x, y - 1, z, Block.GRASS.id);
                for (int dx = -2; dx <= 2; dx++)
                    for (int dz = -2; dz <= 2; dz++)
                        for (int yy = y; yy <= y + 14; yy++)
                            if (world.getBlock(x + dx, yy, z + dz) != 0) prep(x + dx, yy, z + dz, 0);
            }
            long seed = g.nextLong();
            Feature f;
            String desc;
            switch (kind) {
                case 0: f = new TreeFeature(false); desc = "oak i:0 i:0"; break;
                case 1: {
                    int base = 4 + g.nextInt(7);
                    f = new TreeFeature(false, base, 3, 3, true);
                    desc = "jungletree i:" + base + " i:0";
                    break;
                }
                case 2: f = new BirchTreeFeature(false); desc = "birch i:0 i:0"; break;
                case 3: f = new SpruceTreeFeature(false); desc = "spruce i:0 i:0"; break;
                case 4: f = new PineTreeFeature(); desc = "pine i:0 i:0"; break;
                case 5: f = new SwampTreeFeature(); desc = "swamp i:0 i:0"; break;
                default: f = new BushFeature(3, 0); desc = "bush i:3 i:0"; break;
            }
            Random rnd = new Random(seed);
            boolean ok = f.place(world, rnd, x, y, z);
            rec("featop i:" + op + " " + desc + " i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }

        // Extra small jungle trees (base height 6..10) on prepared spots: cocoa needs height > 5 and nextInt(5) == 0.
        for (int k = 0; k < 40; k++) {
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12;
            int y = Math.min(world.getHeight(x, z), 100);
            prep(x, y - 1, z, Block.GRASS.id);
            for (int dx = -2; dx <= 2; dx++)
                for (int dz = -2; dz <= 2; dz++)
                    for (int yy = y; yy <= y + 16; yy++)
                        if (world.getBlock(x + dx, yy, z + dz) != 0) prep(x + dx, yy, z + dz, 0);
            int base = 6 + g.nextInt(5);
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            boolean ok = new TreeFeature(false, base, 3, 3, true).place(world, rnd, x, y, z);
            rec("featop i:" + op + " jungletree i:" + base + " i:0 i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:"
                    + (ok ? 1 : 0) + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }

        // Direct ServerWorld.scheduleTick calls: priorities, duplicates at existing tick positions, lit/unlit
        // pairs that Block.areEqual treats as one block, different blocks at one position, block 0, delays <= 0.
        int[] ids = {12, 13, 75, 76, 93, 94, 149, 150, 1, 0, 8, 10};
        for (int k = 0; k < 150; k++) {
            int x, y, z;
            if (k % 3 == 0) {
                ScheduledTick[] arr = allTicks(world).toArray(new ScheduledTick[0]);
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
                    + tickHash());
        }
        // Colliding hash codes: ScheduledTick.hashCode() = (x*1024*1024 + z*1024 + y)*256, so positions 4 apart in x
        // (and 4096 apart in y) collide in HashMap buckets; 40 ticks per bucket force JDK 8 tree bins. Then the same
        // positions are scheduled again with other delays: in the original these lookups must find the equal tick.
        int bx = sx * 16, bz = sz * 16;
        for (int k = 0; k < 120; k++) {
            int x = bx + 4 * (k % 4), y = 70, z = bz + (k % 40) / 4; // k and k + 40 share a position
            int delay = g.nextInt(100);
            world.scheduleTick(x, y, z, Block.SAND.id, delay, 0);
            rec("featsched i:" + (1000 + k) + " i:" + x + " i:" + y + " i:" + z + " i:" + Block.SAND.id + " i:" + delay
                    + " i:0 " + tickHash());
        }
        treesPartB(g);
        treeBoundaries(g);
        lakes(g);
        preparedLakes(g);
        liquidFalls(g);
        liquidPockets(g);
        dungeons(g);
        chestPairs(g);
        snowAndIce(g);
        mineshafts(g);
        strongholds(g);
        temples(g);
        rec("featendticks " + ticks());
    }

    /**
     * Trees part B: big oaks, giant jungle trees and huge mushrooms, on spots prepared like the small trees (or not).
     * Big oak: the decorator reuses each biome's ONE LargeOakTreeFeature (Biome.largeTree) and calls
     * prepare(1, 1, 1) before every placement; its `height` is rolled only while 0, so it persists across placements
     * (vanilla bug). Three shared instances stand for three biomes (bigoak a = instance); fresh instances without
     * prepare (sapling settings: foliage cluster height 4) are bigoakfresh. giant a = size (10 + nextInt(20), as
     * JungleBiome). hugemushroom: new HugeMushroomFeature() (decorator; random variant, no neighbour updates).
     * featbigh <op> <height>: the big-oak instance's height after the placement.
     * The last 16 placements are at y 240..255 on a soil block (big oaks have no height-limit check).
     */
    private void treesPartB(Random g) throws Exception {
        LargeOakTreeFeature[] bigs = {new LargeOakTreeFeature(false), new LargeOakTreeFeature(false),
                new LargeOakTreeFeature(false)};
        int op = 10000;
        for (int k = 0; k < 216; k++) {
            int kind = g.nextInt(10); // 0-3 big oak (shared), 4 big oak fresh, 5-6 giant, 7-9 huge mushroom
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12;
            int y = Math.min(world.getHeight(x, z), 100);
            int mode = g.nextInt(5); // 0 as found; 1 soil only; 2-4 soil + space cleared
            if (k >= 200) {
                y = 240 + g.nextInt(16);
                mode = 1;
            }
            int top = kind <= 4 ? 20 : kind <= 6 ? 34 : 9;
            int r0 = kind <= 6 ? -2 : -3, r1 = kind <= 4 ? 2 : 3;
            if (mode >= 1) {
                int soil = Block.GRASS.id;
                if (kind >= 7) soil = new int[] {Block.GRASS.id, Block.DIRT.id, Block.MYCELIUM.id}[g.nextInt(3)];
                else if (g.nextInt(4) == 0) soil = Block.DIRT.id;
                prep(x, y - 1, z, soil);
            }
            if (mode >= 2) {
                for (int dx = r0; dx <= r1; dx++)
                    for (int dz = r0; dz <= r1; dz++)
                        for (int yy = y; yy <= y + top; yy++)
                            if (world.getBlock(x + dx, yy, z + dz) != 0) prep(x + dx, yy, z + dz, 0);
                // a sapling or leaves inside the giant tree's clearance check (it accepts both)
                if (mode == 4 && kind >= 5 && kind <= 6)
                    prep(x - 1, y + g.nextInt(3), z + 2, g.nextBoolean() ? Block.SAPLING.id : Block.LEAVES.id);
                // an obstacle in the big oak's trunk line: canPlace lowers the height (>= 6) or refuses (< 6)
                if (mode == 4 && kind <= 4) prep(x, y + 3 + g.nextInt(12), z, Block.STONE.id);
            }
            long seed = g.nextLong();
            Feature f;
            String desc;
            if (kind <= 3) {
                int inst = g.nextInt(3);
                bigs[inst].prepare(1.0, 1.0, 1.0);
                f = bigs[inst];
                desc = "bigoak i:" + inst + " i:0";
            } else if (kind == 4) {
                f = new LargeOakTreeFeature(false);
                desc = "bigoakfresh i:0 i:0";
            } else if (kind <= 6) {
                int size = 10 + g.nextInt(20);
                f = new GiantTreeFeature(false, size, 3, 3);
                desc = "giant i:" + size + " i:0";
            } else {
                f = new HugeMushroomFeature();
                desc = "hugemushroom i:0 i:0";
            }
            Random rnd = new Random(seed);
            boolean ok = f.place(world, rnd, x, y, z);
            rec("featop i:" + op + " " + desc + " i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            if (kind <= 4) rec("featbigh i:" + op + " i:" + Names.field(LargeOakTreeFeature.class, "height").getInt(f));
            op++;
        }
    }

    /**
     * Clearance boundaries of the part-B trees on fully prepared spots (grass, 7x7 cleared), each case twice:
     * bigoakpreset a = height preset by reflection (0 = rolled), after prepare(1, 1, 1), stone in the trunk line at
     * y+5 (refused) or y+6 (height lowered to 6); giant with stone at (x+2, y, z) (outside the base radius 1: placed)
     * or (x+2, y+1, z) (refused); hugemushroom with stone at (x+2, y+3, z) (radius 0 up to y+3: placed) or
     * (x+2, y+4, z) (refused).
     */
    private void treeBoundaries(Random g) throws Exception {
        int op = 20000;
        for (int k = 0; k < 48; k++) {
            int kind = k % 6;
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12;
            int y = Math.min(world.getHeight(x, z), 100);
            int top = kind <= 1 ? 20 : kind <= 3 ? 34 : 9;
            prep(x, y - 1, z, Block.GRASS.id);
            for (int dx = -3; dx <= 3; dx++)
                for (int dz = -3; dz <= 3; dz++)
                    for (int yy = y; yy <= y + top; yy++)
                        if (world.getBlock(x + dx, yy, z + dz) != 0) prep(x + dx, yy, z + dz, 0);
            long seed = g.nextLong();
            Feature f;
            String desc;
            switch (kind) {
                case 0: case 1: {
                    prep(x, y + 5 + kind, z, Block.STONE.id);
                    int preset = g.nextInt(3) == 0 ? 0 : 7 + g.nextInt(10);
                    LargeOakTreeFeature big = new LargeOakTreeFeature(false);
                    big.prepare(1.0, 1.0, 1.0);
                    Names.field(LargeOakTreeFeature.class, "height").setInt(big, preset);
                    f = big;
                    desc = "bigoakpreset i:" + preset + " i:0";
                    break;
                }
                case 2: case 3: {
                    prep(x + 2, y + kind - 2, z, Block.STONE.id);
                    int size = 10 + g.nextInt(20);
                    f = new GiantTreeFeature(false, size, 3, 3);
                    desc = "giant i:" + size + " i:0";
                    break;
                }
                default:
                    prep(x + 2, y + kind - 1, z, Block.STONE.id);
                    f = new HugeMushroomFeature();
                    desc = "hugemushroom i:0 i:0";
                    break;
            }
            Random rnd = new Random(seed);
            boolean ok = f.place(world, rnd, x, y, z);
            rec("featop i:" + op + " " + desc + " i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            if (kind <= 1) rec("featbigh i:" + op + " i:" + Names.field(LargeOakTreeFeature.class, "height").getInt(f));
            op++;
        }
    }

    /**
     * Lakes (LakeFeature(a = liquid): water 9 / lava 11), 80 placements. Heights as populateChunk picks them
     * (water nextInt(128), lava nextInt(nextInt(120) + 8)) or at the surface (getHeight). Before a third of them the
     * 24x24 columns around get a biome byte of ice plains / taiga / frozen river (freezing) or mushroom island
     * (mycelium regrowth): featbiome.
     */
    private void lakes(Random g) throws Exception {
        int op = 30000;
        int[] biomes = {12, 5, 11, 14};
        for (int k = 0; k < 80; k++) {
            int liquid = g.nextInt(3) == 0 ? Block.LAVA.id : Block.WATER.id;
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12;
            int y;
            if (g.nextBoolean()) y = world.getHeight(x, z);
            else y = liquid == Block.WATER.id ? g.nextInt(128) : g.nextInt(g.nextInt(120) + 8);
            if (g.nextInt(3) == 0) {
                int id = biomes[g.nextInt(biomes.length)];
                for (int bx = x - 12; bx < x + 12; bx++)
                    for (int bz = z - 12; bz < z + 12; bz++)
                        world.getChunkAt(bx >> 4, bz >> 4).getBiomes()[(bz & 15) << 4 | (bx & 15)] = (byte) id;
                rec("featbiome i:" + (x - 12) + " i:" + (z - 12) + " i:" + (x + 11) + " i:" + (z + 11) + " i:" + id);
            }
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            boolean ok = new LakeFeature(liquid).place(world, rnd, x, y, z);
            rec("featop i:" + op + " lake i:" + liquid + " i:0 i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }
    }

    /**
     * Lakes on prepared boxes (30 placements, a fresh biome byte each: plains, ice plains, taiga, mushroom island,
     * extreme hills (temperature 0.2, just above the 0.15 freezing limit)).
     * At the surface y, the 16x8x16 box from (x - 8, y - 4, z - 8) is set to stone in layers 0-2, dirt in 3-4, air
     * in 5-7, so the boundary check passes and dirt lies under the cleared shape (grass / mycelium regrowth). Water
     * lakes also get still water at the box's four corners in layer 4: never next to the shape, so allowed, and the
     * only water the freezing pass (layer 4, one above the lake's liquid) can turn to ice.
     */
    private void preparedLakes(Random g) throws Exception {
        int op = 31000;
        int[] biomes = {1, 12, 5, 14, 3, 40};
        for (int k = 0; k < 36; k++) {
            int liquid = k % 3 == 2 ? Block.LAVA.id : Block.WATER.id;
            int x = sx * 16 + g.nextInt(24) - 4, z = sz * 16 + g.nextInt(24) - 4;
            int y = Math.min(world.getHeight(x, z), 100);
            int id = biomes[(k / 3) % 6];
            for (int bx = x - 12; bx < x + 12; bx++)
                for (int bz = z - 12; bz < z + 12; bz++)
                    world.getChunkAt(bx >> 4, bz >> 4).getBiomes()[(bz & 15) << 4 | (bx & 15)] = (byte) id;
            rec("featbiome i:" + (x - 12) + " i:" + (z - 12) + " i:" + (x + 11) + " i:" + (z + 11) + " i:" + id);
            int x0 = x - 8, y0 = y - 4, z0 = z - 8;
            for (int i = 0; i < 16; i++)
                for (int kk = 0; kk < 16; kk++)
                    for (int j = 0; j < 8; j++) {
                        int want = j <= 2 ? Block.STONE.id : j <= 4 ? Block.DIRT.id : 0;
                        boolean corner = (i == 0 || i == 15) && (kk == 0 || kk == 15);
                        if (liquid == Block.WATER.id && corner && j == 4) want = Block.WATER.id;
                        if (world.getBlock(x0 + i, y0 + j, z0 + kk) != want) prep(x0 + i, y0 + j, z0 + kk, want);
                    }
            if (k >= 18) {
                // review follow-up: corner water of other kinds (canFreeze: flowing, metadata 1), water at an upper
                // border, a lava lake on a floor of still / flowing lava (lower border == / != the liquid), and
                // water inside a lava lake's shape (lava hardening next to it, with neighbour updates)
                if (liquid == Block.WATER.id) {
                    prepm(x0, y0 + 4, z0 + 15, Block.FLOWING_WATER.id, 0);
                    prepm(x0 + 15, y0 + 4, z0, Block.WATER.id, 1);
                    prepm(x0 + 15, y0 + 4, z0 + 15, Block.FLOWING_WATER.id, 1);
                } else {
                    int floor = g.nextBoolean() ? Block.LAVA.id : Block.FLOWING_LAVA.id;
                    for (int i = 0; i < 16; i++)
                        for (int kk = 0; kk < 16; kk++) prep(x0 + i, y0, z0 + kk, floor);
                    prep(x0 + 8, y0 + 3, z0 + 8, Block.WATER.id);
                    prep(x0 + 7, y0 + 4, z0 + 8, Block.WATER.id);
                }
                if (g.nextInt(3) == 0)
                    for (int i = 0; i < 16; i++)
                        for (int kk = 0; kk < 16; kk++) prep(x0 + i, y0 + 6, z0 + kk, Block.WATER.id);
            }
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            boolean ok = new LakeFeature(liquid).place(world, rnd, x, y, z);
            rec("featop i:" + op + " lake i:" + liquid + " i:0 i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }
        // The sink loop stops at y 5: corner column (x - 8, z - 8) air at y 4..6, lake asked at y 6.
        for (int k = 0; k < 4; k++) {
            int x = sx * 16 + g.nextInt(24) - 4, z = sz * 16 + g.nextInt(24) - 4;
            for (int yy = 4; yy <= 6; yy++) if (!world.isAir(x - 8, yy, z - 8)) prep(x - 8, yy, z - 8, 0);
            int liquid = k % 2 == 0 ? Block.WATER.id : Block.LAVA.id;
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            boolean ok = new LakeFeature(liquid).place(world, rnd, x, 6, z);
            rec("featop i:" + op + " lake i:" + liquid + " i:0 i:" + x + " i:6 i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            op++;
        }
    }

    /** LiquidFallFeature's placement rule: stone above and below, air or stone here, 3 stone sides, 1 air side. */
    private boolean springSpot(int x, int y, int z) {
        if (world.getBlock(x, y + 1, z) != Block.STONE.id || world.getBlock(x, y - 1, z) != Block.STONE.id) return false;
        if (world.getBlock(x, y, z) != 0 && world.getBlock(x, y, z) != Block.STONE.id) return false;
        int stone = 0, air = 0;
        int[][] d = {{-1, 0}, {1, 0}, {0, -1}, {0, 1}};
        for (int[] e : d) {
            if (world.getBlock(x + e[0], y, z + e[1]) == Block.STONE.id) stone++;
            if (world.isAir(x + e[0], y, z + e[1])) air++;
        }
        return stone == 3 && air == 1;
    }

    /**
     * Liquid falls (LiquidFallFeature(a = flowing water 8 / flowing lava 10)): the liquid is placed and ticked at once
     * with doTicksImmediately, so the whole flow happens inside place (neighbour updates, nested immediate ticks).
     * 30 natural springs found in the area's caves, then 40 prepared rooms: a stone shell, the spring in one wall,
     * a closed 3x7x5 room beside it with random contents (sand, gravel, tall grass on dirt, still water, still lava).
     * Plus 10 placements at random decorator heights (mostly refused).
     */
    private void liquidFalls(Random g) throws Exception {
        int op = 40000;
        int found = 0;
        for (int t = 0; t < 400000 && found < 30; t++) {
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12, y = 6 + g.nextInt(60);
            if (!springSpot(x, y, z)) continue;
            int liquid = found % 3 == 2 ? Block.FLOWING_LAVA.id : Block.FLOWING_WATER.id;
            fall(op++, liquid, x, y, z, g.nextLong());
            found++;
        }
        int[][] dirs = {{-1, 0}, {1, 0}, {0, -1}, {0, 1}};
        for (int k = 0; k < 40; k++) {
            int x = sx * 16 + g.nextInt(24) - 4, z = sz * 16 + g.nextInt(24) - 4, y = 20 + g.nextInt(40);
            int[] d = dirs[g.nextInt(4)];
            for (int dx = -4; dx <= 4; dx++)
                for (int dz = -4; dz <= 4; dz++)
                    for (int dy = -4; dy <= 2; dy++) {
                        // room: 1..3 along d, -3..3 across, y-3..y+1; the spring cell itself is air
                        int along = dx * d[0] + dz * d[1], across = dx * d[1] + dz * d[0];
                        boolean room = along >= 1 && along <= 3 && across >= -3 && across <= 3 && dy >= -3 && dy <= 1;
                        boolean spring = dx == 0 && dz == 0 && dy == 0;
                        int want = room || spring ? 0 : Block.STONE.id;
                        if (world.getBlock(x + dx, y + dy, z + dz) != want || world.getBlockMetadata(x + dx, y + dy, z + dz) != 0)
                            prep(x + dx, y + dy, z + dz, want);
                    }
            int liquid = g.nextInt(3) == 0 ? Block.FLOWING_LAVA.id : Block.FLOWING_WATER.id;
            // landing cell of the fall: one step out of the wall, on the room floor (y - 3)
            int lx = x + d[0], lz = z + d[1];
            int variant = g.nextInt(12);
            if (variant == 0) prep(x - d[1], y, z - d[0], Block.DIRT.id); // a wall of dirt: 2 stone sides, no spring
            if (variant == 1) prep(x - d[1], y, z - d[0], 0); // a second air side: no spring
            if (g.nextInt(3) == 0) {
                // floor holes two across either side of the landing cell: getSpread picks both sides, and the
                // nested tick of the first side overwrites the shared spread array before the second is read
                prep(lx + 2 * d[1], y - 4, lz + 2 * d[0], 0);
                prep(lx - 2 * d[1], y - 4, lz - 2 * d[0], 0);
            }
            if (g.nextInt(4) == 0) {
                // two water sources with a one-block gap (infinite water: 2 adjacent sources over a solid block)
                prep(lx + 2 * d[0] + d[1], y - 3, lz + 2 * d[1] + d[0], Block.WATER.id);
                prep(lx + 2 * d[0] - d[1], y - 3, lz + 2 * d[1] - d[0], Block.WATER.id);
                // half the time a still source under the gap instead of the floor (the "water source below" half)
                if (g.nextBoolean()) prep(lx + 2 * d[0], y - 4, lz + 2 * d[1], Block.WATER.id);
            }
            if (liquid == Block.FLOWING_LAVA.id && g.nextBoolean()) {
                // a water floor: falling lava turns the water below into stone
                for (int along = 1; along <= 3; along++)
                    for (int across = -3; across <= 3; across++)
                        prep(x + along * d[0] + across * d[1], y - 3, z + along * d[1] + across * d[0], Block.WATER.id);
            }
            boolean fallImm = g.nextBoolean();
            if (fallImm) {
                // sand / gravel hanging from the room ceiling: falls (as blocks) when a liquid update reaches it; one
                // right above the first cell the flow enters
                prep(x + d[0], y + 1, z + d[1], Block.SAND.id);
                if (g.nextBoolean()) {
                    // a shaft from the landing cell's floor down to sand at y 0: the flow falls down it, the sand at
                    // the bottom ticks (canFallThrough(y - 1) is true below the world) and is removed, not re-placed
                    for (int yy = y - 4; yy >= 1; yy--) if (!world.isAir(lx, yy, lz)) prep(lx, yy, lz, 0);
                    prep(lx, 0, lz, Block.SAND.id);
                }
                for (int n = 0; n < 3; n++) {
                    int along = 1 + g.nextInt(3), across = g.nextInt(7) - 3;
                    prep(x + along * d[0] + across * d[1], y + 1, z + along * d[1] + across * d[0],
                            g.nextBoolean() ? Block.SAND.id : Block.GRAVEL.id);
                }
            }
            int items = g.nextInt(5);
            for (int n = 0; n < items; n++) {
                int along = 1 + g.nextInt(3), across = g.nextInt(7) - 3;
                int ix = x + along * d[0] + across * d[1], iz = z + along * d[1] + across * d[0];
                switch (g.nextInt(5)) {
                    case 0: prep(ix, y - 3, iz, Block.SAND.id); break;
                    case 1: prep(ix, y - 3, iz, Block.GRAVEL.id); break;
                    case 2: prep(ix, y - 4, iz, Block.DIRT.id); prepm(ix, y - 3, iz, Block.TALLGRASS.id, 1); break;
                    case 3: prep(ix, y - 3, iz, Block.WATER.id); break;
                    default: prep(ix, y - 3, iz, Block.LAVA.id); break;
                }
            }
            if (fallImm) {
                FallingBlock.fallImmediately = true;
                rec("featfallimm z:1");
            }
            fall(op++, liquid, x, y, z, g.nextLong());
            if (fallImm) {
                FallingBlock.fallImmediately = false;
                rec("featfallimm z:0");
            }
        }
        for (int k = 0; k < 10; k++) {
            int x = sx * 16 + g.nextInt(40) - 12, z = sz * 16 + g.nextInt(40) - 12;
            boolean lava = g.nextBoolean();
            int y = lava ? g.nextInt(g.nextInt(g.nextInt(112) + 8) + 8) : g.nextInt(g.nextInt(120) + 8);
            fall(op++, lava ? Block.FLOWING_LAVA.id : Block.FLOWING_WATER.id, x, y, z, g.nextLong());
        }
    }

    private void fall(int op, int liquid, int x, int y, int z, long seed) throws Exception {
        Random rnd = new Random(seed);
        boolean ok = new LiquidFallFeature(liquid).place(world, rnd, x, y, z);
        rec("featop i:" + op + " fall i:" + liquid + " i:0 i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
    }

    /**
     * Liquid pockets (LiquidPocketFeature(a = flowing lava 10, b = avoidAir)), on prepared netherrack: a 5x5x5
     * netherrack cube with the pocket at its centre, sometimes with an air channel leaving one side (or below).
     */
    private void liquidPockets(Random g) throws Exception {
        int op = 41000;
        int[][] dirs = {{-1, 0, 0}, {1, 0, 0}, {0, 0, -1}, {0, 0, 1}, {0, -1, 0}};
        for (int k = 0; k < 12; k++) {
            int x = sx * 16 + g.nextInt(24) - 4, z = sz * 16 + g.nextInt(24) - 4, y = 20 + g.nextInt(40);
            for (int dx = -2; dx <= 2; dx++)
                for (int dz = -2; dz <= 2; dz++)
                    for (int dy = -2; dy <= 2; dy++)
                        if (world.getBlock(x + dx, y + dy, z + dz) != Block.NETHERRACK.id) prep(x + dx, y + dy, z + dz, Block.NETHERRACK.id);
            if (g.nextInt(3) != 0) {
                int[] d = dirs[g.nextInt(5)];
                for (int n = 1; n <= 2; n++) prep(x + d[0] * n, y + d[1] * n, z + d[2] * n, 0);
            }
            boolean avoidAir = g.nextBoolean();
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            boolean ok = new LiquidPocketFeature(Block.FLOWING_LAVA.id, avoidAir).place(world, rnd, x, y, z);
            rec("featop i:" + op + " pocket i:" + Block.FLOWING_LAVA.id + " i:" + (avoidAir ? 1 : 0) + " i:" + x + " i:" + y
                    + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0) + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash()
                    + " l:" + rnd.nextLong());
            op++;
        }
    }

    private void prepm(int x, int y, int z, int id, int meta) throws IOException {
        world.setBlockWithMetadata(x, y, z, id, meta, 2);
        rec("featprepm i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    /**
     * Every block entity in the 7x7 area in the chunks' map order (chunks dx, then dz; blockEntities.values()): NbtIo.write
     * of each writeNbt, concatenated. Then the dungeon-loot item entities in the area: per (item, damage) the total
     * count (deterministic; vanilla splits stacks with an unseeded Random), sorted.
     */
    private String blockEntityDump() throws Exception {
        java.util.List<NbtCompound> all = new java.util.ArrayList<NbtCompound>();
        for (int ax = -3; ax <= 3; ax++)
            for (int az = -3; az <= 3; az++)
                for (Object o : world.getChunkAt(sx + ax, sz + az).blockEntities.values()) {
                    NbtCompound n = new NbtCompound();
                    ((BlockEntity) o).writeNbt(n);
                    all.add(n);
                }
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream d = new java.io.DataOutputStream(bo);
        for (NbtCompound n : all) NbtIo.write(n, d);
        StringBuilder sb = new StringBuilder();
        for (byte b : bo.toByteArray()) sb.append(Character.forDigit(b >> 4 & 15, 16)).append(Character.forDigit(b & 15, 16));
        java.util.TreeMap<Long, Integer> drops = new java.util.TreeMap<Long, Integer>();
        // item ids that only a chest's loot can produce in these operations (dungeon, mineshaft, stronghold, temple
        // tables; not dye/cocoa, saplings or rails, which other block drops produce). Same list in oracle_features.rs.
        java.util.Set<Integer> loot = new java.util.HashSet<Integer>(java.util.Arrays.asList(257, 259, 260, 262, 263, 264, 265, 266, 267, 283, 287, 289, 296, 297, 306, 307, 308, 309, 315, 322, 325, 329, 331, 339, 340, 345, 352, 361, 362, 367, 368, 372, 388, 395, 403, 417, 418, 419, 421, 2256, 2257));
        for (int ax = -3; ax <= 3; ax++)
            for (int az = -3; az <= 3; az++)
                for (Object list : world.getChunkAt(sx + ax, sz + az).entities)
                    for (Object e : (java.util.List<?>) list)
                        if (e instanceof net.minecraft.entity.ItemEntity) {
                            net.minecraft.item.ItemStack st = ((net.minecraft.entity.ItemEntity) e).getItem();
                            if (!loot.contains(st.id)) continue;
                            long key = (long) st.id << 16 | st.getMetadata();
                            Integer old = drops.get(key);
                            drops.put(key, (old == null ? 0 : old) + st.size);
                        }
        StringBuilder ds = new StringBuilder(" i:" + drops.size());
        for (java.util.Map.Entry<Long, Integer> de : drops.entrySet())
            ds.append(" i:").append(de.getKey() >> 16).append(" i:").append(de.getKey() & 0xFFFF).append(" i:").append(de.getValue());
        return "i:" + all.size() + " x:" + sb + ds;
    }

    /**
     * Dungeons (DungeonFeature): 150 natural attempts at cave floors (air above a solid block, as found) and 60 on
     * prepared stone boxes (11x7x11 from y - 1) with 0..6 two-high corridors from the box edge to the centre (the
     * opening count decides: 1..5 places, else refused), sometimes a water source in the wall ring (removeBlock's
     * neighbour updates reach it). After each: featbes with every block entity of the area.
     */
    private void dungeons(Random g) throws Exception {
        int op = 50000;
        for (int k = 0; k < 150; k++) {
            int x = 0, y = 0, z = 0;
            for (int t = 0; t < 2000; t++) {
                x = sx * 16 + g.nextInt(32) - 8;
                z = sz * 16 + g.nextInt(32) - 8;
                y = 6 + g.nextInt(56);
                if (world.isAir(x, y, z) && world.getMaterial(x, y - 1, z).isSolid()) break;
            }
            dungeon(op++, x, y, z, g.nextLong());
        }
        for (int k = 0; k < 60; k++) {
            int x = sx * 16 + g.nextInt(24) - 4, z = sz * 16 + g.nextInt(24) - 4, y = 15 + g.nextInt(40);
            for (int dx = -5; dx <= 5; dx++)
                for (int dz = -5; dz <= 5; dz++)
                    for (int dy = -1; dy <= 5; dy++)
                        if (world.getBlock(x + dx, y + dy, z + dz) != Block.STONE.id) prep(x + dx, y + dy, z + dz, Block.STONE.id);
            int corridors = g.nextInt(7);
            for (int c = 0; c < corridors; c++) {
                int side = g.nextInt(4), off = g.nextInt(5) - 2;
                for (int t = 0; t <= 5; t++)
                    for (int dy = 0; dy <= 1; dy++) {
                        int cx = side == 0 ? x - t : side == 1 ? x + t : x + off;
                        int cz = side == 2 ? z - t : side == 3 ? z + t : z + off;
                        if (!world.isAir(cx, y + dy, cz)) prep(cx, y + dy, cz, 0);
                    }
            }
            if (g.nextInt(4) == 0) prep(x + (g.nextBoolean() ? 3 : -3), y + 2, z + g.nextInt(5) - 2, Block.WATER.id);
            dungeon(op++, x, y, z, g.nextLong());
        }
    }

    /**
     * 40 chests (featop setblock, World.setBlockWithMetadata(54, 0, 2)) next to existing chests in air, so
     * ChestBlock.onAdded orients double chests (and tries triples), plus their block entities (featbes).
     */
    private void chestPairs(Random g) throws Exception {
        int op = 51000;
        int[][] dirs = {{0, -1}, {0, 1}, {-1, 0}, {1, 0}};
        for (int k = 0; k < 40; k++) {
            java.util.List<int[]> chests = new java.util.ArrayList<int[]>();
            for (int ax = -2; ax <= 2; ax++)
                for (int az = -2; az <= 2; az++)
                    for (Object o : world.getChunkAt(sx + ax, sz + az).blockEntities.values()) {
                        NbtCompound n = new NbtCompound();
                        ((BlockEntity) o).writeNbt(n);
                        if (n.getString("id").equals("Chest")) chests.add(new int[] {n.getInt("x"), n.getInt("y"), n.getInt("z")});
                    }
            if (chests.isEmpty()) break;
            java.util.Collections.sort(chests, new java.util.Comparator<int[]>() {
                public int compare(int[] a, int[] b) {
                    return a[0] != b[0] ? Integer.compare(a[0], b[0]) : a[1] != b[1] ? Integer.compare(a[1], b[1]) : Integer.compare(a[2], b[2]);
                }
            });
            int[] c = chests.get(g.nextInt(chests.size()));
            int[] d = dirs[g.nextInt(4)];
            int x = c[0] + d[0], y = c[1], z = c[2] + d[1];
            if (!world.isAir(x, y, z)) continue;
            boolean ok = world.setBlockWithMetadata(x, y, z, Block.CHEST.id, 0, 2);
            rec("featop i:" + op + " setblock i:" + Block.CHEST.id + " i:0 i:" + x + " i:" + y + " i:" + z + " l:0 z:" + (ok ? 1 : 0)
                    + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:0");
            rec("featbes i:" + op + " " + blockEntityDump());
            op++;
        }
    }

    private void dungeon(int op, int x, int y, int z, long seed) throws Exception {
        Random rnd = new Random(seed);
        boolean ok = new DungeonFeature().place(world, rnd, x, y, z);
        rec("featop i:" + op + " dungeon i:0 i:0 i:" + x + " i:" + y + " i:" + z + " l:" + seed + " z:" + (ok ? 1 : 0)
                + " i:" + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
        rec("featbes i:" + op + " " + blockEntityDump());
    }

    /**
     * The snow and ice pass at the end of OverworldChunkGenerator.populateChunk (inline there, so this is the same loop
     * on the live world): featop snowpass a = chunkX, b = chunkZ. 24 passes over chunks around the site, the
     * columns' biome bytes painted ice plains / taiga / extreme hills (0.2: none) / plains, some surface columns
     * prepared with glowstone (block light), leaves, a full or partial snow layer stack, ice, or a chest.
     */
    private void snowAndIce(Random g) throws Exception {
        int op = 52000;
        int[] biomes = {12, 12, 5, 3, 1, 12};
        for (int k = 0; k < 24; k++) {
            int cx = sx - 1 + g.nextInt(3), cz = sz - 1 + g.nextInt(3);
            if (k < 2) { cx = sx - 1 + 2 * k; cz = sz - 1; }
            int x0 = cx * 16 + 8, z0 = cz * 16 + 8;
            int id = biomes[g.nextInt(biomes.length)];
            if (k < 2) id = 3; // extreme hills (0.2, just above the limit) first, on chunks no pass has snowed yet
            for (int bx = x0 - 1; bx < x0 + 17; bx++)
                for (int bz = z0 - 1; bz < z0 + 17; bz++)
                    world.getChunkAt(bx >> 4, bz >> 4).getBiomes()[(bz & 15) << 4 | (bx & 15)] = (byte) id;
            rec("featbiome i:" + (x0 - 1) + " i:" + (z0 - 1) + " i:" + (x0 + 16) + " i:" + (z0 + 16) + " i:" + id);
            int items = g.nextInt(12);
            for (int n = 0; n < items; n++) {
                int x = x0 + g.nextInt(16), z = z0 + g.nextInt(16);
                int y = world.getHeight(x, z);
                switch (g.nextInt(6)) {
                    case 0: prep(x, y, z, Block.GLOWSTONE.id); break;
                    case 1: prep(x, y, z, Block.LEAVES.id); break;
                    case 2: prepm(x, y, z, Block.SNOW_LAYER.id, 7); break;
                    case 3: prepm(x, y, z, Block.SNOW_LAYER.id, g.nextInt(7)); break;
                    case 4: prep(x, y, z, Block.ICE.id); break;
                    default: prep(x, y, z, Block.CHEST.id); break;
                }
            }
            for (int dx = 0; dx < 16; dx++)
                for (int dz = 0; dz < 16; dz++) {
                    int top = world.getPrecipitationHeight(x0 + dx, z0 + dz);
                    if (world.canFreeze(dx + x0, top - 1, dz + z0))
                        world.setBlockWithMetadata(dx + x0, top - 1, dz + z0, Block.ICE.id, 0, 2);
                    if (world.canSnowFall(dx + x0, top, dz + z0))
                        world.setBlockWithMetadata(dx + x0, top, dz + z0, Block.SNOW_LAYER.id, 0, 2);
                }
            rec("featop i:" + op + " snowpass i:" + cx + " i:" + cz + " i:0 i:0 i:0 l:0 z:1 i:" + chunks.hashPublic(sx, sz) + " "
                    + tickHash() + " l:0");
            rec("featbes i:" + op + " " + blockEntityDump());
            op++;
        }
    }

    /**
     * Mineshafts post-processed into the live world (D38): new MineshaftStart(world, random, cx, cz) for a start chunk
     * near the site (featop mineshaft a = cx, b = cz; the start is created with the op's Random, which then also
     * post-processes), then StructureStart.postProcess for each chunk box of the central 3x3 chunks (columns chunk*16+8 ..
     * +23, as populateChunk passes them), chunks x outer. Before some, water pockets and air under the room are
     * prepared; every third op places a second start (featop mineshaft2, its own Random) whose chunk boxes are
     * processed interleaved after the first's, as overlapping starts are in a population.
     */
    private void mineshafts(Random g) throws Exception {
        int op = 53000;
        for (int k = 0; k < 18; k++) {
            int cx = sx - 1 + g.nextInt(3), cz = sz - 1 + g.nextInt(3);
            int pockets = g.nextInt(3) == 0 ? 0 : g.nextInt(20);
            for (int n = 0; n < pockets; n++) {
                int x = sx * 16 + g.nextInt(48) - 16, z = sz * 16 + g.nextInt(48) - 16, y = 8 + g.nextInt(50);
                prep(x, y, z, g.nextBoolean() ? Block.WATER.id : Block.LAVA.id);
            }
            if (g.nextBoolean()) {
                // air under where rooms start (x, z = chunk * 16 + 2, rooms are 8..13 wide)
                int rx = cx * 16 + 2, rz = cz * 16 + 2, ry = 10 + g.nextInt(40);
                for (int x = rx; x < rx + 13; x++)
                    for (int z = rz; z < rz + 13; z++)
                        if (g.nextInt(3) == 0 && !world.isAir(x, ry, z)) prep(x, ry, z, 0);
            }
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            StructureStart a = new MineshaftStart(world, rnd, cx, cz);
            StructureStart b = null;
            Random rnd2 = null;
            long seed2 = 0;
            int cx2 = 0, cz2 = 0;
            if (k % 3 == 2) {
                cx2 = sx - 1 + g.nextInt(3);
                cz2 = sz - 1 + g.nextInt(3);
                seed2 = g.nextLong();
                rnd2 = new Random(seed2);
                b = new MineshaftStart(world, rnd2, cx2, cz2);
            }
            // the 3x3 central chunk boxes: their light updates stay inside the captured 7x7 chunks
            for (int px = sx - 1; px <= sx + 1; px++)
                for (int pz = sz - 1; pz <= sz + 1; pz++) {
                    int x0 = px * 16 + 8, z0 = pz * 16 + 8;
                    if (a.getBounds().intersects(x0, z0, x0 + 15, z0 + 15)) a.postProcess(world, rnd, new StructureBox(x0, z0, x0 + 15, z0 + 15));
                    if (b != null && b.getBounds().intersects(x0, z0, x0 + 15, z0 + 15)) b.postProcess(world, rnd2, new StructureBox(x0, z0, x0 + 15, z0 + 15));
                }
            if (b != null) {
                rec("featop i:" + op + " mineshaft2 i:" + cx2 + " i:" + cz2 + " i:0 i:0 i:0 l:" + seed2 + " z:1 i:0 i:0 i:0 l:0");
            }
            rec("featop i:" + op + " mineshaft i:" + cx + " i:" + cz + " i:0 i:0 i:0 l:" + seed + " z:1 i:" + chunks.hashPublic(sx, sz) + " "
                    + tickHash() + " l:" + rnd.nextLong() + (rnd2 != null ? " l:" + rnd2.nextLong() : ""));
            rec("featbes i:" + op + " " + blockEntityDump());
            op++;
        }
    }

    /** StrongholdStructure.createStructure: new Starts with the same Random until one has a portal room. */
    private StructureStart stronghold(Random rnd, int cx, int cz) {
        StructureStart s = new StrongholdStructure.Start(world, rnd, cx, cz);
        while (s.getPieces().isEmpty() || ((StrongholdPieces.Start) s.getPieces().get(0)).endPortalRoom == null)
            s = new StrongholdStructure.Start(world, rnd, cx, cz);
        return s;
    }

    /**
     * Strongholds post-processed into the live world (featop stronghold a = start chunk x, b = z, seed): a layout
     * is translation-invariant, so a dry run at chunk 0,0 picks a piece (the portal room, a library, a room crossing
     * or any piece, by turn) and the real start is made at the chunk that puts that piece's centre in the site chunk.
     * Then StructureStart.postProcess for the 3x3 central chunk boxes, as for mineshafts; liquid pockets first.
     */
    private void strongholds(Random g) throws Exception {
        int op = 54000;
        for (int k = 0; k < 40; k++) {
            int pockets = g.nextInt(3) == 0 ? 0 : g.nextInt(25);
            for (int n = 0; n < pockets; n++) {
                int x = sx * 16 + g.nextInt(48) - 16, z = sz * 16 + g.nextInt(48) - 16, y = 8 + g.nextInt(50);
                prep(x, y, z, g.nextBoolean() ? Block.WATER.id : Block.LAVA.id);
            }
            long seed = g.nextLong();
            StructureStart dry = stronghold(new Random(seed), 0, 0);
            StructurePiece pick = null;
            for (Object o : dry.getPieces()) {
                StructurePiece p = (StructurePiece) o;
                if (k % 4 == 0 && p instanceof StrongholdPieces.EndPortalRoom) pick = p;
                if (k % 4 == 1 && p instanceof StrongholdPieces.Library && pick == null) pick = p;
                if (k % 4 == 2 && p instanceof StrongholdPieces.RoomCrossing && pick == null) pick = p;
            }
            if (pick == null) pick = (StructurePiece) dry.getPieces().get(g.nextInt(dry.getPieces().size()));
            int cx = sx - (pick.getBounds().getCenterX() >> 4), cz = sz - (pick.getBounds().getCenterZ() >> 4);
            Random rnd = new Random(seed);
            StructureStart a = stronghold(rnd, cx, cz);
            for (int px = sx - 1; px <= sx + 1; px++)
                for (int pz = sz - 1; pz <= sz + 1; pz++) {
                    int x0 = px * 16 + 8, z0 = pz * 16 + 8;
                    if (a.getBounds().intersects(x0, z0, x0 + 15, z0 + 15)) a.postProcess(world, rnd, new StructureBox(x0, z0, x0 + 15, z0 + 15));
                }
            rec("featop i:" + op + " stronghold i:" + cx + " i:" + cz + " i:0 i:0 i:0 l:" + seed + " z:1 i:" + chunks.hashPublic(sx, sz) + " "
                    + tickHash() + " l:" + rnd.nextLong());
            rec("featbes i:" + op + " " + blockEntityDump());
            op++;
        }
    }

    /**
     * Temples post-processed into the live world (featop desertpyramid / jungletemple / witchhut, a = x, b = z of the
     * piece origin, seed): the piece is made with the op's Random (its facing), then for the 3x3 central chunk boxes
     * (x outer) postProcess as StructureStart.postProcess does it - a piece whose postProcess returns false (no
     * column inside the box for updateHPos) is dropped and not processed again. Witch huts sometimes get water in
     * their columns (fillColumnDown goes through liquids); y of the record = whether the hut placed its witch.
     */
    private void temples(Random g) throws Exception {
        int op = 55000;
        Field witch = Names.field(TemplePieces.WitchHut.class, "hasWitch");
        witch.setAccessible(true);
        for (int k = 0; k < 60; k++) {
            int kind = k % 3;
            int x = sx * 16 - 6 + g.nextInt(20), z = sz * 16 - 6 + g.nextInt(20);
            if (kind == 2 && g.nextBoolean()) {
                int n = 5 + g.nextInt(30);
                for (int i = 0; i < n; i++) {
                    int wx = x - 1 + g.nextInt(11), wz = z - 1 + g.nextInt(11);
                    int top = world.getHeight(wx, wz);
                    prep(wx, top - 1 - g.nextInt(3), wz, Block.WATER.id);
                }
            }
            long seed = g.nextLong();
            Random rnd = new Random(seed);
            StructurePiece piece;
            String name;
            if (kind == 0) { piece = new TemplePieces.DesertPyramid(rnd, x, z); name = "desertpyramid"; }
            else if (kind == 1) { piece = new TemplePieces.JungleTemple(rnd, x, z); name = "jungletemple"; }
            else { piece = new TemplePieces.WitchHut(rnd, x, z); name = "witchhut"; }
            boolean alive = true;
            for (int px = sx - 1; px <= sx + 1; px++)
                for (int pz = sz - 1; pz <= sz + 1; pz++) {
                    int x0 = px * 16 + 8, z0 = pz * 16 + 8;
                    StructureBox box = new StructureBox(x0, z0, x0 + 15, z0 + 15);
                    if (alive && piece.getBounds().intersects(box) && !piece.postProcess(world, rnd, box)) alive = false;
                }
            int placedWitch = kind == 2 && witch.getBoolean(piece) ? 1 : 0;
            rec("featop i:" + op + " " + name + " i:" + x + " i:" + z + " i:0 i:" + placedWitch + " i:0 l:" + seed + " z:1 i:"
                    + chunks.hashPublic(sx, sz) + " " + tickHash() + " l:" + rnd.nextLong());
            rec("featbes i:" + op + " " + blockEntityDump());
            op++;
        }
    }

    /** A dark cave floor: air above a solid-rendering block, well below the column top (else the last try). */
    private int[] caveSite(Random g) {
        int x = 0, y = 0, z = 0;
        for (int t = 0; t < 3000; t++) {
            x = sx * 16 + g.nextInt(40) - 12;
            z = sz * 16 + g.nextInt(40) - 12;
            int top = world.getHeight(x, z);
            if (top < 12) continue;
            y = 5 + g.nextInt(top - 10);
            if (world.isAir(x, y, z) && Block.IS_SOLID_RENDER[world.getBlock(x, y - 1, z)] && world.getActualLight(x, y, z) < 13) break;
        }
        return new int[] {x, y, z};
    }

    /**
     * A position for plant kind (as in run()): up to 300 tries for one whose column meets the plant's prerequisite
     * (grass / sand / water-edge soil / water surface / a dark cave floor), else the last try.
     */
    private int[] site(int kind, Random g) {
        int x = 0, y = 0, z = 0;
        for (int t = 0; t < 300; t++) {
            x = sx * 16 + g.nextInt(40) - 12;
            z = sz * 16 + g.nextInt(40) - 12;
            int top = world.getHeight(x, z);
            int below = world.getBlock(x, top - 1, z);
            y = top;
            boolean good;
            switch (kind) {
                case 0: case 1: // flowers and mushrooms: grass; mushrooms half the time in caves
                    if (g.nextBoolean()) {
                        y = 5 + g.nextInt(Math.max(1, top - 10));
                        good = world.isAir(x, y, z) && Block.IS_SOLID_RENDER[world.getBlock(x, y - 1, z)];
                    } else {
                        good = below == Block.GRASS.id;
                    }
                    break;
                case 2: case 3: case 7: case 8: good = below == Block.GRASS.id; break;
                case 4: case 5: good = below == Block.SAND.id; break;
                case 6:
                    good = (below == Block.GRASS.id || below == Block.DIRT.id || below == Block.SAND.id)
                            && (world.getMaterial(x - 1, top - 1, z) == Material.WATER || world.getMaterial(x + 1, top - 1, z) == Material.WATER
                            || world.getMaterial(x, top - 1, z - 1) == Material.WATER || world.getMaterial(x, top - 1, z + 1) == Material.WATER);
                    break;
                default: good = world.getMaterial(x, top - 1, z) == Material.WATER; break;
            }
            if (good) break;
        }
        return new int[] {x, y, z};
    }

    private void prep(int x, int y, int z, int id) throws IOException {
        world.setBlockWithMetadata(x, y, z, id, 0, 2);
        rec("featprep i:" + x + " i:" + y + " i:" + z + " i:" + id);
    }
}
