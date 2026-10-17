package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.world.World;

/**
 * Variant "portalents2" (P13b): what {@link ScenarioPortalents} left out, through the overworld's nether portal (as there, the
 * player stands in the Nether away from the portal and the overworld has nobody in it). From 40 ticks after the arrival:
 * <ul>
 * <li>40: a pig with {@code setHealth(0)} in the portal cell (a mob in its death throes: {@code deathTime} runs, {@code
 * isAlive()} is false, so {@code PlayerManager.changeDimension} neither adds it to the Nether nor places it; only the copy made
 * from its NBT arrives, at the scaled position);</li>
 * <li>45: a fishing rod in the player's selected slot;</li>
 * <li>50: a fishing bobber of that player's (thrown by his constructor, then put in the portal cell at rest, {@code inPortal}
 * set), which changes dimension in its first tick: it has no registry key, so no copy is made; the old object is added to the
 * Nether, placed by the portal forcer, ticks there once, and is removed;</li>
 * <li>55: a fishing bobber of the player's in the Nether, on the lowest portal block near him, at rest (recorded as {@code nent i:tick
 * d:x d:y d:z i:extra}): its first move touches the portal ({@code PortalBlock.onEntityCollision}), it changes dimension in the
 * next tick, and in the overworld, where its thrower is not, the thrower is read at his place in the Nether (8 times closer to
 * the origin than the bobber now is);</li>
 * <li>60: a piston (north of the portal, facing it) and, at 70, a redstone block beside it and a pig in the cell the piston head
 * extends into: the head pushes the pig into the portal block.</li>
 * </ul>
 * Recorded as {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra} (kinds: the entity ids; 190 a fishing bobber of the
 * player; extra 1 on a mob: health 0), plus {@code setb} and {@code nheld}.
 */
final class ScenarioPortalents2 extends ScenarioNether {
    void make(Ctx c, int kind, double x, double y, double z, int extra) {
        World w = c.world;
        Entity e;
        if (kind == 190) {
            net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(w, c.p);
            b.setPosition(x, y, z);
            b.velocityX = 0.0;
            b.velocityY = 0.0;
            b.velocityZ = 0.0;
            try {
                java.lang.reflect.Field f = Names.field(Entity.class, "inPortal");
                f.setAccessible(true);
                f.setBoolean(b, extra == 1);
            } catch (ReflectiveOperationException ex) {
                throw new RuntimeException(ex);
            }
            e = b;
        } else {
            e = net.minecraft.entity.Entities.create(kind, w);
            e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
            if (extra == 1) ((LivingEntity) e).setHealth(0.0F);
        }
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(0.0) + " d:" + d(0.0) + " i:" + extra);
    }

    /** A bobber of the player's in the Nether, at rest in the lowest portal block within 12 blocks of him. */
    void makeNetherBobber(Ctx c) {
        net.minecraft.server.world.ServerWorld nw = c.server.worlds[1];
        int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        for (int y = 0; y < 128; y++)
            for (int dx = -12; dx <= 12; dx++)
                for (int dz = -12; dz <= 12; dz++) {
                    if (nw.getBlock(bx + dx, y, bz + dz) != 90) continue;
                    double x = bx + dx + 0.5, py2 = y + 0.1, z = bz + dz + 0.5;
                    net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(nw, c.p);
                    b.setPosition(x, py2, z);
                    b.velocityX = 0.0;
                    b.velocityY = 0.0;
                    b.velocityZ = 0.0;
                    nw.addEntity(b);
                    c.lines.add("nent i:" + c.i + " d:" + d(x) + " d:" + d(py2) + " d:" + d(z) + " i:0");
                    return;
                }
        throw new IllegalStateException("no portal block near the player");
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        double x = cx + 0.5, y = py + 0.1, z = cz + 0.5;
        if (since == 40) make(c, 90, x, y, z, 1);
        if (since == 45) nheld(c, 0, 346, 1, 0);
        if (since == 50) make(c, 190, x, y, z, 1);
        if (since == 55) makeNetherBobber(c);
        // the portal is in the plane z = cz (x cx and cx + 1); the piston at cz - 2 faces +z (metadata 3), its head fills cz - 1
        if (since == 60) setb(c, cx, py, cz - 2, 33, 3, 3);
        if (since == 70) {
            setb(c, cx + 1, py, cz - 2, 152, 0, 3);
            make(c, 90, cx + 0.5, py, cz - 0.5, 0);
        }
    }
}
