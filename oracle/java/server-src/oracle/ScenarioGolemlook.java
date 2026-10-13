package oracle;

import net.minecraft.entity.living.mob.passive.VillagerEntity;

/**
 * Variant "golemlook" (D157): an iron golem in a village by day holds out a rose to the villagers. The five huts of
 * "village" with six villagers, two of them children (breeding age -24000, recorded {@code vilbaby i:tick i:index}), and an
 * iron golem placed at tick 3 ({@code mobat}) among them. At tick 100 the golem's own Random is pinned so that {@code
 * nextInt(8000) == 0} ({@code epin}): {@code IronGolemLookGoal} starts (entity event 11) when a villager is within 6 x 2 x 6,
 * and runs 400 ticks, the children follow it ({@code FollowGolemGoal}); the pin ends at 140. 880 ticks.
 */
final class ScenarioGolemlook extends ScenarioVillage {
    int golem = -1;

    double[][] spots() {
        return new double[][]{{px + 6.5, pz + 5.5}, {px + 11.5, pz + 6.5}, {px + 20.5, pz + 5.5}, {px + 14.5, pz + 7.5}, {px + 34.5, pz + 5.5}, {px + 9.5, pz + 7.5}};
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 3) {
            int k = 0;
            for (net.minecraft.entity.Entity e : D157.all(c, VillagerEntity.class)) {
                if (k == 1 || k == 3) {
                    ((VillagerEntity) e).setBreedingAge(-24000);
                    c.lines.add("vilbaby i:3 i:" + k);
                }
                k++;
            }
            golem = D157.place(c, 99, px + 12.5, py, pz + 5.5, 90.0F).networkId;
        }
        if (c.i == 100) PinRandom.entity(c, entity(c, golem), 8000, 0);
        if (c.i == 140) PinRandom.entity(c, entity(c, golem), 0, 0);
    }
}
