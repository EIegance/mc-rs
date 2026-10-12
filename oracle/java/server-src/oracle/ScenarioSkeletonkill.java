package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "skeletonkill" (D123): at night a skeleton with a bow stands 3 blocks from the player (the first spot level
 * with his feet), equipment set before it is added (recorded as {@code equip}). The player with an iron sword attacks it
 * at 30, 45, 60, 75 and 90; it dies: the bow ({@code dropEquipment}), bones and arrows, the kill statistics, the
 * experience orbs. A second player joins at 40.
 */
final class ScenarioSkeletonkill extends Scenario {
    int skeleton = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            int px = MathHelper.floor(c.p.x);
            int py = MathHelper.floor(c.p.y);
            int pz = MathHelper.floor(c.p.z);
            int[][] spots = {{-3, 0}, {0, -3}, {3, 0}, {-3, -1}, {2, -2}, {-2, -2}, {0, 3}, {3, 1}};
            int bx = px + spots[0][0], by = c.world.getSurfaceHeight(px + spots[0][0], pz + spots[0][1]), bz = pz + spots[0][1];
            for (int[] o : spots) {
                if (c.world.getSurfaceHeight(px + o[0], pz + o[1]) != py) continue;
                bx = px + o[0];
                by = py;
                bz = pz + o[1];
                break;
            }
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(51, c.world);
            m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
            m.setEquipment(0, new ItemStack(261, 1, 0));
            c.world.addEntity(m);
            skeleton = m.networkId;
            c.lines.add("mob i:51 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
            c.lines.add("equip i:0 i:261");
        }
        if (c.i == 30 || c.i == 45 || c.i == 60 || c.i == 75 || c.i == 90) interact(c, skeleton, 1);
    }
}
