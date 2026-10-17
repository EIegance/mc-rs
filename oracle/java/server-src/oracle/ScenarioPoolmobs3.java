package oracle;

import java.util.Random;

/**
 * Variant "poolmobs3" (B3, the {@code Vec3dPool} per tick): three sheep follow the first player, who holds wheat (the tempt goal asks the
 * navigation for a path to the player every tick: {@code moveTo(Entity)}), in two phases; then a wolf chases a sheep, a zombie chases the
 * second player, an iron golem and a villager stand about.
 */
final class ScenarioPoolmobs3 extends ScenarioPoolmobs {
    long seed() {
        return 7203L;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) {
            rnd = new Random(seed());
            PotionUtil.pinItemRandom(c, 2017L);
            D197.pinEnchantRandom(c, 20171L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            stage(c);
            fill(c, px - 12, py, pz - 14, px + 30, py + 10, pz + 14, 0);
            fill(c, px - 12, py - 1, pz - 14, px + 30, py - 1, pz + 14, 1);
        }
        if (i == 3) {
            resist(c, 0, c.p);
            give(c, 0, 296, 64, 0);
        }
        if (i >= 4 && i % 3 == 0) heal1(c);
        second(c);
        if (i == 60) spawn(c, 91, 10.0, -2.0, 3);
        if (i == 140) kill(c);
        if (i == 150) spawn(c, 91, 6.0, -2.0, 2);
        if (i == 230) kill(c);
    }
}
