package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "thornsmm" (D203): thorns on a mob that another mob hits (D197 left it open). A night (15000), a flat stone stage, three
 * pens of stone walls (their zombies cannot see the player, so they go for the villager): {@code Item.random} (203) and {@code
 * EnchantmentHelper.RANDOM} (2031) are pinned at 1.
 * <ul>
 * <li>East pen A: a villager in a leather helmet one point from breaking with thorns III and an iron chestplate with thorns III and
 * unbreaking III; a zombie (not initialized) hits him again and again: every blow that hurts rolls the thorns on the zombie's Random
 * (a success hurts the zombie by {@code 1 + nextInt(4)} and sounds), and the first piece with thorns wears by 3 or 1 (unbreaking
 * draws the villager's Random; the broken helmet sounds and leaves a stack of size 0);</li>
 * <li>pen B: a villager with thorns XXXI on his chestplate (the roll always succeeds, damage 21 kills the zombie, which then drops
 * its loot: the villager is its killer);</li>
 * <li>west pen C: a villager with an iron chestplate with thorns I and a stone sword in his hand with thorns II (the first piece in
 * the equipment order wears), against a zombie.</li>
 * </ul>
 * A second player joins at 40. 360 ticks.
 */
final class ScenarioThornsmm extends StageMode {
    void wall(Ctx c, int x0, int z0, int x1, int z1) {
        fill(c, x0, py, z0, x1, py + 3, z1, 1);
    }

    void pen(Ctx c, int x0, int z0) {
        // the interior x0..x0+4, z0..z0+4
        wall(c, x0 - 1, z0 - 1, x0 + 5, z0 - 1);
        wall(c, x0 - 1, z0 + 5, x0 + 5, z0 + 5);
        wall(c, x0 - 1, z0, x0 - 1, z0 + 4);
        wall(c, x0 + 5, z0, x0 + 5, z0 + 4);
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 203);
            D197.pinEnchantRandom(c, 2031L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 9, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
            pen(c, px + 5, pz - 8);
            pen(c, px + 5, pz + 4);
            pen(c, px - 11, pz - 2);
        }
        if (i == 10) {
            D197.mob(c, 120, px + 9.5, py, pz - 5.5, 0.0F, D197.piece(4, 298, 54).e(7, 3), D197.piece(3, 307, 0).e(7, 3).e(34, 3));
            D197.mob(c, 54, px + 6.5, py, pz - 5.5, 0.0F);
            D197.mob(c, 120, px + 9.5, py, pz + 7.5, 0.0F, D197.piece(3, 307, 0).e(7, 31));
            D197.mob(c, 54, px + 6.5, py, pz + 7.5, 0.0F);
            D197.mob(c, 120, px - 7.5, py, pz + 0.5, 0.0F, D197.piece(3, 307, 0).e(7, 1), D197.piece(0, 272, 0).e(7, 2));
            D197.mob(c, 54, px - 10.5, py, pz + 0.5, 0.0F);
        }
        standStill(c);
    }
}
