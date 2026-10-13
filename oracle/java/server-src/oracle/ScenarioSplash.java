package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "splash" (D162): splash potions thrown (a right-click on the air, 30 ticks apart from tick 10) at the player's
 * own feet (the look pointing straight down), at a zombie (night) and at a pig a few blocks away, or ahead into the
 * empty field when the target is gone: healing (the undead are hurt by it), harming I and II (a pig dies of it),
 * poison and regeneration (the undead are immune), weakness, strength, speed, slowness, fire resistance, invisibility,
 * night vision, water, an awkward potion and extended / thick ones that have no effect. The effects scale with the
 * distance of each entity within 4 x 2 x 4 of the impact (the thrower and the second player, joined at 40, included).
 * {@code Item.random} (the throw sound's pitch) is pinned to a seed ({@code itemrandom}); gives are recorded as
 * {@code give}, the mobs as {@code mobat}, the player's health as {@code health}.
 */
final class ScenarioSplash extends Scenario {
    /** (splash potion damage value, target): 0 the player's feet, 1 the zombie, 2 the pig, 3 ahead. */
    static final int[][] THROWS = {
        {16389, 0}, {16396, 1}, {16428, 2}, {16388, 2}, {16388, 1}, {16385, 1}, {16385, 2}, {16392, 1}, {16393, 2}, {16386, 2},
        {16394, 1}, {16387, 0}, {16398, 2}, {16390, 1}, {16384, 1}, {16400, 0}, {16396, 0}, {16421, 0}, {16449, 3}, {16416, 1},
        {16428, 0}, {16396, 3}, {16393, 0}, {16386, 0}, {16394, 0},
    };
    int zombie = -1, pig = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.getData().setTimeOfDay(15000L);
            PotionUtil.pinItemRandom(c, 162);
            // a cleared stage with a stone floor around the player: every spot is level
            int px = net.minecraft.util.math.MathHelper.floor(c.p.x), py = net.minecraft.util.math.MathHelper.floor(c.p.y), pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 9, py, pz - 9, px + 9, py + 5, pz + 9, 0, 0);
            PotionUtil.fill(c, px - 9, py - 1, pz - 9, px + 9, py - 1, pz + 9, 1, 0);
        }
        if (i == 2) {
            int px = net.minecraft.util.math.MathHelper.floor(c.p.x), py = net.minecraft.util.math.MathHelper.floor(c.p.y), pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            zombie = D157.place(c, 54, px - 2.5, py, pz + 0.5, 270.0F).networkId;
            pig = D157.place(c, 90, px + 3.5, py, pz + 1.5, 90.0F).networkId;
        }
        for (int k = 0; k < THROWS.length; k++) {
            int g = 10 + 30 * k;
            if (i == g) {
                PotionUtil.give(c, 0, 373, 1, THROWS[k][0]);
                if (k % 3 == 0) PotionUtil.setHealth(c, 20.0F);
                Entity t = null;
                switch (THROWS[k][1]) {
                    case 0: ScenarioThrow2.look(c, 0.0F, 90.0F); break;
                    case 1: t = PotionUtil.entity(c, zombie); break;
                    case 2: t = PotionUtil.entity(c, pig); break;
                    default: ScenarioThrow2.look(c, 90.0F, -5.0F); break;
                }
                if (THROWS[k][1] == 1 || THROWS[k][1] == 2) {
                    if (t != null) ScenarioThrow2.aimAt(c, t, 1.0);
                    else ScenarioThrow2.look(c, 90.0F, -5.0F);
                }
            }
            if (i == g + 2) PotionUtil.use(c, 373, 1, THROWS[k][0]);
        }
        // a potion and a glass bottle used on a block (their useOn does nothing; the client's air packet is not sent)
        int px = net.minecraft.util.math.MathHelper.floor(c.p.x), py = net.minecraft.util.math.MathHelper.floor(c.p.y), pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        if (i == 770) PotionUtil.give(c, 0, 373, 1, 16389);
        if (i == 772) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px, py - 1, pz + 1, 1, 373, 1, 16389, 0.5F, 1.0F, 0.5F));
        if (i == 776) PotionUtil.give(c, 0, 374, 1, 0);
        if (i == 778) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px, py - 1, pz + 1, 1, 374, 1, 0, 0.5F, 1.0F, 0.5F));
    }
}
