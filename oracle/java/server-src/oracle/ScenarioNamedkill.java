package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "namedkill" (D196): a zombie named by its spawn egg ("Bob", {@code setCustomName} after the mob is added) kills the
 * player, who wears thorns armour (a chestplate with thorns III, a helmet with thorns I: the highest level rolls
 * {@code nextFloat() < 0.15F * level} on the zombie's Random for each hit, a success hurts the zombie by {@code 1 + nextInt(4)}
 * with the "damage.thorns" sound, and the chestplate, the first piece with thorns, wears by 3 or by 1). At 3 it is night
 * (18000: the zombie does not burn); the player (health set to 4 at 6) uses the egg on the floor at 10; the zombie walks up
 * and hits until the player dies: the message is "death.attack.mob" with the zombie's custom name. {@code Item.random} is
 * pinned at tick 1. The second player joins at 40. 200 ticks.
 */
final class ScenarioNamedkill extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 196);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            armor(c, 2, 307, 7, 3);
            armor(c, 3, 306, 7, 1);
            giveNamedAt(5, 0, 383, 1, 54, "Bob");
            select(8, 0);
            click(10, px + 2, py - 1, pz + 2, 1);
        }
        if (c.i == 3) {
            c.world.getData().setTimeOfDay(18000L);
            c.lines.add("settime i:" + c.i + " l:18000");
        }
        if (c.i == 6) {
            c.p.setHealth(4.0F);
            c.lines.add("health i:" + c.i + " f:" + Integer.toHexString(Float.floatToRawIntBits(4.0F)));
        }
        runGives(c);
        runNamedGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }
}
