package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "mobhelmets" (D194): zombies and skeletons in the daylight (time of day 6000 at tick 1), with and without
 * helmets. {@code ZombieEntity.mobTick} / {@code SkeletonEntity.mobTick}: in the sun, under the open sky, with a roll of
 * {@code nextFloat() * 30 < (brightness - 0.4) * 2}, a mob with a helmet takes {@code nextInt(2)} damage on it when it is
 * damageable (a broken one: {@code onBrokenItem}, the slot emptied) and does not burn; one without a helmet is set on fire for 8
 * seconds, which fire protection on any worn piece shortens. Zombies (row pz+3): bare, leather helmet, leather helmet one point
 * from breaking, iron helmet, pumpkin, bare with fire protection VI leggings (the burn lasts 16 ticks: the damage that fire protection reduces would draw from the unseeded EnchantmentHelper.RANDOM), a leather helmet with fire protection VI,
 * leather helmet at damage 54 with fire protection VI boots. Skeletons (row pz+6): bare, iron helmet, leather helmet one point
 * from breaking, bare with fire protection VI boots. The stage is a flat stone floor (px-14..px+14, pz-14..pz+14); the
 * player is creative (set at 3) so the mobs ignore it. Records: {@code wtime i:tick l:time} and
 * {@code mobeq i:tick i:kind d:x d:y d:z f:yaw i:n (i:slot i:id i:damage i:ench i:level){n}} (ench -1: none). 340 ticks. A
 * second player watches from 40.
 */
final class ScenarioMobhelmets extends StageMode {
    /** A mob: kind, dx, dz, then {slot, id, damage, ench, level} pieces. */
    static int[][] mobs() {
        return new int[][]{
            {54, -7, 3},
            {54, -5, 3, 4, 298, 0, -1, 0},
            {54, -3, 3, 4, 298, 54, -1, 0},
            {54, -1, 3, 4, 306, 0, -1, 0},
            {54, 1, 3, 4, 86, 0, -1, 0},
            {54, 3, 3, 2, 300, 0, 1, 6},
            {54, 5, 3, 4, 298, 0, 1, 6},
            {54, 7, 3, 4, 298, 54, -1, 0, 1, 301, 0, 1, 6},
            {51, -6, 6},
            {51, -2, 6, 4, 306, 0, -1, 0},
            {51, 2, 6, 4, 298, 54, -1, 0},
            {51, 6, 6, 1, 301, 0, 1, 6},
        };
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 194);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(6000L);
            c.lines.add("wtime i:1 l:6000");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 4, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
            for (int[] m : mobs()) {
                net.minecraft.entity.living.mob.MobEntity e = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(m[0], c.world);
                double x = px + m[1] + 0.5, z = pz + m[2] + 0.5;
                e.setPositionAndAngles(x, py, z, 0.0F, 0.0F);
                StringBuilder sb = new StringBuilder();
                // the pieces are {slot, id, damage, ench, level}; the table above lists them flat after the position
                int cnt = 0;
                for (int o = 3; o + 4 <= m.length; o += 5) {
                    ItemStack s = new ItemStack(m[o + 1], 1, m[o + 2]);
                    if (m[o + 3] >= 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[m[o + 3]], m[o + 4]);
                    e.setEquipment(m[o], s);
                    sb.append(" i:").append(m[o]).append(" i:").append(m[o + 1]).append(" i:").append(m[o + 2]).append(" i:").append(m[o + 3]).append(" i:").append(m[o + 4]);
                    cnt++;
                }
                c.world.addEntity(e);
                c.lines.add("mobeq i:" + c.i + " i:" + m[0] + " d:" + Long.toHexString(Double.doubleToRawLongBits(x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                        + " d:" + Long.toHexString(Double.doubleToRawLongBits(z)) + " f:0 i:" + cnt + sb);
            }
        }
        if (c.i == 3) gameMode(c, 1);
    }
}
