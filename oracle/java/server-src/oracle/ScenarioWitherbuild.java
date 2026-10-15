package oracle;

import net.minecraft.entity.living.mob.monster.boss.WitherEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "witherbuild" (D22x, the wither): building it and its first minutes. The player is in creative mode (the withers ignore it;
 * the explosions push it and do it no harm) in a stone arena (15 x 10 x 13). The client builds, with soul sand and wither skeleton
 * skulls (slots 0 to 2), six T shapes of soul sand (10 to 102): along x at z + 3 (A), z + 6 (B) and (x - 3, z + 6) (E) and (x + 3, z + 5) (F), along z at x + 4
 * (C) and x - 4 (D). The skulls: B's three wither skulls (52 to 56) at difficulty peaceful (0): nothing happens; then the difficulty
 * becomes normal (2); D (and F, along x, at 104 to 112) has a skeleton skull in the middle (62 to 70: nothing happens); A's last skull (the east end, at 78), C's (the
 * middle, at 84) and E's (the west end, at 92) each summon a wither (`SkullBlock.trySpawn` in both orientations and three windows, the
 * ten blocks cleared, the 120 particles' draws, the wither with 220 ticks of invulnerability and a third of its health, the health
 * ramp, the explosion of power 7 at the end and the global event); the client hits the first wither during its summoning (refused).
 * Animals, a zombie, a skeleton, a villager and a bat are put in the arena at 100 (they die in the explosions at 298 to 312) and another
 * group, a creeper too, at 320; the withers target the ones that are not undead once the summoning is over (skulls, the wither effect,
 * the kills, the shooter's healing, the block breaking after the wither was hurt); with no target for long, the side heads shoot charged
 * skulls at random spots. The static Item.random is pinned (drops). No second player. {@code wnbt i:tick i:networkId x:<bytes>}: the
 * saved NBT of the first wither.
 */
final class ScenarioWitherbuild extends WitherBase {
    boolean secondPlayer() {
        return false;
    }

    /** The sand of a T: the stem on the floor, the middle of the arm on it, the two ends (along x or along z). */
    void sand(int t, int x, int z, boolean alongX) {
        click(t, x, py - 1, z, 1);
        click(t + 2, x, py, z, 1);
        if (alongX) {
            click(t + 4, x, py + 1, z, 5);
            click(t + 6, x, py + 1, z, 4);
        } else {
            click(t + 4, x, py + 1, z, 3);
            click(t + 6, x, py + 1, z, 2);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 0);
            PotionUtil.pinItemRandom(c, 223);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            arena(c);
            giveAt(2, 0, 88, 20, 0);
            giveAt(2, 1, 397, 20, 1);
            giveAt(2, 2, 397, 1, 0);
            select(8, 0);
            sand(10, px, pz + 3, true);
            sand(18, px, pz + 6, true);
            sand(26, px + 4, pz + 3, false);
            sand(34, px - 4, pz + 3, false);
            sand(42, px - 3, pz + 6, true);
            // B, built with three wither skulls at difficulty peaceful: nothing happens
            select(50, 1);
            click(52, px - 1, py + 1, pz + 6, 1);
            click(54, px, py + 1, pz + 6, 1);
            click(56, px + 1, py + 1, pz + 6, 1);
            // D: wither, skeleton, wither skulls
            click(62, px - 4, py + 1, pz + 2, 1);
            select(64, 2);
            click(66, px - 4, py + 1, pz + 3, 1);
            select(68, 1);
            click(70, px - 4, py + 1, pz + 4, 1);
            // A: the middle, the west end, the east end (the wither appears)
            click(74, px, py + 1, pz + 3, 1);
            click(76, px - 1, py + 1, pz + 3, 1);
            click(78, px + 1, py + 1, pz + 3, 1);
            // C: the north end, the south end, the middle
            click(80, px + 4, py + 1, pz + 2, 1);
            click(82, px + 4, py + 1, pz + 4, 1);
            click(84, px + 4, py + 1, pz + 3, 1);
            // E: the middle, the east end, the west end
            click(88, px - 3, py + 1, pz + 6, 1);
            click(90, px - 2, py + 1, pz + 6, 1);
            click(92, px - 4, py + 1, pz + 6, 1);
            // F, an x-axis decoy at z + 5 (centre x + 3) with a skeleton skull in the middle: nothing happens
            select(94, 0);
            sand(96, px + 3, pz + 5, true);
            select(103, 1);
            click(104, px + 2, py + 1, pz + 5, 1);
            select(106, 2);
            click(108, px + 3, py + 1, pz + 5, 1);
            select(110, 1);
            click(112, px + 4, py + 1, pz + 5, 1);
        }
        // sand above the skulls of A, C and E: it falls when they are cleared (the neighbours of the ten blocks are told)
        if (i == 72) for (int d = -1; d <= 1; d++) putLate(c, px + d, py + 3, pz + 3, 12, 0);
        if (i == 79) for (int d = 2; d <= 4; d++) putLate(c, px + 4, py + 3, pz + d, 12, 0);
        if (i == 86) for (int d = -4; d <= -2; d++) putLate(c, px + d, py + 3, pz + 6, 12, 0);
        if (i == 3) gameMode(c, 1);
        if (i == 58) difficulty(c, 2);
        runGives(c);
        if (i < 4) return;
        runPlan(c);
        if (i == 100) {
            mob(c, 91, px - 5.5, py, pz + 8.5, 10.0F);
            mob(c, 91, px + 5.5, py, pz + 8.5, 100.0F);
            mob(c, 92, px - 3.5, py, pz + 8.5, 200.0F);
            mob(c, 90, px + 6.5, py, pz + 1.5, 300.0F);
            mob(c, 54, px - 6.5, py, pz + 1.5, 0.0F);
            mob(c, 51, px + 2.5, py, pz + 8.5, 90.0F);
            mob(c, 120, px - 6.5, py, pz + 5.5, 45.0F);
            mob(c, 65, px + 3.5, py + 4.0, pz + 8.5, 0.0F);
        }
        WitherEntity w = wither(c, 0);
        // the first wither hit during its summoning (refused), twice
        if ((i == 160 || i == 180) && w != null) interact(c, w.networkId, 1);
        // its saved NBT while it is summoned and after it (the state after the previous tick)
        if ((i == 170 || i == 400 || i == 600) && w != null) nbt(c, w, i - 1);
        // a second group after the explosions (the first one died in them): the withers shoot at these
        if (i == 320) {
            mob(c, 91, px - 5.5, py, pz + 7.5, 10.0F);
            mob(c, 92, px + 5.5, py, pz + 7.5, 100.0F);
            mob(c, 90, px - 3.5, py, pz + 8.5, 200.0F);
            mob(c, 90, px + 6.5, py, pz + 1.5, 300.0F);
            mob(c, 54, px - 6.5, py, pz + 1.5, 0.0F);
            mob(c, 120, px - 6.5, py, pz + 4.5, 45.0F);
            mob(c, 65, px + 3.5, py + 4.0, pz + 8.5, 0.0F);
            mob(c, 50, px + 1.5, py, pz + 8.5, 0.0F);
        }
    }
}
