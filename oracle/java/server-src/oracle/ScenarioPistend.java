package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pistend" (the piston-moved entities' {@code Entity.move} tail, end portal): as {@link ScenarioNp9bobber} the player (invulnerable) is
 * teleported to (100.5, y, 4.5) at tick 3, so that the chunks round the stage are loaded, and stands there. A stage of stone floor and air west of
 * him, in the overworld, with two lanes (z 4 and z 8): a piston at x 91 facing east, a stone block at 92 pushed to 93, the entity in 93 pushed on
 * into the end portal block at x 94 by {@code MovingBlockEntity.moveEntities} ({@code Entity.move}: {@code EndPortalBlock.onEntityCollision} ->
 * {@code changeDimension(1)}, the rest of that move read in the End):
 * <ul>
 * <li>lane z 4, tick 22: an item and an experience orb (at rest on the floor);</li>
 * <li>lane z 8, tick 40: falling sand (in the air, {@code fallingTicks} 5) and a primed TNT (fuse 400).</li>
 * </ul>
 * Recorded as {@code pse} (see {@link ScenarioPistfire}), {@code dset}, {@code ptp}. 90 ticks.
 */
final class ScenarioPistend extends ScenarioDims {
    int by;

    void ent(Ctx c, int kind, double x, double y, double z, int extra, int fallingTicks) {
        Entity e = Dimmake.make(worldOf(c, 0), kind == 402 ? 20 : kind, x, y, z, 0.0, 0.0, 0.0, extra);
        e.velocityX = 0.0;
        e.velocityY = 0.0;
        e.velocityZ = 0.0;
        if (kind == 402) ((net.minecraft.entity.PrimedTntEntity) e).fuseTimer = extra;
        if (fallingTicks > 0) ((net.minecraft.entity.FallingBlockEntity) e).fallingTicks = fallingTicks;
        worldOf(c, 0).addEntity(e);
        c.lines.add("pse i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + extra + " i:0 i:1 i:" + fallingTicks);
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
        if (i == 5) {
            fillIn(c, 0, 88, by, 2, 98, by + 4, 10, 0);
            fillIn(c, 0, 88, by - 1, 2, 98, by - 1, 10, 1);
            for (int z = 4; z <= 8; z += 4) {
                put(c, 0, 91, by, z, 33, 5, 2);
                put(c, 0, 92, by, z, 1, 0, 2);
            }
        }
        if (i == 20) {
            put(c, 0, 94, by, 4, 119, 0, 2);
            put(c, 0, 94, by, 8, 119, 0, 2);
        }
        if (i == 22) {
            put(c, 0, 90, by, 4, 152, 0, 3);
            ent(c, 1, 93.5, by + 0.13, 4.5, 0, 0);
            ent(c, 2, 93.5, by + 0.26, 4.5, 5, 0);
        }
        if (i == 40) {
            put(c, 0, 90, by, 8, 152, 0, 3);
            ent(c, 21, 93.5, by + 0.9, 8.5, 12, 5);
            ent(c, 402, 93.5, by + 0.5, 8.5, 400, 0);
        }
        step(c, 0, 0, true);
    }
}
