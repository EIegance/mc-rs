package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.world.World;

/**
 * Variant "np7endtail" (NP7): what is left of the tick of an entity that changed dimension by an end portal block, run in the
 * End. As {@link ScenarioEndtransfer2}: the {@link ScenarioEndenter} journey to the End (the player stays on the platform,
 * invulnerable), a patch of end portal blocks in the overworld; from 10 ticks after the arrival:
 * <ul>
 * <li>10: a pig over the patch; the End has a cactus at the cell the pig's box covers above the portal layer ({@code xsetb}):
 *     the rest of the block collisions of the move is read in the End, so the old pig is pricked there;</li>
 * <li>18: a pig; the End has fire at (100, 50, 0), the destination of every end portal crossing, where the rest of the move meets it
 *     (the fire is set at 17, taken away at 20);</li>
 * <li>26: a pig with health 0 that falls from 12.5 blocks up so that it touches the portal layer in its 20th tick, the tick in which its
 *     death throes end ({@code setDead} comes before its move): {@code Entity.changeDimension} does nothing for a removed entity;</li>
 * <li>60: an arrow shot straight down at the patch at speed 3: it sticks in the end portal block and
 *     {@code EndPortalBlock.onEntityCollision} sends it to the End in the middle of its tick.</li>
 * </ul>
 * Recorded as {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra} (extra 1: health 0) and {@code xsetb}.
 */
final class ScenarioNp7endtail extends ScenarioEndenter {
    void make(Ctx c, int kind, double x, double y, double z, double vy, int extra) {
        World w = c.world;
        Entity e;
        if (kind == 10) {
            e = new net.minecraft.entity.projectile.ArrowEntity(w, x, y, z);
            e.velocityX = 0.0;
            e.velocityY = vy;
            e.velocityZ = 0.0;
        } else {
            e = net.minecraft.entity.Entities.create(kind, w);
            e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
            if (extra == 1) ((net.minecraft.entity.living.LivingEntity) e).setHealth(0.0F);
        }
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(vy) + " d:" + d(0.0) + " i:" + extra);
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 2) {
            // the patch of end portal blocks, a floor under it, air over it (and a column of air for the pig that falls)
            fill(c, px + 6, py - 4, pz + 6, px + 12, py - 2, pz + 12, 1);
            fill(c, px + 6, py, pz + 6, px + 12, py + 6, pz + 12, 0);
            fill(c, px + 6, py - 1, pz + 6, px + 12, py - 1, pz + 12, 1);
            fill(c, px + 7, py - 1, pz + 7, px + 11, py - 1, pz + 11, 119);
            fill(c, px + 8, py + 7, pz + 8, px + 10, py + 16, pz + 10, 0);
        }
        if (since == 3) xsetb(c, px + 9, py, pz + 9, 81, 0, 2);
        if (since == 10) make(c, 90, px + 9.5, py - 0.6, pz + 9.5, 0.0, 0);
        if (since == 17) xsetb(c, 100, 50, 0, 51, 0, 2);
        if (since == 18) make(c, 90, px + 9.5, py - 0.6, pz + 9.5, 0.0, 0);
        if (since == 20) xsetb(c, 100, 50, 0, 0, 0, 2);
        if (since == 26) make(c, 90, px + 9.5, py + 12.5016, pz + 9.5, 0.0, 1);
        if (since == 60) make(c, 10, px + 9.5, py + 2.0, pz + 9.5, -3.0, 0);
    }
}
