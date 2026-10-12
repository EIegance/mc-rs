package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "zombiewall" (D119): the target selector's guards. At night zombie A stands about 5 blocks from a player with
 * an iron sword (as "zombieattack"); zombie B stands 2 blocks away behind a 3 x 3 stone wall - no line of sight, so it
 * never targets the player on its own - and is hit at 60 (revenge: the target without sight, the walk around the wall).
 * At 150 the player is boxed in stone: the zombies lose sight, and after 60 ticks without it drop their target
 * (TrackTargetGoal.shouldContinue) and wander; at 250 the box is removed and they re-acquire the player. The player kills
 * A with hits at 90 .. 135. A second player joins at 40. Blocks set at an iteration are recorded as
 * {@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id} (flags 2), in order.
 */
final class ScenarioZombiewall extends Scenario {
    int zombieA = -1, zombieB = -1;
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    int spawn(Ctx c, int bx, int by, int bz) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(54, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mob i:54 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
        return m.networkId;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // A: the first spot level with the player north-west of the spawn point (as "zombieattack")
            int[][] spots = {{-5, -1}, {-4, -2}, {-6, -1}, {-4, -1}, {1, -3}, {-2, -3}};
            for (int[] o : spots) {
                if (c.world.getSurfaceHeight(px + o[0], pz + o[1]) != py) continue;
                zombieA = spawn(c, px + o[0], py, pz + o[1]);
                break;
            }
            // B: two blocks south, on its surface, behind a 3 x 3 wall one block from the player
            int by = c.world.getSurfaceHeight(px, pz + 2);
            fill(c, px - 1, Math.min(py, by), pz + 1, px + 1, Math.max(py, by) + 2, pz + 1, 1);
            zombieB = spawn(c, px, by, pz + 2);
        }
        if (c.i == 60) interact(c, zombieB, 1);
        if (c.i == 90 || c.i == 105 || c.i == 120 || c.i == 135) interact(c, zombieA, 1);
        if (c.i == 150) {
            // the player boxed in: stone all around, the two cells it stands in left open
            fill(c, px - 1, py - 1, pz - 1, px + 1, py + 2, pz - 1, 1);
            fill(c, px - 1, py - 1, pz + 1, px + 1, py + 2, pz + 1, 1);
            fill(c, px - 1, py - 1, pz, px - 1, py + 2, pz, 1);
            fill(c, px + 1, py - 1, pz, px + 1, py + 2, pz, 1);
            fill(c, px, py + 2, pz, px, py + 2, pz, 1);
        }
        if (c.i == 250) {
            fill(c, px - 1, py, pz - 1, px + 1, py + 2, pz + 1, 0);
        }
    }
}
