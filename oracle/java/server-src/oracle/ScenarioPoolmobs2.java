package oracle;

import java.util.Random;

/**
 * Variant "poolmobs2" (B3, the {@code Vec3dPool} per tick, one monster at a time): a stone floor, a stone wall east of the players
 * (x + 8, z -8..8, four high), night; every 40 ticks from 60 one monster is put somewhere and removed after 36 ticks:
 * a zombie 90 blocks east (no player within its follow range), a zombie behind the wall, a zombie in the open 12 blocks away, a creeper
 * behind the wall, a creeper in the open, a skeleton behind the wall, a skeleton in the open, a spider in the open, a zombie with a
 * villager beside it behind the wall. The tick counts of the original say what each of them takes from the pool.
 */
final class ScenarioPoolmobs2 extends ScenarioPoolmobs {
    long seed() {
        return 7202L;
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
            fill(c, px - 12, py, pz - 14, px + 100, py + 10, pz + 14, 0);
            fill(c, px - 12, py - 1, pz - 14, px + 100, py - 1, pz + 14, 1);
            fill(c, px + 8, py, pz - 8, px + 8, py + 3, pz + 8, 1);
        }
        if (i == 3) resist(c, 0, c.p);
        if (i >= 4 && i % 3 == 0) heal1(c);
        second(c);
        // {kind, dx, dz, second kind (0: none)}
        int[][] situations = {
            {54, 90, 0, 0}, {54, 12, 0, 0}, {54, 4, -12, 0}, {50, 12, 0, 0}, {50, 4, -10, 0}, {51, 12, 0, 0}, {51, 4, -10, 0}, {52, 4, -10, 0}, {54, 12, 0, 120},
        };
        for (int k = 0; k < situations.length; k++) {
            int s = 60 + k * 40;
            int[] sit = situations[k];
            if (i == s) {
                alive.add(mob(c, sit[0], px + 0.5 + sit[1], py, pz + 0.5 + sit[2], 90.0F));
                if (sit[3] != 0) alive.add(mob(c, sit[3], px + 0.5 + sit[1], py, pz + 2.5 + sit[2], 90.0F));
            }
            if (i == s + 36) kill(c);
        }
    }
}
