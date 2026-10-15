package oracle;

import net.minecraft.entity.living.mob.monster.boss.WitherEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "witherbuild" (D22x, the wither): building it and its first minutes. The player is in creative mode (the withers ignore it;
 * the explosions push it and do it no harm) in a stone arena (15 x 10 x 13). The client builds, with soul sand and wither skeleton
 * skulls (slots 0 to 2), four T shapes of soul sand (8 to 40): along x at z + 3 and z + 6, along z at x + 4 and x - 4. The skulls:
 * the z + 6 T's three wither skulls (42 to 48) at difficulty peaceful (0): nothing happens; then the difficulty becomes normal (2); the
 * x - 4 T has a skeleton skull in the middle (54 to 62: nothing happens); the z + 3 T's third skull (at 70) and the x + 4 T's (at 78)
 * each summon a wither (`SkullBlock.trySpawn` in both orientations, the ten blocks cleared, the 120 particles' draws, the wither with
 * 220 ticks of invulnerability and a third of its health, the health ramp, the explosion of power 7 at the end and the global event);
 * the client hits the first wither during its summoning (refused). Animals, a zombie, a skeleton, a villager and a bat are put in the
 * arena at 90 (they die in the explosions at 290 and 298) and another group, a creeper too, at 305; the withers target the ones that
 * are not undead once the summoning is over (skulls, the wither effect, the kills, the shooter's healing, the block breaking after the
 * wither was hurt); with no target for long, the side heads shoot charged skulls at random spots. The static Item.random is pinned
 * (drops). No second player. {@code wnbt i:tick i:networkId x:<bytes>}: the saved NBT of the first wither.
 */
final class ScenarioWitherbuild extends WitherBase {
    boolean secondPlayer() {
        return false;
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
            giveAt(2, 0, 88, 16, 0);
            giveAt(2, 1, 397, 16, 1);
            giveAt(2, 2, 397, 1, 0);
            // the T shapes of soul sand: the stem on the floor, the middle of the arm on it, the two ends
            select(8, 0);
            click(10, px, py - 1, pz + 3, 1);
            click(12, px, py, pz + 3, 1);
            click(14, px, py + 1, pz + 3, 5);
            click(16, px, py + 1, pz + 3, 4);
            click(18, px, py - 1, pz + 6, 1);
            click(20, px, py, pz + 6, 1);
            click(22, px, py + 1, pz + 6, 5);
            click(24, px, py + 1, pz + 6, 4);
            click(26, px + 4, py - 1, pz + 3, 1);
            click(28, px + 4, py, pz + 3, 1);
            click(30, px + 4, py + 1, pz + 3, 3);
            click(32, px + 4, py + 1, pz + 3, 2);
            click(34, px - 4, py - 1, pz + 3, 1);
            click(36, px - 4, py, pz + 3, 1);
            click(38, px - 4, py + 1, pz + 3, 3);
            click(40, px - 4, py + 1, pz + 3, 2);
            // the T at z + 6, built with three wither skulls at difficulty peaceful: nothing happens
            select(42, 1);
            click(44, px - 1, py + 1, pz + 6, 1);
            click(46, px, py + 1, pz + 6, 1);
            click(48, px + 1, py + 1, pz + 6, 1);
            // the T at x - 4: wither, skeleton, wither skulls
            click(54, px - 4, py + 1, pz + 2, 1);
            select(56, 2);
            click(58, px - 4, py + 1, pz + 3, 1);
            select(60, 1);
            click(62, px - 4, py + 1, pz + 4, 1);
            // the x-axis T at z + 3: the middle, the west end, the east end (the wither appears)
            click(66, px, py + 1, pz + 3, 1);
            click(68, px - 1, py + 1, pz + 3, 1);
            click(70, px + 1, py + 1, pz + 3, 1);
            // the z-axis T at x + 4
            click(74, px + 4, py + 1, pz + 2, 1);
            click(76, px + 4, py + 1, pz + 3, 1);
            click(78, px + 4, py + 1, pz + 4, 1);
        }
        if (i == 3) gameMode(c, 1);
        if (i == 50) difficulty(c, 2);
        runGives(c);
        if (i < 4) return;
        runPlan(c);
        if (i == 90) {
            mob(c, 91, px - 5.5, py, pz + 7.5, 10.0F);
            mob(c, 91, px + 5.5, py, pz + 7.5, 100.0F);
            mob(c, 92, px - 3.5, py, pz + 8.5, 200.0F);
            mob(c, 90, px + 6.5, py, pz + 1.5, 300.0F);
            mob(c, 54, px - 6.5, py, pz + 1.5, 0.0F);
            mob(c, 51, px + 2.5, py, pz + 8.5, 90.0F);
            mob(c, 120, px - 6.5, py, pz + 5.5, 45.0F);
            mob(c, 65, px + 3.5, py + 4.0, pz + 8.5, 0.0F);
        }
        WitherEntity w = wither(c, 0);
        // the first wither hit during its summoning (refused), twice
        if ((i == 150 || i == 170) && w != null) interact(c, w.networkId, 1);
        // its saved NBT while it is summoned and after it (the state after the previous tick)
        if ((i == 160 || i == 400 || i == 600) && w != null) nbt(c, w, i - 1);
        // a second group after the explosions (the first one died in them): the withers shoot at these
        if (i == 305) {
            mob(c, 91, px - 5.5, py, pz + 6.5, 10.0F);
            mob(c, 92, px + 5.5, py, pz + 6.5, 100.0F);
            mob(c, 90, px - 3.5, py, pz + 8.5, 200.0F);
            mob(c, 90, px + 6.5, py, pz + 1.5, 300.0F);
            mob(c, 54, px - 6.5, py, pz + 1.5, 0.0F);
            mob(c, 120, px - 6.5, py, pz + 4.5, 45.0F);
            mob(c, 65, px + 3.5, py + 4.0, pz + 8.5, 0.0F);
            mob(c, 50, px + 1.5, py, pz + 8.5, 0.0F);
        }
    }
}
