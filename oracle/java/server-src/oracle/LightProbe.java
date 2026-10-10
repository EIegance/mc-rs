package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Method;
import java.util.Random;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.Vec3i;
import net.minecraft.world.World;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.WorldChunkSection;
import net.minecraft.world.chunk.storage.AnvilChunkStorage;

/**
 * Light engine oracle (suite worldlight), on the real ServerWorld right after spawn-area generation.
 *
 * Picks a site (a chunk whose 7x7 neighbourhood has no block entities), records those 49 chunks, then applies random
 * World.setBlockWithMetadata(x, y, z, id, meta, 2) edits (flag 2: no neighbour updates) with blocks whose placement
 * and removal callbacks are no-ops, only on positions holding air or such blocks, so only setBlock bookkeeping,
 * height maps and lighting run. After every edit: a hash over the 5x5 chunks around the site.
 *
 * lightchunk <cx> <cz> <x: {"Level": writeChunkToNbt} with Entities emptied>   (initial 7x7)
 * lightop <i> <x> <y> <z> <id> <meta> <returned> <hash>
 * lightfinal <cx> <cz> <x: same, after all edits>                             (5x5)
 * Hash: Java int, h = 31*h + v over, for dx -2..2, dz -2..2: -2 for an unloaded chunk, else the 256 height-map ints,
 * then per section 0..15 either -1 (null) or its Blocks bytes, Data bytes, BlockLight bytes and SkyLight bytes.
 *
 * Phase 3 (records lightedge*): the same at a site on the edge of the loaded spawn area, where chunks beyond are NOT
 * loaded, so updateLight / updateSkyLight skip work near the edge (isAreaLoaded). Only loaded chunks are recorded,
 * and edits stay in loaded chunks (World.getBlock on an unloaded chunk would generate it).
 * lightedgechunk <cx> <cz> <x:>  (loaded chunks of the 7x7)   lightedgeop ... (as lightop)   lightedgefinal ...
 */
final class LightProbe {

    static final int[] PLACE = {0, 1, 20, 89, 79, 30, 49, 35};
    static final int[] REPLACEABLE = {0, 1, 2, 3, 20, 89, 79, 30, 49, 35};

    private final Writer out;
    private final ServerWorld world;
    private final Method writeM;

    LightProbe(Writer out, ServerWorld world) throws Exception {
        this.out = out;
        this.world = world;
        this.writeM = Names.method(AnvilChunkStorage.class, "writeChunkToNbt", WorldChunk.class, World.class, NbtCompound.class);
    }

    private static Method loadedM;

    /** World.isChunkLoadedAt (protected in the original). */
    static boolean loaded(World world, int cx, int cz) {
        try {
            if (loadedM == null) loadedM = Names.method(World.class, "isChunkLoadedAt", int.class, int.class);
            return (Boolean) loadedM.invoke(world, cx, cz);
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
    }

    private static boolean in(int[] a, int v) {
        for (int x : a) if (x == v) return true;
        return false;
    }

    private String chunkNbt(int cx, int cz) throws Exception {
        WorldChunk c = world.getChunkAt(cx, cz);
        NbtCompound root = new NbtCompound();
        NbtCompound level = new NbtCompound();
        root.put("Level", level);
        writeM.invoke(new AnvilChunkStorage(new File("unused")), c, world, level);
        level.put("Entities", new NbtList());
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        NbtIo.write(root, new DataOutputStream(b));
        return ServerProbe.hex(b.toByteArray());
    }

    private int hash(int sx, int sz) {
        int h = 1;
        for (int dx = -2; dx <= 2; dx++) {
            for (int dz = -2; dz <= 2; dz++) {
                if (!LightProbe.loaded(world, sx + dx, sz + dz)) { // (getChunkAt would generate it)
                    h = 31 * h - 2;
                    continue;
                }
                WorldChunk c = world.getChunkAt(sx + dx, sz + dz);
                for (int v : c.heightMap) h = 31 * h + v;
                for (WorldChunkSection s : c.getSections()) {
                    if (s == null) {
                        h = 31 * h - 1;
                        continue;
                    }
                    for (byte v : s.getBlockIdsLower()) h = 31 * h + v;
                    for (byte v : s.getBlockMetadataStorage().data) h = 31 * h + v;
                    for (byte v : s.getBlockLightStorage().data) h = 31 * h + v;
                    for (byte v : s.getSkyLightStorage().data) h = 31 * h + v;
                }
            }
        }
        return h;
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
                    boolean clean = true;
                    for (int ax = -3; ax <= 3 && clean; ax++)
                        for (int az = -3; az <= 3 && clean; az++)
                            clean = world.getChunkAt(scx + dx + ax, scz + dz + az).blockEntities.isEmpty();
                    if (clean) {
                        sx = scx + dx;
                        sz = scz + dz;
                        break search;
                    }
                }
            }
        }
        if (sx == Integer.MIN_VALUE) throw new IllegalStateException("no site without block entities");
        for (int ax = -3; ax <= 3; ax++)
            for (int az = -3; az <= 3; az++)
                rec("lightchunk i:" + (sx + ax) + " i:" + (sz + az) + " " + chunkNbt(sx + ax, sz + az));
        Random g = new Random(31L);
        int bx = sx * 16 + 8, bz = sz * 16 + 8;
        int ground = world.getHeight(bx, bz);
        int done = 0;
        for (int i = 0; done < 400 && i < 20000; i++) {
            int x = bx + g.nextInt(25) - 12, z = bz + g.nextInt(25) - 12;
            // mostly near the surface, sometimes deep underground or high in the air
            int y = g.nextInt(4) == 0 ? 1 + g.nextInt(254) : ground - 8 + g.nextInt(24);
            if (!in(REPLACEABLE, world.getBlock(x, y, z))) continue;
            int id = PLACE[g.nextInt(PLACE.length)];
            int meta = id == 35 ? g.nextInt(16) : 0;
            boolean ok = world.setBlockWithMetadata(x, y, z, id, meta, 2);
            rec("lightop i:" + done + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " z:" + (ok ? 1 : 0)
                    + " i:" + hash(sx, sz));
            done++;
        }
        // Phase 2, deterministic edge cases: a 15x15 stone roof high above the ground (large sky-light decrease),
        // glowstone under it, the roof removed again; and blocks at y 255 (height 256: the height map is read
        // with "& 0xFF" in updateHeightMap).
        int roof = Math.min(ground + 20, 250);
        int[][] script = new int[0][];
        java.util.List<int[]> list = new java.util.ArrayList<int[]>();
        for (int dx = -7; dx <= 7; dx++) for (int dz = -7; dz <= 7; dz++) list.add(new int[] {bx + dx, roof, bz + dz, 1});
        list.add(new int[] {bx, roof - 3, bz, 89});
        list.add(new int[] {bx + 5, roof - 1, bz - 4, 89});
        for (int dx = -7; dx <= 7; dx++) for (int dz = -7; dz <= 7; dz++) list.add(new int[] {bx + dx, roof, bz + dz, 0});
        list.add(new int[] {bx + 2, 255, bz + 2, 1});
        list.add(new int[] {bx + 2, 254, bz + 2, 20});
        list.add(new int[] {bx + 2, 200, bz + 2, 49});
        list.add(new int[] {bx + 2, 255, bz + 2, 0});
        list.add(new int[] {bx + 2, 254, bz + 2, 0});
        list.add(new int[] {bx + 3, 255, bz + 2, 89});
        list.add(new int[] {bx + 3, 255, bz + 2, 0});
        script = list.toArray(script);
        for (int[] e : script) {
            boolean ok = world.setBlockWithMetadata(e[0], e[1], e[2], e[3], 0, 2);
            rec("lightop i:" + done + " i:" + e[0] + " i:" + e[1] + " i:" + e[2] + " i:" + e[3] + " i:0 z:" + (ok ? 1 : 0)
                    + " i:" + hash(sx, sz));
            done++;
        }
        for (int ax = -2; ax <= 2; ax++)
            for (int az = -2; az <= 2; az++)
                rec("lightfinal i:" + (sx + ax) + " i:" + (sz + az) + " " + chunkNbt(sx + ax, sz + az));
        edge(scx, scz);
    }

    private void edge(int scx, int scz) throws Exception {
        // the last loaded chunk east of spawn; slide along z to a site whose loaded 7x7 has no block entities
        int ex = scx;
        while (LightProbe.loaded(world, ex + 1, scz)) ex++;
        int ez = Integer.MIN_VALUE;
        for (int dz = 0; dz <= 8 && ez == Integer.MIN_VALUE; dz++) {
            for (int sign = 1; sign >= -1 && ez == Integer.MIN_VALUE; sign -= 2) {
                int cz = scz + sign * dz;
                boolean clean = true;
                for (int ax = -3; ax <= 3 && clean; ax++)
                    for (int az = -3; az <= 3 && clean; az++)
                        if (LightProbe.loaded(world, ex + ax, cz + az))
                            clean = world.getChunkAt(ex + ax, cz + az).blockEntities.isEmpty();
                if (clean) ez = cz;
            }
        }
        if (ez == Integer.MIN_VALUE) throw new IllegalStateException("no edge site");
        for (int ax = -3; ax <= 3; ax++)
            for (int az = -3; az <= 3; az++)
                if (LightProbe.loaded(world, ex + ax, ez + az))
                    rec("lightedgechunk i:" + (ex + ax) + " i:" + (ez + az) + " " + chunkNbt(ex + ax, ez + az));
        Random g = new Random(32L);
        int bx = ex * 16 + 8, bz = ez * 16 + 8;
        int ground = world.getHeight(bx, bz);
        int done = 0;
        for (int i = 0; done < 300 && i < 20000; i++) {
            int x = bx + g.nextInt(25) - 12, z = bz + g.nextInt(25) - 12;
            if (!LightProbe.loaded(world, x >> 4, z >> 4)) continue;
            int y = g.nextInt(4) == 0 ? 1 + g.nextInt(254) : ground - 8 + g.nextInt(24);
            if (!in(REPLACEABLE, world.getBlock(x, y, z))) continue;
            int id = PLACE[g.nextInt(PLACE.length)];
            int meta = id == 35 ? g.nextInt(16) : 0;
            boolean ok = world.setBlockWithMetadata(x, y, z, id, meta, 2);
            rec("lightedgeop i:" + done + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " z:" + (ok ? 1 : 0)
                    + " i:" + hash(ex, ez));
            done++;
        }
        for (int ax = -2; ax <= 2; ax++)
            for (int az = -2; az <= 2; az++)
                if (LightProbe.loaded(world, ex + ax, ez + az))
                    rec("lightedgefinal i:" + (ex + ax) + " i:" + (ez + az) + " " + chunkNbt(ex + ax, ez + az));
    }

    String chunkNbtPublic(int cx, int cz) throws Exception {
        return chunkNbt(cx, cz);
    }

    int hashPublic(int sx, int sz) {
        return hash(sx, sz);
    }

    private void rec(String line) throws IOException {
        out.write(line);
        out.write('\n');
    }
}
