package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pigmen" (D156): zombie pigmen in the overworld at night. Pigman A (initialized: it gets its golden sword) and B
 * stand a few blocks from the player, C 13 blocks away and D 45 blocks away (the last two not initialized). They are
 * neutral (the old AI: no target without anger, wandering). At tick 60 the player, holding a diamond sword, hits A: A, B and C
 * (within 32 blocks of A) get angry, D does not; they walk up and hit the player; the player kills A (ticks 60 .. 66) and B
 * (76 .. 82), then C when it arrives (90 .. 96). The angry sound plays after its random delay. A second player joins
 * at 40. Mobs placed are recorded as {@code mob i:id d:x d:y d:z f:yaw i:initialized}.
 */
final class ScenarioPigmen extends Scenario {
    int[] ids = {-1, -1, -1, -1};

    int spawn(Ctx c, int bx, int bz, boolean init) {
        int by = c.world.getSurfaceHeight(bx, bz);
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(57, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        if (init) m.initialize(null);
        c.world.addEntity(m);
        c.lines.add("mob i:57 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:" + (init ? 1 : 0));
        return m.networkId;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(276, 1, 0);
            int px = MathHelper.floor(c.p.x), pz = MathHelper.floor(c.p.z);
            ids[0] = spawn(c, px - 5, pz - 1, true);
            ids[1] = spawn(c, px - 4, pz - 3, false);
            ids[2] = spawn(c, px + 13, pz + 3, false);
            ids[3] = spawn(c, px - 45, pz + 2, false);
        }
        if (c.i == 60) interact(c, ids[0], 1);
        else if (c.i > 60 && c.i % 3 == 0 && c.i <= 180) {
            // then, every third tick, the first of A, B, C still alive and within reach
            for (int k = 0; k < 3; k++) {
                net.minecraft.entity.Entity e = entity(c, ids[k]);
                if (e == null || e.removed || ((net.minecraft.entity.living.LivingEntity) e).getHealth() <= 0.0F) continue;
                double dx = e.x - c.p.x, dy = e.y - c.p.y, dz = e.z - c.p.z;
                if (dx * dx + dy * dy + dz * dz < 20.0) {
                    interact(c, ids[k], 1);
                    break;
                }
            }
        }
    }
}
