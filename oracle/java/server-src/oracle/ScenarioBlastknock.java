package oracle;

import java.util.Random;

/**
 * Variant "blastknock" (B3, how far a blast pushes): an obsidian floor (nothing is dug out of it), the first player at the spawn,
 * the second (from 42) 3.5 blocks south of it, a pig and a sheep west and north of the first, an item entity beside it. Six rounds
 * of eight shots, one every 14 ticks, each at a distance of 1 (the first round) or 2 to 9 blocks east of the first player: round 0
 * a primed TNT (fuse 2) with nothing between, 1 a bottom slab, 2 a fence, 3 glass at x + 1 (a wall three blocks wide, in front of
 * both players), the first player in iron armour with Blast Protection IV from round 3; round 4 a TNT minecart set alight where it stands
 * (power 4), round 5 one with a speed (its power grows) behind a top slab. The players are healed after each shot; the pig, the sheep
 * and the item are made new before it. Everything is compared tick by tick: the explosion packets (60) with each player's knockback
 * (and the -0.0 of a covered player's), the velocity packets of the mobs and items, the players' saved Motion.
 */
final class ScenarioBlastknock extends ScenarioTntcarts {
    long seed() {
        return 7101L;
    }

    int count() {
        return 0;
    }

    double[] p2spot() {
        return new double[]{0.0, 0.0, 3.5};
    }

    static final int SPACING = 14;
    static final int FIRST = 50;

    int[] cover(int round) {
        // {block id, meta} at x + 1 over z - 1 .. z + 4, or null
        switch (round) {
            case 1:
                return new int[]{44, 0};
            case 2:
                return new int[]{85, 0};
            case 3:
                return new int[]{20, 0};
            case 5:
                return new int[]{44, 8};
            default:
                return null;
        }
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) {
            rnd = new Random(seed());
            PotionUtil.pinItemRandom(c, 2017L);
            D197.pinEnchantRandom(c, 20171L);
        }
        if (i == 2) {
            stage(c);
            fill(c, px - 12, py, pz - 12, px + 14, py + 10, pz + 12, 0);
            fill(c, px - 12, py - 1, pz - 12, px + 14, py - 1, pz + 12, 49);
        }
        if (i == 3) resist(c, 0, c.p);
        second(c);
        for (int round = 0; round < 6; round++) {
            for (int k = 0; k < 8; k++) {
                int t = FIRST + (round * 8 + k) * SPACING;
                int dist = round == 0 ? 1 + k : 2 + k;
                double sx = px + 0.5 + dist, sz = pz + 0.5;
                if (i == t - 6 && k == 0 && round == 3) {
                    armor(c, 3, 306, 3, 4);
                    armor(c, 2, 307, 3, 4);
                    armor(c, 1, 308, 3, 4);
                    armor(c, 0, 309, 3, 4);
                }
                if (i == t - 5) {
                    // the cover of the round, new
                    int[] cv = cover(round);
                    for (int z = pz - 1; z <= pz + 4; z++) {
                        if (cv == null) cartPut(c, px + 1, py, z, 0, 0, 2);
                        else cartPut(c, px + 1, py, z, cv[0], cv[1], 2);
                    }
                }
                if (i == t - 4) {
                    mob(c, 90, px + 0.5 - 1.5, py, pz + 0.5, 90.0F);
                    mob(c, 91, px + 0.5, py, pz + 0.5 - 3.5, 0.0F);
                    bitem(c, px + 0.5, py + 0.3, pz + 0.5 - 1.5, 4, 3, 0);
                }
                if (i == t) {
                    if (round < 4) {
                        tnt(c, sx, py, sz, 2, false);
                    } else {
                        cart(c, 3, sx, py, sz);
                        if (round == 5) velocity(c, lastCartId(c), 0.6, 0.0, 0.0);
                        if (round == 4) cartPut(c, px + dist, py, pz, 51, 0, 2);
                    }
                }
                if (i == t + 1 && round == 5) {
                    net.minecraft.entity.Entity e = entity(c, lastCartId(c));
                    if (e != null) cartPut(c, net.minecraft.util.math.MathHelper.floor(e.x), py, net.minecraft.util.math.MathHelper.floor(e.z), 51, 0, 2);
                }
                if (i == t - 1) {
                    net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
                    if (p2 != null) heal2(c, p2);
                    heal1(c);
                }
            }
        }
    }
}
