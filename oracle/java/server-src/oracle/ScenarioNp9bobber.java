package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "np9bobber" (NP9): what is left of the tick of a fishing bobber that touched an end portal block, run in the End - the rest of
 * {@code Entity.move} after {@code checkBlockCollisions} reads the destination: {@link ScenarioB4bobber} with the player (invulnerable, holding
 * the rod from tick 4) teleported to (100.5, y, 4.5) at tick 3 (the entities of a chunk tick only when the chunks round them are loaded) and an
 * end portal block at (102, y, 4) of the overworld from tick 20. The End's chunk of the platform is loaded by the first crossing (tick 22, the
 * bobber at rest on the portal block); then
 * <ul>
 * <li>28: a bobber at x 102.95 (its box covers the cells x 102 and 103); the End has a cactus in the cell (103, y, 4) (set at 26): the rest
 *     of the block collisions of the loop is read in the End, where the cactus pricks it ({@code Entity.takeDamage}: marked damaged);</li>
 * <li>34: as 28 with a nether portal block (90) in the End's cell (103, y, 4) (set at 32): {@code PortalBlock.onEntityCollision} marks the
 *     bobber as in a portal.</li>
 * </ul>
 * (A fire in the bobber's box at the End's platform cannot be had: the platform's forcer clears the cells over it when the bobber arrives.)
 * Recorded as {@code ptp}, {@code dent} kind 190 and {@code dset}. 50 ticks.
 */
final class ScenarioNp9bobber extends ScenarioDims {
    int by;

    /** A bobber of the player's at rest at (x, y, z) of the overworld, recorded as {@code dent} kind 190. */
    void bobber(Ctx c, double x, double y, double z) {
        net.minecraft.world.World w = worldOf(c, 0);
        net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(w, me(c));
        b.setPosition(x, y, z);
        b.velocityX = 0.0;
        b.velocityY = 0.0;
        b.velocityZ = 0.0;
        w.addEntity(b);
        c.lines.add("dent i:" + c.i + " i:0 i:190 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:0 d:0 d:0 i:0");
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            invulnerable(c);
            by = MathHelper.floor(me(c).y);
        }
        if (i == 3) {
            me(c).networkHandler.teleport(100.5, by, 4.5, 0.0F, 0.0F);
            c.lines.add("ptp i:" + c.i + " d:" + d(100.5) + " d:" + d(by) + " d:" + d(4.5) + " f:" + f(0.0F) + " f:" + f(0.0F));
        }
        if (i == 4) held(c, 0, 346, 1, 0);
        if (i == 20) put(c, 0, 102, by, 4, 119, 0, 2);
        if (i == 22) bobber(c, 102.5, by + 0.5, 4.5);
        if (i == 26) put(c, 1, 103, by, 4, 81, 0, 2);
        if (i == 28) bobber(c, 102.95, by + 0.5, 4.5);
        if (i == 30) put(c, 1, 103, by, 4, 0, 0, 2);
        if (i == 32) put(c, 1, 103, by, 4, 90, 0, 2);
        if (i == 34) bobber(c, 102.95, by + 0.5, 4.5);
        step(c, 0, 0, true);
    }
}
