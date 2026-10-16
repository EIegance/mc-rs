package oracle;

/**
 * Variant "potions" (D162): the player drinks potions. One every 40 ticks (given at {@code g}, drunk from {@code g + 1}:
 * 32 ticks of drinking): healing at full health, harming II and I, healing II and I, regeneration, swiftness II and I,
 * slowness, fire resistance, night vision, invisibility, an extended regeneration over the running one, regeneration II
 * over both, a water bottle, an awkward potion, then milk (all effects cleared). A zombie (night) is fought with
 * Weakness, then Weakness and Strength, then milk and Strength again (an iron sword in slot 1: the attack damage
 * attribute with its modifiers), a second zombie joins, a last poison potion. A second player (joined at 40) watches.
 * Gives are recorded as {@code give i:tick i:slot i:id i:count i:meta}, the zombies as {@code mobat}, the player's
 * health as {@code health i:tick f:bits}.
 */
final class ScenarioPotions extends Scenario {
    /** (potion damage value): one drink per 40 ticks from tick 3; -1: the milk bucket. */
    static final int[] DRINKS = {
        8197, 8236, 8204, 8229, 8197, 8193, 8226, 8194, 8202, 8195, 8198, 8206, 8257, 8225, 0, 8208, -1,
        // the fights: weakness, strength, milk, strength, poison
        8200, 8201, -1, 8201, 8196,
    };
    static final int FIGHTS = 17;
    static final int[][] SPOTS = {{-5, -1}, {-4, -2}, {-6, -1}, {-4, -1}, {1, -3}, {-2, -3}, {3, -2}, {-3, 3}};
    int z1 = -1, z2 = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) c.world.getData().setTimeOfDay(15000L);
        for (int k = 0; k < DRINKS.length; k++) {
            int g = 3 + 40 * k;
            if (i == g) {
                if (DRINKS[k] < 0) PotionUtil.give(c, 0, 335, 1, 0);
                else PotionUtil.give(c, 0, 373, 1, DRINKS[k]);
                if (k >= FIGHTS) PotionUtil.setHealth(c, 20.0F);
            }
            if (i == g + 1) {
                if (DRINKS[k] < 0) PotionUtil.use(c, 335, 1, 0);
                else PotionUtil.use(c, 373, 1, DRINKS[k]);
            }
        }
        int fight = 3 + 40 * FIGHTS;
        if (i == fight - 20) {
            PotionUtil.give(c, 1, 267, 1, 0);
            z1 = PotionUtil.mob(c, 54, SPOTS, 0.0F).networkId;
        }
        if (i == fight + 90) z2 = PotionUtil.mob(c, 54, new int[][]{{-4, 2}, {-3, -3}, {2, 3}, {3, 3}, {-5, 0}}, 90.0F).networkId;
        // the sword is taken in hand once the drink is finished, the potion again before the next one
        for (int k = FIGHTS; k < DRINKS.length; k++) {
            int g = 3 + 40 * k;
            if (i == g + 34) selectSlot(c, 1);
            if (i >= g + 35 && i <= g + 38) {
                if (z1 >= 0 && PotionUtil.entity(c, z1) != null) interact(c, z1, 1);
                if (z2 >= 0 && PotionUtil.entity(c, z2) != null) interact(c, z2, 1);
            }
            if (i == g + 39) selectSlot(c, 0);
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
