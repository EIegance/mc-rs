package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "mobnamed" (D197): a skeleton holding a renamed bow ("Sniper") shoots the player to death. The death message is
 * {@code ProjectileDamageSource.getDeathMessage}: the shooter's hand stack has a custom name and the language file has

 * {@code death.attack.arrow.item}, so the message names the bow. The bow has power II ({@code SkeletonEntity.doRangedAttack}:
 * the arrow's damage grows by {@code level * 0.5 + 0.5}). A night (18000), a flat stone stage; the player's health is
 * 4 from 6; the skeleton (not initialized, the bow in its hand) stands eight blocks west. {@code Item.random} (197) and
 * {@code EnchantmentHelper.RANDOM} (1972) are pinned at 1. A second player joins at 40. 220 ticks. See {@link ScenarioMobnamed2}.
 */
class ScenarioMobnamed extends StageMode {
    /** The killer: kind, offset, equipment. */
    int kind() {
        return 51;
    }

    double dx() {
        return -8.5;
    }

    D197.Piece[] gear() {
        return new D197.Piece[]{D197.piece(0, 261, 0).e(48, 2).named("Sniper")};
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 197);
            D197.pinEnchantRandom(c, 1972L);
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
        if (i == 6) PotionUtil.setHealth(c, 4.0F);
        if (i == 10) D197.mob(c, kind(), px + dx(), py, pz + 0.5, 0.0F, gear());
    }
}
