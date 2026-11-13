package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "mapspawn" (parity read audit, item 3): a filled map whose {@code map_N} data does not exist
 * ({@code FilledMapItem.getSavedMapData}: scale 3, {@code centerX = Math.round((float)spawnX / 1024) * 1024}, {@code centerZ =
 * Math.round(spawnZ / 1024) * 1024}: an int division for Z, truncated toward zero). The world spawn is moved to z = 700 at 3 and
 * a map of damage 40 (no data) is held from 4; at 40 the spawn goes to z = -700 and a map of damage 41 is selected from 42.
 * The two maps' save data are recorded ({@code mapnbt}) before tick 90. A second player joins at 40.
 */
final class ScenarioMapspawn extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            select(42, 1);
        }
        if (i == 3) spawn(c, px, py, 700);
        if (i == 4) give(c, 0, 358, 1, 40);
        if (i == 40) spawn(c, px, py, -700);
        if (i == 41) give(c, 1, 358, 1, 41);
        if (i == 89) {
            dump(c, 0);
            dump(c, 1);
        }
        if (i >= 4) runPlan(c);
    }

    void spawn(Ctx c, int x, int y, int z) {
        c.world.getData().setSpawnPoint(x, y, z);
        c.lines.add("wspawn i:" + c.i + " i:" + x + " i:" + y + " i:" + z);
    }

    void dump(Ctx c, int id) throws Exception {
        net.minecraft.world.map.SavedMapData d = net.minecraft.item.Item.FILLED_MAP.getSavedMapData(new ItemStack(net.minecraft.item.Item.FILLED_MAP, 1, id), c.world);
        net.minecraft.nbt.NbtCompound n = new net.minecraft.nbt.NbtCompound();
        d.writeNbt(n);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        c.lines.add("mapnbt i:" + id + " " + ServerProbe.hex(bo.toByteArray()));
    }
}
