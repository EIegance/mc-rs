package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.world.World;

/**
 * Variant "endtransfer2" (P13b): mobs through an end portal that {@link ScenarioEndtransfer} left out. As there, the {@link
 * ScenarioEndenter} journey to the End (the player stays on the platform, invulnerable); from 10 ticks after the arrival, every 8
 * ticks, one mob is made over the patch of end portal blocks in the overworld (inside the portal layer, 0.6 above the floor, so
 * its first move touches a portal block): a bat (it takes off from its roost at its first AI step), a pig with {@code
 * setHealth(0)} (a mob in its death throes is not {@code isAlive()}: {@code PlayerManager.changeDimension} neither adds it to the
 * End nor builds the platform for it, only the copy made from its NBT arrives), a bat with {@code setHealth(0)}, and a live pig
 * after them (the platform already built). Recorded as {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra} (extra 1:
 * health 0).
 */
final class ScenarioEndtransfer2 extends ScenarioEndenter {
    static final int[][] SCRIPT = {{65, 0}, {90, 1}, {65, 1}, {90, 0}};

    void make(Ctx c, int kind, int extra) {
        double x = px + 9.5, y = py - 0.6, z = pz + 9.5;
        World w = c.world;
        Entity e = net.minecraft.entity.Entities.create(kind, w);
        e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
        if (extra == 1) ((LivingEntity) e).setHealth(0.0F);
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(0.0) + " d:" + d(0.0) + " i:" + extra);
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 2) {
            // the patch of end portal blocks, a floor under it, air over it
            fill(c, px + 6, py - 4, pz + 6, px + 12, py - 2, pz + 12, 1);
            fill(c, px + 6, py, pz + 6, px + 12, py + 6, pz + 12, 0);
            fill(c, px + 6, py - 1, pz + 6, px + 12, py - 1, pz + 12, 1);
            fill(c, px + 7, py - 1, pz + 7, px + 11, py - 1, pz + 11, 119);
        }
        if (since >= 10 && (since - 10) % 8 == 0 && (since - 10) / 8 < SCRIPT.length) {
            int[] s = SCRIPT[(since - 10) / 8];
            make(c, s[0], s[1]);
        }
    }
}
