package oracle;

import net.minecraft.entity.living.mob.passive.VillagerEntity;

/**
 * Variant "leftgolemlook" (D225): {@link ScenarioGolemlook} (copied: that class is final) in which the golem leaves the world
 * while the children follow it: its rose look starts at 100 as there, and the golem is removed ({@code remove()},
 * {@code mkill i:tick i:networkId}) at 200. The children's follow goal goes on with the golem that left ({@code shouldContinue} reads
 * its rose timer, which no longer counts down). 880 ticks.
 */
final class ScenarioLeftgolemlook extends ScenarioVillage {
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
        if (c.i == 200) {
            net.minecraft.entity.Entity e = entity(c, golem);
            if (e != null) {
                e.remove();
                c.lines.add("mkill i:" + c.i + " i:" + golem);
            }
        }
    }
}
