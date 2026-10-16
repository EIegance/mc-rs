package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "xpbottle" (P26): experience bottles thrown by the player (a right-click on the air, 30 ticks apart from tick 10)
 * onto a cleared stone field: at the player's own feet (the look straight down), ahead at a shallow angle, at a steep
 * one and backwards. Each impact ({@code EntityExpBottle.onCollision}: world event 2002, then 3 + nextInt(5) + nextInt(5)
 * experience split into orbs, all in the impact's tick, then the bottle is removed) is recorded by the packets of the
 * player's connection; the orbs' Random draws follow the impact. Gives are recorded as {@code give}, the player's
 * state as {@code pstate}, and every entity's NBT hash as {@code enbt}.
 */
final class ScenarioXpbottle extends Scenario {
    /** (look yaw, look pitch): the feet, a shallow throw ahead, a steep one, one backwards. */
    static final float[][] THROWS = {
        {0.0F, 90.0F}, {90.0F, -5.0F}, {45.0F, -30.0F}, {180.0F, -45.0F},
    };

    /** No second player: the thrower alone (its connection is the one recorded). */
    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
        if (i == 1) {
            // the orbs' yaw and velocity are Math.random() draws (ExperienceOrbEntity's constructor, made by the impact): the
            // probe's seeded Math.random and entity Random counter, reset as the leaves variant does
            ServerProbe.resetEntityRandoms();
            // the throw sound's pitch is Item.random's draw (as the splash variant)
            PotionUtil.pinItemRandom(c, 384L);
            // a cleared stage with a stone floor around the player: every landing spot is level
            PotionUtil.fill(c, px - 9, py, pz - 9, px + 9, py + 5, pz + 9, 0, 0);
            PotionUtil.fill(c, px - 9, py - 1, pz - 9, px + 9, py - 1, pz + 9, 1, 0);
        }
        for (int k = 0; k < THROWS.length; k++) {
            int g = 10 + 30 * k;
            if (i == g) {
                PotionUtil.give(c, 0, 384, 16, 0);
                ScenarioThrow2.look(c, THROWS[k][0], THROWS[k][1]);
            }
            if (i == g + 2) PotionUtil.use(c, 384, 1, 0);
        }
    }
}
