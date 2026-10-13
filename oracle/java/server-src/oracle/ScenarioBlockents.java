package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.lang.reflect.Method;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.storage.AnvilChunkStorage;

/**
 * Variant "blockents" (D147): block entities leave with their block, and a block entity is created for a block that has
 * one. One player stands still at (px, py, pz); 24 cells in a row along x at y = py + 3, z = pz + 3 (x = px - 12 + k;
 * the mob spawner's cell is 20 blocks out, see {@link #cellX}).
 *
 * <p>Tick 2: every cell gets its block entity block (the ids and metadata of {@link #SET}: the seven that were not
 * placeable before, the sign, the chests, furnaces, hoppers, comparators, the moving piston block that has no block
 * entity; the skulls have the bit-8 flag, so breaking one drops nothing; the beacon is placed and removed within tick 2,
 * its tick not being ported). Tick 6: a third of the cells become air, a third stone (the block entity leaves), a third
 * the next block of the row (a provider replaces a provider). Tick 9: the providers of the third again, with another
 * metadata (the same id, a changed metadata: removed and created again). Tick 11: every cell is set to the block it
 * already is (no change). Tick 13: every cell becomes air. The skull's item drop is left out: an item dropped between
 * ticks is not spawned to the client the way vanilla does it (see the report of D147).
 *
 * <p>Every block set is recorded as {@code put i:tick i:x i:y i:z i:id i:meta} (flags 2, applied by the Rust test at that
 * tick, in order), and the saved chunks of the row as {@code bechunk i:tick i:cx i:cz <hex>}: the chunk NBT written by
 * {@code AnvilChunkStorage.writeChunkToNbt} with no entities (the TileEntities list is the one under test; the
 * TileTicks are compared without, as the light suite does).
 */
final class ScenarioBlockents extends Scenario {
    /** The block entity blocks of 1.6.4 (every BlockWithBlockEntity and ComparatorBlock id), with metadata. */
    static final int[][] SET = {
        {116, 0}, {117, 0}, {119, 0}, {130, 0}, {137, 0}, {138, 0}, {144, 8}, {144, 8},
        {23, 2}, {158, 3}, {25, 0}, {151, 0}, {63, 4}, {68, 2}, {52, 0}, {54, 2},
        {146, 3}, {61, 2}, {62, 4}, {154, 0}, {84, 0}, {149, 0}, {150, 1}, {36, 0},
    };

    int px, py, pz;
    /** The block (id, metadata) each cell holds after the last set. */
    final int[][] now = new int[SET.length][];

    boolean secondPlayer() {
        return false;
    }

    /** The cell's x: the row, except the mob spawner, which stands 20 blocks away (out of the player's 16: its spawning
     * is not ported, and the probe only needs its block entity to come and go). */
    int cellX(int k) {
        if (SET[k][0] == 52) return px + 20;
        // the two comparators stand apart in a row 4 blocks further out: a comparator is pushed by its neighbours' changes
        if (SET[k][0] == 149) return px + 9;
        if (SET[k][0] == 150) return px + 13;
        return px - 12 + k;
    }

    int cellZ(int k) {
        if (SET[k][0] == 144) return pz + 11;
        return SET[k][0] == 149 || SET[k][0] == 150 ? pz + 7 : pz + 3;
    }

    void put(Ctx c, int k, int id, int meta) {
        int x = cellX(k), y = py + 3, z = cellZ(k);
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
        now[k] = new int[]{id, meta};
    }

    String chunkNbt(Ctx c, int cx, int cz) throws Exception {
        WorldChunk ch = c.world.getChunkAt(cx, cz);
        NbtCompound root = new NbtCompound();
        NbtCompound level = new NbtCompound();
        root.put("Level", level);
        writeM().invoke(new AnvilChunkStorage(new File("unused")), ch, c.world, level);
        level.put("Entities", new NbtList());
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        NbtIo.write(root, new DataOutputStream(b));
        return ServerProbe.hex(b.toByteArray());
    }

    private static Method writeMethod;

    static Method writeM() throws Exception {
        if (writeMethod == null) {
            writeMethod = Names.method(AnvilChunkStorage.class, "writeChunkToNbt", WorldChunk.class, net.minecraft.world.World.class, NbtCompound.class);
        }
        return writeMethod;
    }

    /** The saved chunks of the row (every chunk column the cells touch), at iteration t. */
    void saved(Ctx c, int t) throws Exception {
        for (int cx = (px - 12) >> 4; cx <= (px + 20) >> 4; cx++) {
            for (int cz = (pz + 3) >> 4; cz <= (pz + 11) >> 4; cz++) {
                c.lines.add("bechunk i:" + t + " i:" + cx + " i:" + cz + " " + chunkNbt(c, cx, cz));
            }
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            for (int k = 0; k < SET.length; k++) {
                // a beacon's tick (its pyramid scan) is not ported: the beacon is placed and removed in the same
                // iteration, so its block entity is created and removed without ticking
                if (SET[k][0] == 138) {
                    put(c, k, 138, 0);
                    put(c, k, 0, 0);
                } else {
                    put(c, k, SET[k][0], SET[k][1]);
                }
            }
        }
        if (c.i == 3) saved(c, 3);
        if (c.i == 6) {
            for (int k = 0; k < SET.length; k++) {
                if (k % 3 == 0) put(c, k, 0, 0);
                else if (k % 3 == 1) put(c, k, 1, 0);
                else put(c, k, SET[(k + 1) % SET.length][0], SET[(k + 1) % SET.length][1]);
            }
        }
        if (c.i == 7) saved(c, 7);
        if (c.i == 9) {
            for (int k = 0; k < SET.length; k++) {
                if (k % 3 == 2) put(c, k, now[k][0], now[k][1] + 1);
            }
        }
        if (c.i == 10) saved(c, 10);
        if (c.i == 11) {
            for (int k = 0; k < SET.length; k++) put(c, k, now[k][0], now[k][1]);
        }
        if (c.i == 13) {
            for (int k = 0; k < SET.length; k++) put(c, k, 0, 0);
        }
        if (c.i == 14) saved(c, 14);
    }
}
