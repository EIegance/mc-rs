package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "tripwireshape": which box a tripwire string tests for entities ({@code TripwireBlock.updateOutputState} reads the
 * block's shared bounds {@code minY..maxY}: the constructor's 0..0.15625, not the string's own metadata shape unless a ray trace
 * stored it). A flat stone stage (x -3..+10, z -12..+8 around the player) with three rows of two hooks (x +1 facing east, x +5
 * facing west) and a string between (x +2..+4); an item entity at rest (velocity zeroed) on snow layers beside the middle string
 * at x +3, overlapping the string's cell by 0.075 along z:
 * <ul>
 * <li>row z -4: a ground string (meta 0), the item on a 2-layer snow (meta 1, top 0.125): vanilla presses it (0.125 < 0.156), the
 * string's own 0..0.094 box does not;</li>
 * <li>row z -9: a suspended string (meta 2), the item on a 4-layer snow (meta 3, top 0.375): vanilla does not press it (0.375 >
 * 0.156), the suspended 0..0.5 box does;</li>
 * <li>row z +4 (control): a ground string, the item on the floor in the string's own cell (both press).</li>
 * </ul>
 * A stone block stands behind each hook. Records {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags} (flags 2) and {@code twitem i:tick d:x d:y d:z}. 60 ticks, one player.
 */
final class ScenarioTripwireshape extends Scenario {
    int px, py, pz;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    boolean secondPlayer() {
        return false;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:2");
    }

    void row(Ctx c, int z, int stringMeta) {
        // stone behind each hook (a hook without support breaks at the first neighbour update)
        fill(c, px, py, z, px, py, z, 1, 0);
        fill(c, px + 6, py, z, px + 6, py, z, 1, 0);
        fill(c, px + 1, py, z, px + 1, py, z, 131, 3);
        fill(c, px + 5, py, z, px + 5, py, z, 131, 1);
        fill(c, px + 2, py, z, px + 4, py, z, 132, stringMeta);
    }

    void item(Ctx c, double x, double y, double z) {
        net.minecraft.entity.ItemEntity it = new net.minecraft.entity.ItemEntity(c.world, x, y, z, new net.minecraft.item.ItemStack(1, 1, 0));
        it.velocityX = 0.0;
        it.velocityY = 0.0;
        it.velocityZ = 0.0;
        c.world.addEntity(it);
        c.lines.add("twitem i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 311);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 12, px + 10, py + 4, pz + 8, 0, 0);
            fill(c, px - 3, py - 1, pz - 12, px + 10, py - 1, pz + 8, 1, 0);
            row(c, pz - 4, 0);
            fill(c, px + 3, py, pz - 5, px + 3, py, pz - 5, 78, 1);
            row(c, pz - 9, 2);
            fill(c, px + 3, py, pz - 10, px + 3, py, pz - 10, 78, 3);
            row(c, pz + 4, 0);
        }
        if (c.i == 4) {
            item(c, px + 3.5, py + 0.5, pz - 5 + 0.95);
            item(c, px + 3.5, py + 1.0, pz - 10 + 0.95);
            item(c, px + 3.5, py + 0.5, pz + 4.5);
        }
    }
}
