package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;

/**
 * A player draws a bow: with no arrow (nothing starts), a draw too short for an arrow, a medium draw that hits a pig, a
 * full draw (a critical arrow) at the cow, the shortest draw that shoots, 19 and 20 ticks, and a steep shot into the ground at the player's feet that is picked up again
 * once it stopped shaking. {@code Item.random} (the bow's sound pitch) is pinned to a seed.
 */
final class ScenarioBow extends Scenario {
    int[] ids;

    /** The client turning to look at an entity (yaw / pitch from the shooter's position to the target's middle). */
    static void aim(Ctx c, Entity t) throws Exception {
        aim(c, t, 0.5);
    }

    /** ... at the given fraction of the target's height (the arrow leaves 1.52 above the shooter's feet). */
    static void aim(Ctx c, Entity t, double frac) throws Exception {
        c.lines.add("aimed i:" + c.i + " i:" + t.networkId + " d:" + Long.toHexString(Double.doubleToRawLongBits(t.x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(t.y))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(t.z)));
        double dx = t.x - c.p.x, dz = t.z - c.p.z;
        double dy = t.y + t.height * frac - (c.p.y + 1.52);
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        look(c, yaw, pitch);
    }

    /** The first of the entities (by network id) that is alive and within 6 blocks of the shooter, or null. */
    static Entity level(Ctx c, int... ids) {
        for (int id : ids) {
            Entity t = entity(c, id);
            if (t == null || t.removed) continue;
            if (t instanceof net.minecraft.entity.living.LivingEntity && ((net.minecraft.entity.living.LivingEntity) t).getHealth() <= 0) continue;
            double dx = t.x - c.p.x, dz = t.z - c.p.z;
            if (Math.abs(t.y - c.p.y) < 8.0 && dx * dx + dz * dz < 36.0) return t;
        }
        return null;
    }

    /** A yaw (0, 90, 180, 270) towards a solid block level with the shooter's feet that has air above it, so an arrow
     * shot steeply down that way sticks right next to the shooter on firm ground (there are pits around the spawn). */
    static float groundYaw(Ctx c) {
        int fx = net.minecraft.util.math.MathHelper.floor(c.p.x), fy = net.minecraft.util.math.MathHelper.floor(c.p.y), fz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        for (int k = 0; k < 4; k++) {
            float yaw = 90.0F * k;
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x - Math.sin(Math.toRadians(yaw)) * 0.6);
            int bz = net.minecraft.util.math.MathHelper.floor(c.p.z + Math.cos(Math.toRadians(yaw)) * 0.6);
            if (c.world.getBlock(bx, fy - 1, bz) != 0 && c.world.getBlock(bx, fy, bz) == 0 && c.world.getBlock(bx, fy - 1, bz) != 18) {
                c.lines.add("groundyaw i:" + k + " i:" + c.world.getBlock(bx, fy - 1, bz));
                return yaw;
            }
        }
        throw new IllegalStateException("no firm ground next to the shooter");
    }

    static void look(Ctx c, float yaw, float pitch) throws Exception {
        net.minecraft.network.packet.PlayerMovePacket.Angles a = new net.minecraft.network.packet.PlayerMovePacket.Angles();
        a.yaw = yaw;
        a.pitch = pitch;
        a.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, a);
    }

    static void useBow(Ctx c) throws Exception {
        ItemStack s = c.p.inventory.items[0];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 261, 1, s == null ? 0 : s.getMetadata(), 0.0F, 0.0F, 0.0F));
    }

    static void release(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(5, 0, 0, 0, 0));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            try {
                java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
                f.setAccessible(true);
                f.set(null, new java.util.Random(95)); // protected static in the original
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:95");
        }
        if (i == 2) {
            ids = placeMobs(c, 90, 92, 94);
            c.p.inventory.items[0] = new ItemStack(261, 1, 0);
        }
        Entity pig = ids != null && ids.length > 0 ? level(c, ids[0]) : null;
        // the target of the shots that need a hit: a squid out of the water stays where it is (pigs and cows wander off
        // the ledges around the spawn)
        Entity cow = ids != null && ids.length > 2 ? level(c, ids[2], ids[0], ids[1]) : null;
        // no arrow yet: the use starts nothing (the menu is sent again)
        if (i == 4) useBow(c);
        if (i == 6) release(c);
        if (i == 7) c.p.inventory.items[1] = new ItemStack(262, 8, 0);
        // a draw too short for an arrow
        if (i == 10 && pig != null) aim(c, pig);
        if (i == 11) useBow(c);
        if (i == 13) release(c);
        // a medium draw at the pig (aimed when it is released, the animals wander)
        if (i == 17) useBow(c);
        if (i == 27) {
            if (pig != null) aim(c, pig);
            release(c);
        }
        // a full draw (critical) at the cow
        if (i == 31) useBow(c);
        if (i == 57) {
            if (cow != null) aim(c, cow);
            release(c);
        }
        // a steep shot into the ground at the feet; it is picked up when it stopped shaking
        if (i == 60) look(c, groundYaw(c), 80.0F);
        if (i == 61) useBow(c);
        if (i == 75) release(c);
        // a second medium draw at the pig
        if (i == 91) useBow(c);
        if (i == 99) {
            if (cow != null) aim(c, cow);
            release(c);
        }
        // the shortest draw that shoots (3 ticks: the arrow creeps out of the shooter's own box)
        if (i == 101) look(c, 90.0F, 0.0F);
        if (i == 102) useBow(c);
        if (i == 105) release(c);
        // 19 ticks (not quite full) and exactly 20 ticks (critical), flat and far away
        if (i == 110) look(c, 40.0F, 5.0F);
        if (i == 111) useBow(c);
        if (i == 130) release(c);
        if (i == 132) useBow(c);
        if (i == 152) {
            if (cow != null) aim(c, cow);
            release(c);
        }
        // drawn, then the slot changes while drawn (the draw is dropped) and the release finds nothing
        if (i == 160) look(c, 0.0F, 0.0F);
        if (i == 161) useBow(c);
        if (i == 170) selectSlot(c, 1);
        if (i == 173) release(c);
        if (i == 175) selectSlot(c, 0);
    }
}
