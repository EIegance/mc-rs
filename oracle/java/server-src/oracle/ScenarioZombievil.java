package oracle;

/**
 * Variant "zombievil" (D157): zombies kill villagers and turn them into zombie villagers. The dusk of "villagenight" (so
 * the zombies do not burn), the difficulty normal ({@code hdiff}; a zombie that kills a villager makes a zombie
 * villager half of the time), the five huts and the players in the closed stone box. Four fence pens (3 x 3 free cells) in a row
 * south of the huts hold each a villager (the second a child, {@code vilbaby}) and a zombie ({@code mobat}, at tick 6): the
 * zombie hits the villager ({@code VillagerEntity.setAttacker}: the village lists the attacker), kills it ({@code
 * VillagerEntity.die}: the village stops mating; {@code ZombieEntity.onKill}: the zombie villager, its sound, world
 * event 1016) or not (a coin flip), and the zombie villagers go on. Two more villagers walk about the huts. 880 ticks.
 */
final class ScenarioZombievil extends ScenarioVillage {
    long timeOfDay() {
        return 12600L;
    }

    int zmax() {
        return 14;
    }

    double[][] spots() {
        return new double[][]{{px + 8.5, pz + 10.5}, {px + 14.5, pz + 10.5}, {px + 20.5, pz + 10.5}, {px + 26.5, pz + 10.5}, {px + 6.5, pz + 5.5}, {px + 34.5, pz + 5.5}};
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 879) D157.dumpAll(c);
        if (c.i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            D157.box(this, c);
            for (int k = 0; k < 4; k++) {
                int x = px + 8 + 6 * k;
                fill(c, x - 2, py, pz + 8, x + 2, py, pz + 12, 85, 0);
                fill(c, x - 1, py, pz + 9, x + 1, py, pz + 11, 0, 0);
            }
        }
        if (c.i == 3) {
            int k = 0;
            for (net.minecraft.entity.Entity e : D157.all(c, net.minecraft.entity.living.mob.passive.VillagerEntity.class)) {
                if (k == 1) {
                    ((net.minecraft.entity.living.mob.passive.VillagerEntity) e).setBreedingAge(-24000);
                    c.lines.add("vilbaby i:3 i:" + k);
                }
                k++;
            }
        }
        if (c.i == 6) {
            for (int k = 0; k < 4; k++) D157.place(c, 54, px + 9.5 + 6 * k, py, pz + 10.5, 90.0F);
        }
    }
}
