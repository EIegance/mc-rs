package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "skeleton" (D120): a skeleton with a bow shoots the player. At night a skeleton is placed about 8 blocks
 * north-west of the player (the first spot level with the player's feet, else the first spot at its own surface
 * height), given a bow in hand before it is added ({@code setEquipment(0, bow)} runs {@code updateAttackType}: the
 * projectile attack goal replaces the melee one) and recorded as {@code mob i:51 d:x d:y d:z f:yaw} plus
 * {@code equip i:slot i:item}. It targets the player, closes in while it has not seen it for 20 ticks, and shoots
 * every 20 .. 60 ticks: arrows hit the player (damage, knockback, stuck arrows) or the ground. The player stands
 * still with an iron sword and swings at the skeleton at 150, 165, 180, 195 and 210 (refused by the server when out
 * of reach). A second player joins at 40.
 */
final class ScenarioSkeleton extends Scenario {
    int skeleton = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            int px = MathHelper.floor(c.p.x);
            int py = MathHelper.floor(c.p.y);
            int pz = MathHelper.floor(c.p.z);
            int[][] spots = {{-8, -1}, {-7, -3}, {-8, -2}, {-6, -5}, {-7, -4}, {-8, 0}, {-5, -6}, {-8, -3}, {-7, -2}, {-6, -6}};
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
        if (c.i == 150 || c.i == 165 || c.i == 180 || c.i == 195 || c.i == 210) interact(c, skeleton, 1);
    }
}
