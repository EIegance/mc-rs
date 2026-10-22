package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "pistportal" (the piston-moved entities' {@code Entity.move} tail, nether portal): as {@link ScenarioPortalents2} the player stands in
 * the Nether away from the portal and the overworld has nobody in it. A piston (facing the portal's plane z = cz) extends its head into the cell
 * in front of a portal block, and {@code MovingBlockEntity.moveEntities} pushes what is there (an {@code Entity.move}) into the portal block:
 * <ul>
 * <li>lane x = cx, 40 ticks after the arrival: a primed TNT and falling sand (in the air; {@code fallingTicks} 5), a firework rocket and an arrow
 * stuck in the floor (made at 28), all at rest;</li>
 * <li>lane x = cx + 1, 70 ticks after it: an item, an experience orb and a primed TNT on fire, at rest.</li>
 * </ul>
 * The nether portal block marks each in a portal ({@code Entity.onPortalCollision}); the ones with a base tick (rocket, arrow, item, orb) change
 * dimension in their next tick. Records: {@code pse i:tick i:kind d:x d:y d:z i:extra i:fire i:rest i:fallingTicks} (an entity of the kind {@code
 * add_probe_entity} knows, made before the tick), {@code setb}.
 */
final class ScenarioPistportal extends ScenarioNether {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void ent(Ctx c, int kind, double x, double y, double z, int extra, int fire, boolean rest, int fallingTicks) {
        Entity e = Dimmake.make(c.world, kind, x, y, z, 0.0, 0.0, 0.0, extra);
        if (rest) {
            e.velocityX = 0.0;
            e.velocityY = 0.0;
            e.velocityZ = 0.0;
        }
        if (fallingTicks > 0) ((net.minecraft.entity.FallingBlockEntity) e).fallingTicks = fallingTicks;
        if (fire > 0) e.setOnFireFor(fire);
        c.world.addEntity(e);
        c.lines.add("pse i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + extra + " i:" + fire + " i:" + (rest ? 1 : 0) + " i:" + fallingTicks);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        // the portal is in the plane z = cz (x cx and cx + 1); the pistons at cz - 2 face +z (metadata 3), their heads fill cz - 1
        if (since == 30) {
            setb(c, cx, py, cz - 2, 33, 3, 3);
            setb(c, cx + 1, py, cz - 2, 33, 3, 3);
        }
        if (since == 28) ent(c, 10, cx + 0.5, py + 0.3, cz - 0.5, 0, 0, true, 0);
        if (since == 40) {
            // (a primed TNT is 0.98 high: its position is the floor plus half of that)
            ent(c, 20, cx + 0.5, py + 0.5, cz - 0.5, 0, 0, true, 0);
            ent(c, 21, cx + 0.5, py + 0.9, cz - 0.5, 12, 0, true, 5);
            ent(c, 22, cx + 0.5, py, cz - 0.5, 0, 0, true, 0);
            setb(c, cx - 1, py, cz - 2, 152, 0, 3);
        }
        if (since == 70) {
            ent(c, 1, cx + 1.5, py + 0.13, cz - 0.5, 0, 0, true, 0);
            ent(c, 2, cx + 1.5, py + 0.26, cz - 0.5, 5, 0, true, 0);
            ent(c, 20, cx + 1.5, py + 0.5, cz - 0.5, 0, 5, true, 0);
            setb(c, cx + 2, py, cz - 2, 152, 0, 3);
        }
    }
}
