package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "zombieattack": at night one zombie (not initialized: no equipment) stands about 5 blocks from a player
 * holding an iron sword; it targets the player, walks up, hits him (spawn protection, then the easy-difficulty damage
 * with knockback) and the player hits back until it dies (D117). A second player joins at 40.
 */
final class ScenarioZombieattack extends Scenario {
    int zombieId = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            // level with the player (surface height 80) on this seed: the strip north-west of the spawn point
            int[][] spots = {{-5, -1}, {-4, -2}, {-6, -1}, {-4, -1}, {1, -3}, {-2, -3}};
            int fy = MathHelper.floor(c.p.y);
            for (int[] o : spots) {
                int bx = MathHelper.floor(c.p.x) + o[0], bz = MathHelper.floor(c.p.z) + o[1];
                if (c.world.getSurfaceHeight(bx, bz) != fy) continue;
                net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(54, c.world);
                m.setPositionAndAngles(bx + 0.5, fy, bz + 0.5, 0.0F, 0.0F);
                c.world.addEntity(m);
                zombieId = m.networkId;
                c.lines.add("mob i:54 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) fy))
                        + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
                break;
            }
        }
        if (c.i == 90 || c.i == 92 || c.i == 105 || c.i == 120 || c.i == 135 || c.i == 150) interact(c, zombieId, 1);
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
