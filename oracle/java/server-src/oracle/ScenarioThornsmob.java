package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "thornsmob" (D197): thorns on a mob victim and from arrows. A night (15000), a flat stone stage, the player in
 * survival; {@code Item.random} (197) and {@code EnchantmentHelper.RANDOM} (1971) are pinned at 1.
 * <ul>
 * <li>Melee (10 to 158): three zombies (not initialized) walk up from east (Z1: a leather helmet one point from breaking with
 * thorns III), west (Z2: an iron chestplate with thorns III and unbreaking III, iron leggings with protection II) and south
 * (Z3: a diamond sword with thorns II in its hand, which counts as equipment: the thorns wear the sword, and iron boots with
 * feather falling IV and fire protection II). The player strikes them in turn with a diamond sword every 8 ticks: each blow that
 * hurts rolls the thorns on the player's Random (a success hurts the player by {@code 1 + nextInt(4)}, scaled with the
 * difficulty, with the sound), and the piece wears by 3 or 1 (unbreaking draws the zombie's Random; a broken piece sounds and
 * leaves a stack of size 0). The zombies hit back; the player's health is set to 20 now and then.</li>
 * <li>Arrows at a pig (160 to 300): a pig 6.5 blocks east in an iron chestplate with thorns VII (the roll always succeeds)
 * and a helmet with thorns I, protection II and projectile protection IV. The player draws a bow (slot 0, arrows in slot 1) and shoots four times at 165, 200, 235, 270 (released 20
 * ticks later): an arrow that hurts the pig rolls the thorns on the arrow's Random and hurts the shooter, then the bow-hit
 * sound.</li>
 * <li>An arrow at a player in thorns armour (300 to 420): the player wears an iron chestplate with thorns III and a helmet
 * with thorns I; a skeleton with a bow eight blocks west shoots at him. A hit rolls the thorns on the arrow's Random and hurts
 * the skeleton; from 350 the chestplate has thorns XXXI (damage 21: the skeleton dies and the player gets the kill).</li>
 * </ul>
 * A second player joins at 40. 420 ticks.
 */
final class ScenarioThornsmob extends StageMode {
    int[] z = {-1, -1, -1};
    int pig = -1;

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 197);
            D197.pinEnchantRandom(c, 1971L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 9, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
        }
        if (i == 3) {
            give(c, 0, 276, 1, 0);
            give(c, 1, 262, 64, 0);
        }
        if (i == 10) {
            z[0] = D197.mob(c, 54, px + 4.5, py, pz + 0.5, 0.0F, D197.piece(4, 298, 54).e(7, 3)).networkId;
            z[1] = D197.mob(c, 54, px - 4.5, py, pz + 0.5, 0.0F, D197.piece(2, 307, 0).e(7, 3).e(34, 3), D197.piece(1, 308, 0).e(0, 2)).networkId;
            z[2] = D197.mob(c, 54, px + 0.5, py, pz + 4.5, 0.0F, D197.piece(0, 276, 0).e(7, 2), D197.piece(1, 309, 0).e(2, 4).e(1, 2)).networkId;
        }
        if (i >= 12 && i <= 148 && (i - 12) % 8 == 0) {
            int k = (i - 12) / 8;
            int id = z[k % 3];
            Entity e = entity(c, id);
            if (e != null && !e.removed) interact(c, id, 1);
        }
        if (i == 100 || i == 130 || i == 158 || i == 198 || i == 233 || i == 268 || i == 298 || i == 330 || i == 360 || i == 390) PotionUtil.setHealth(c, 20.0F);
        if (i == 160) {
            give(c, 0, 261, 1, 0);
            pig = D197.mob(c, 90, px + 6.5, py, pz + 0.5, 90.0F, D197.piece(2, 307, 0).e(7, 7), D197.piece(4, 306, 0).e(7, 1).e(0, 2).e(4, 4)).networkId;
        }
        int[] shots = {165, 200, 235, 270};
        boolean aimed = false;
        for (int s : shots) {
            Entity p = entity(c, pig);
            if (i == s && p != null && !p.removed) {
                ScenarioBow.aim(c, p);
                aimed = true;
            }
            if (i == s + 1) ScenarioBow.useBow(c);
            if (i == s + 21) ScenarioBow.release(c);
        }
        if (i == 300) {
            armor(c, 2, 307, 7, 3);
            armor(c, 3, 306, 7, 1);
            D197.mob(c, 51, px - 8.5, py, pz + 0.5, 0.0F, D197.piece(0, 261, 0));
        }
        // thorns XXXI: the roll always succeeds and the damage is level - 10 = 21 (an arrow that hits kills the skeleton, which
        // is then the player's kill)
        if (i == 350) armor(c, 2, 307, 7, 31);
        // the bow shots are aimed by yaw / pitch packets; otherwise the client stands
        if (!aimed) standStill(c);
        runGives(c);
        runNamedGives(c);
    }
}
