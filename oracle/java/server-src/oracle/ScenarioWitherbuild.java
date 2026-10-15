package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "witherbuild" (D22x, the wither): building it and its first minutes, at difficulty normal (2). The player is in creative mode
 * (the withers ignore it; the explosions push it and do it no harm) in a stone arena (15 x 10 x 13). The client builds, with soul sand
 * and wither skeleton skulls (slots 0 to 2): at 8 to 32 three T shapes of soul sand (an x-axis one at z + 3, one along z at x + 4, and a
 * decoy at z + 6), then the skulls: the decoy's middle skull is a skeleton skull (nothing happens), the x-axis T's third skull (at 52) and
 * the z-axis T's (at 60) each summon a wither (`SkullBlock.trySpawn` in both orientations, the ten blocks cleared, the 120 particles'
 * draws, the wither with 220 ticks of invulnerability and a third of its health, the health ramp, the explosion of power 7 at the end and
 * the global event). Animals, a zombie, a skeleton, a villager and a bat are put in the arena at 70 (they die in the explosions at 272 and 280) and another group at 284; the withers target the ones that are
 * not undead once the summoning is over (skulls, the wither effect, the kills, the shooter's healing, the block breaking after the wither
 * was hurt). The static Item.random is pinned (drops). No second player.
 */
final class ScenarioWitherbuild extends WitherBase {
    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            PotionUtil.pinItemRandom(c, 223);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            arena(c);
            giveAt(2, 0, 88, 12, 0);
            giveAt(2, 1, 397, 8, 1);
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
            // the decoy: wither, skeleton, wither
            select(34, 1);
            click(36, px - 1, py + 1, pz + 6, 1);
            select(38, 2);
            click(40, px, py + 1, pz + 6, 1);
            select(42, 1);
            click(44, px + 1, py + 1, pz + 6, 1);
            // the x-axis T: the middle, the west end, the east end (the wither appears)
            click(48, px, py + 1, pz + 3, 1);
            click(50, px - 1, py + 1, pz + 3, 1);
            click(52, px + 1, py + 1, pz + 3, 1);
            // the z-axis T
            click(56, px + 4, py + 1, pz + 2, 1);
            click(58, px + 4, py + 1, pz + 3, 1);
            click(60, px + 4, py + 1, pz + 4, 1);
        }
        if (i == 3) gameMode(c, 1);
        runGives(c);
        if (i < 4) return;
        runPlan(c);
        if (i == 70) {
            mob(c, 91, px - 5.5, py, pz + 7.5, 10.0F);
            mob(c, 91, px + 5.5, py, pz + 7.5, 100.0F);
            mob(c, 92, px - 3.5, py, pz + 8.5, 200.0F);
            mob(c, 90, px + 6.5, py, pz + 1.5, 300.0F);
            mob(c, 54, px - 6.5, py, pz + 1.5, 0.0F);
            mob(c, 51, px + 2.5, py, pz + 8.5, 90.0F);
            mob(c, 120, px - 6.5, py, pz + 5.5, 45.0F);
            mob(c, 65, px + 3.5, py + 4.0, pz + 8.5, 0.0F);
        }
        // a second group after the explosions (the first one died in them): the withers shoot at these
        if (i == 284) {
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
