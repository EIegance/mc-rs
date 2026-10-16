package oracle;

import java.util.Random;

/**
 * Variant "boatplace" (P16, where the boat item puts a boat): a creative player with a stack of boats stands at the edge of a field of
 * random blocks (air, stone, slabs, stairs, fences, walls, carpets, snow layers, glass, trapdoors, ice, water; x px-5..px+5, z pz+1..pz+6,
 * one or two layers) and, every third tick, turns to a random yaw and pitch and right-clicks (the look packet and the use packet go
 * in the same tick, so the player's last and current angles differ): the boat goes where the ray from the eyes meets a block or water,
 * unless another boat or a block is in the way. Blocks and every boat's state are compared every tick. Seeds {@code boatplace2}.
 * 260 ticks.
 */
class ScenarioBoatplace extends EdgeBase {
    long seed() {
        return 5L;
    }

    int[] block(Random r) {
        int k = r.nextInt(100);
        if (k < 30) return new int[]{0, 0};
        if (k < 40) return new int[]{1, 0};
        if (k < 48) return new int[]{44, r.nextInt(2) * 8};
        if (k < 56) return new int[]{53, r.nextInt(8)};
        if (k < 62) return new int[]{85, 0};
        if (k < 66) return new int[]{139, 0};
        if (k < 72) return new int[]{171, 0};
        if (k < 78) return new int[]{78, r.nextInt(4)};
        if (k < 82) return new int[]{20, 0};
        if (k < 86) return new int[]{96, r.nextInt(8)};
        if (k < 90) return new int[]{79, 0};
        return new int[]{9, 0};
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        Random r = new Random(seed() * 1000 + i);
        if (i == 2) {
            stage(c);
            Random f = new Random(seed());
            for (int x = px - 5; x <= px + 5; x++) {
                for (int z = pz + 1; z <= pz + 6; z++) {
                    int[] b = block(f);
                    if (b[0] != 0) put(c, x, py, z, b[0], b[1]);
                    if (b[0] == 1 || b[0] == 79) {
                        int[] t = block(f);
                        if (t[0] != 9 && t[0] != 0) put(c, x, py + 1, z, t[0], t[1]);
                    }
                }
            }
            give(c, 0, 333, 64, 0);
        }
        if (i == 3) gameMode(c, 1);
        if (i >= 8 && i < ticks() - 10 && i % 3 == 0) {
            look(c, -60.0F + r.nextInt(121), 15.0F + r.nextInt(60));
            useAirWith(c, 333);
        }
        runPlan(c);
        runSched(c);
    }

    int ticks() {
        return 260;
    }
}

/** Variant "boatplace2": another field and another set of angles. */
final class ScenarioBoatplace2 extends ScenarioBoatplace {
    long seed() {
        return 55L;
    }
}
