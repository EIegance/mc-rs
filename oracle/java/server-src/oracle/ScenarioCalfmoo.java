package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "calfmoo" (parity read 2026-11-12, animals row 4): {@code FollowParentGoal} looks for {@code getEntitiesOfType(
 * childAnimal.getClass(), ..)}, which is {@code isAssignableFrom}: a baby cow also finds an adult mooshroom (a subclass of cow).
 * A walled strip with a baby cow, an adult mooshroom 5 blocks to its west and an adult cow 7 blocks to its east, both inside the
 * 8 x 4 x 8 box (the mooshroom is nearer: the calf follows it); a second strip with a baby mooshroom, an adult cow 5 blocks away
 * and an adult mooshroom 7 away (the cow is no mooshroom: the mooshroom calf follows the mooshroom only). 400 ticks.
 * Recorded: {@code wfill}, {@code mobat}, {@code calfbaby i:tick i:networkId} (setBreedingAge(-24000)).
 */
final class ScenarioCalfmoo extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 10, py, pz - 10, px + 10, py + 4, pz + 10, 0, 0);
            PotionUtil.fill(c, px - 10, py - 1, pz - 10, px + 10, py - 1, pz + 10, 1, 0);
            // strip 1: z pz+2..pz+3 (walls pz+1, pz+4), x px-9..px+9; strip 2: z pz-4..pz-3 (walls pz-5, pz-2)
            PotionUtil.fill(c, px - 10, py, pz + 1, px + 10, py + 2, pz + 1, 1, 0);
            PotionUtil.fill(c, px - 10, py, pz + 4, px + 10, py + 2, pz + 4, 1, 0);
            PotionUtil.fill(c, px - 10, py, pz - 5, px + 10, py + 2, pz - 5, 1, 0);
            PotionUtil.fill(c, px - 10, py, pz - 2, px + 10, py + 2, pz - 2, 1, 0);
            PotionUtil.fill(c, px - 10, py, pz + 2, px - 10, py + 2, pz + 3, 1, 0);
            PotionUtil.fill(c, px + 10, py, pz + 2, px + 10, py + 2, pz + 3, 1, 0);
            PotionUtil.fill(c, px - 10, py, pz - 4, px - 10, py + 2, pz - 3, 1, 0);
            PotionUtil.fill(c, px + 10, py, pz - 4, px + 10, py + 2, pz - 3, 1, 0);
            net.minecraft.entity.Entity baby = D157.place(c, 92, px + 0.5, py, pz + 2.5, 0.0F);
            ((net.minecraft.entity.living.mob.passive.PassiveEntity) baby).setBreedingAge(-24000);
            c.lines.add("calfbaby i:" + i + " i:" + baby.networkId);
            D157.place(c, 96, px - 4.5, py, pz + 2.5, 90.0F);
            D157.place(c, 92, px + 7.5, py, pz + 2.5, 180.0F);
            net.minecraft.entity.Entity baby2 = D157.place(c, 96, px + 0.5, py, pz - 3.5, 0.0F);
            ((net.minecraft.entity.living.mob.passive.PassiveEntity) baby2).setBreedingAge(-24000);
            c.lines.add("calfbaby i:" + i + " i:" + baby2.networkId);
            D157.place(c, 92, px - 4.5, py, pz - 3.5, 270.0F);
            D157.place(c, 96, px + 7.5, py, pz - 3.5, 90.0F);
        }
    }
}
