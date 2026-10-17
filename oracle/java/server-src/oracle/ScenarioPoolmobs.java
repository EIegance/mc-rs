package oracle;

import java.util.ArrayList;
import java.util.List;
import java.util.Random;

/**
 * Variant "poolmobs" (B3, the original's {@code Vec3dPool} per tick: what a mob takes from it): a flat stone floor, night, the players
 * (resistance, healed) standing still. One after the other, in phases of 80 ticks, three mobs of one kind (zombie, creeper, skeleton,
 * spider, sheep, cow, chicken, wolf, pig, villager, iron golem) are put 18 blocks east of the first player and removed after 35 ticks,
 * and three are put 5 blocks from it for 35 ticks (they see it and go for it). The recorded {@code vpool} of every tick says how many
 * vectors the tick took; the port's count must agree in each. No explosions.
 *
 * <p>Own records (see {@code stage/blast.rs}): {@code bmob}, {@code bkill i:tick i:networkId}.
 */
class ScenarioPoolmobs extends ScenarioTntcarts {
    static final int[] KINDS = {54, 50, 51, 52, 91, 92, 93, 95, 90, 99, 120};
    final List<net.minecraft.entity.Entity> alive = new ArrayList<net.minecraft.entity.Entity>();

    long seed() {
        return 7201L;
    }

    int count() {
        return 0;
    }

    boolean night() {
        return true;
    }

    double[] p2spot() {
        return new double[]{-3.5, 0.0, -4.5};
    }

    void kill(Ctx c) {
        for (net.minecraft.entity.Entity e : alive) {
            e.removed = true;
            c.lines.add("bkill i:" + c.i + " i:" + e.networkId);
        }
        alive.clear();
    }

    void spawn(Ctx c, int kind, double dx, double dz, int n) {
        for (int k = 0; k < n; k++) {
            alive.add(mob(c, kind, px + 0.5 + dx + k * 1.5, py, pz + 0.5 + dz + (k % 2) * 2.0, 90.0F * rnd.nextInt(4)));
        }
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
            fill(c, px - 12, py, pz - 12, px + 24, py + 10, pz + 12, 0);
            fill(c, px - 12, py - 1, pz - 12, px + 24, py - 1, pz + 12, 1);
        }
        if (i == 3) resist(c, 0, c.p);
        if (i >= 4 && i % 3 == 0) heal1(c);
        second(c);
        for (int k = 0; k < KINDS.length; k++) {
            int s = 60 + k * 80;
            if (i == s) spawn(c, KINDS[k], 18.0, -2.0, 3);
            if (i == s + 35 || i == s + 75) kill(c);
            if (i == s + 40) spawn(c, KINDS[k], 5.0, -2.0, 3);
        }
    }
}
