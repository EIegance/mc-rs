package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.block.entity.ChestBlockEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.chunk.WorldChunk;

/**
 * AUTOSAVE-DIRTY: which chunks the 900-tick autosave writes ({@code ServerChunkCache.save(true)} writes a chunk when
 * {@code WorldChunk.shouldSave(true)}: {@code dirty}, or {@code lastSaveHadEntities} and the time moved on). The probe records the three
 * fields of every loaded chunk at a few ticks, {@code cflags i:tick i:count} then
 * {@code cf i:tick i:cx i:cz i:dirty i:hadEntities l:lastSaveTime} (chunk order), around two autosaves (900, 1800):
 * <ul>
 * <li>5: a chest in the air of the chunk 2 east (a block write: dirty), a pig in the chunk 4 east (it stays "had entities");</li>
 * <li>400: a stone cube in the air above the chunk 3 east, one wool block above the chunk 3 south;</li>
 * <li>1001 (after the first autosave: the chunks are clean but for the one with the pig): the chest gets an item
 * ({@code ChestBlockEntity.setItem -> markDirty -> World.notifyBlockEntityChanged}: the chunk is dirty again, nothing else wrote it),
 * a stone cube above the chunk 3 west (blocks and light);</li>
 * <li>1010: the wool block gets another data value; 1100: a pig stands in the player's own chunk (addEntity).</li>
 * </ul>
 */
final class ScenarioChunksave extends Scenario {
    int px, py, pz;
    int cx, cz;
    static final int WINDOW = 18;

    @Override
    boolean enbt() {
        return false;
    }

    /** {@code cset i:tick i:x i:y i:z i:slot i:item i:count}: the stack put into a chest. */
    void chestSet(Ctx c, int x, int y, int z, int slot, int item, int count) {
        ChestBlockEntity ch = (ChestBlockEntity) c.world.getBlockEntity(x, y, z);
        ch.setItem(slot, new ItemStack(item, count, 0));
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + item + " i:" + count);
    }

    /** The chunks within {@link #WINDOW} of the player's chunk (at iteration 2) that are loaded, in x then z order. */
    void snapshot(Ctx c) {
        List<WorldChunk> all = new ArrayList<WorldChunk>();
        for (int x = cx - WINDOW; x <= cx + WINDOW; x++) {
            for (int z = cz - WINDOW; z <= cz + WINDOW; z++) {
                if (c.world.getChunkSource().hasChunk(x, z)) all.add(c.world.getChunkSource().getChunk(x, z));
            }
        }
        c.lines.add("cflags i:" + c.i + " i:" + all.size() + " i:" + cx + " i:" + cz + " i:" + WINDOW);
        for (WorldChunk w : all) {
            c.lines.add("cf i:" + c.i + " i:" + w.chunkX + " i:" + w.chunkZ + " i:" + (w.dirty ? 1 : 0) + " i:" + (w.lastSaveHadEntities ? 1 : 0)
                    + " l:" + w.lastSaveTime);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px >> 4;
            cz = pz >> 4;
        }
        if (i == 1) {
            // the probe dropped the entities of generation (and its warm-up ticks, where they walked about): the flag they left on the chunks goes too,
            // so the run starts from "no chunk had an entity" (what the animals did before tick 1 is not what this scenario looks at)
            for (int x = cx - WINDOW; x <= cx + WINDOW; x++) {
                for (int z = cz - WINDOW; z <= cz + WINDOW; z++) {
                    if (c.world.getChunkSource().hasChunk(x, z)) c.world.getChunkSource().getChunk(x, z).lastSaveHadEntities = false;
                }
            }
        }
        if (i == 5) {
            // a chest in the air of the chunk 2 east of the player's, a pig in the chunk 4 east
            int x = (cx + 2) * 16 + 4, z = cz * 16 + 4;
            PotionUtil.fill(c, x, py + 30, z, x, py + 30, z, 54, 0);
            D157.place(c, 90, (cx + 4) * 16 + 8.5, py + 40, cz * 16 + 8.5, 90.0F);
        }
        if (i == 400) {
            int x = (cx + 3) * 16 + 4, z = cz * 16 + 4;
            PotionUtil.fill(c, x, py + 20, z, x + 2, py + 22, z + 2, 1, 0);
            PotionUtil.fill(c, cx * 16 + 4, py + 20, (cz + 3) * 16 + 4, cx * 16 + 4, py + 20, (cz + 3) * 16 + 4, 35, 0);
        }
        if (i == 1001) {
            chestSet(c, (cx + 2) * 16 + 4, py + 30, cz * 16 + 4, 0, 4, 3);
            int x = (cx - 3) * 16 + 4, z = cz * 16 + 4;
            PotionUtil.fill(c, x, py + 20, z, x + 2, py + 22, z + 2, 1, 0);
        }
        if (i == 1010) {
            PotionUtil.fill(c, cx * 16 + 4, py + 20, (cz + 3) * 16 + 4, cx * 16 + 4, py + 20, (cz + 3) * 16 + 4, 35, 5);
        }
        if (i == 1100) {
            D157.place(c, 90, cx * 16 + 8.5, py + 50, cz * 16 + 8.5, 90.0F);
        }
        if (i == 50 || i == 450 || i == 899 || i == 901 || i == 1000 || i == 1002 || i == 1011 || i == 1101 || i == 1102 || i == 1799 || i == 1801 || i == 1802) {
            snapshot(c);
        }
    }
}
