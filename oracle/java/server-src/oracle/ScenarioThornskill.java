package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "thornskill" (D197): a player dies of the thorns of a mob. A night (18000), a flat stone stage; the player (health 10
 * from 6) strikes a zombie in an iron chestplate with thorns XXXI at 64, 74 and 84 (the player's spawn protection runs for the
 * first 60 ticks): the roll {@code nextFloat() < 0.15F * 31} always succeeds and the damage is {@code level - 10 = 21},
 * scaled with the difficulty, a "thorns" source whose attacker is the zombie: the message is {@code death.attack.thorns} with the
 * zombie's name. {@code Item.random} (197) and {@code EnchantmentHelper.RANDOM} (1973) are pinned at 1. A second player joins at
 * 40. 120 ticks.
 */
final class ScenarioThornskill extends StageMode {
    int zombie = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 197);
            D197.pinEnchantRandom(c, 1973L);
            c.world.getData().setTimeOfDay(18000L);
            c.lines.add("wtime i:1 l:18000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 9, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
        }
        if (i == 3) give(c, 0, 276, 1, 0);
        if (i == 6) PotionUtil.setHealth(c, 10.0F);
        if (i == 10) zombie = D197.mob(c, 54, px + 1.5, py, pz + 0.5, 0.0F, D197.piece(2, 307, 0).e(7, 31)).networkId;
        if (i == 64 || i == 74 || i == 84) {
            Entity z = entity(c, zombie);
            if (z != null && !z.removed) interact(c, zombie, 1);
        }
    }
}
