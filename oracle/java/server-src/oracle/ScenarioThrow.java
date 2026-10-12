package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.SelectSlotPacket;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;

/**
 * Throwing: snowballs at the ground, at a pig (level, six blocks) and at the second player (joined at 40), 40 eggs at the
 * ground (the one-in-eight chicken roll, and the one-in-32 four), a snowball straight up, and an ender pearl onto the
 * ground (the thrower teleported to where the pearl was, 5 of fall damage). {@code Item.random} (the throw's sound pitch)
 * is pinned to a seed. Every give of the stacks is recorded as {@code given i:tick i:slot i:id i:count}.
 */
final class ScenarioThrow extends Scenario {
    int[] pig;

    /** The client turning to look at an entity (yaw / pitch from the shooter's position to the target's middle). */
    static void aimAt(Ctx c, Entity t) throws Exception {
        if (t == null) return;
        double dx = t.x - c.p.x, dz = t.z - c.p.z;
        double dy = t.y + t.height * 0.5 - (c.p.y + 1.52);
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        look(c, yaw, pitch);
    }

    static void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles a = new PlayerMovePacket.Angles();
        a.yaw = yaw;
        a.pitch = pitch;
        a.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, a);
    }

    /** The held item (the selected slot) thrown: a right-click on the air with the item. */
    static void throwItem(Ctx c, int id) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, 0, 0.0F, 0.0F, 0.0F));
    }

    /** A stack put in a hotbar slot directly (the server's state before the tick). */
    static void give(Ctx c, int slot, int id, int count) {
        c.p.inventory.items[slot] = new ItemStack(id, count, 0);
        c.lines.add("given i:" + c.i + " i:" + slot + " i:" + id + " i:" + count);
    }

    /** The second player (joined at 40), or null. */
    static Entity other(Ctx c) {
        for (Object o : c.world.entities) {
            if (o instanceof ServerPlayerEntity && ((ServerPlayerEntity) o).networkId != c.p.networkId) return (Entity) o;
        }
        return null;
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
            pig = placeMobs(c, 90);
            give(c, 0, 332, 16);
        }
        Entity pigE = pig != null && pig.length > 0 ? entity(c, pig[0]) : null;
        // snowballs at the ground, then at the pig (aimed when thrown; the animals wander)
        if (i == 4) look(c, 0.0F, 60.0F);
        if (i == 5) throwItem(c, 332);
        if (i == 7) look(c, 90.0F, 45.0F);
        if (i == 8) throwItem(c, 332);
        if (i == 10) aimAt(c, pigE);
        if (i == 11) throwItem(c, 332);
        if (i == 14) aimAt(c, pigE);
        if (i == 15) throwItem(c, 332);
        // 40 eggs at the ground, sixteen, sixteen and eight
        if (i == 28) selectSlot(c, 1);
        if (i == 30) look(c, 0.0F, 70.0F);
        if (i == 31) give(c, 1, 344, 16);
        if (i >= 32 && i <= 62 && i % 2 == 0) throwItem(c, 344);
        if (i == 63) give(c, 1, 344, 16);
        if (i >= 65 && i <= 95 && i % 2 == 1) throwItem(c, 344);
        if (i == 97) give(c, 1, 344, 8);
        if (i >= 98 && i <= 112 && i % 2 == 0) throwItem(c, 344);
        // back to the snowballs: at the second player (it joined at 40)
        if (i == 113) selectSlot(c, 0);
        if (i == 115) aimAt(c, other(c));
        if (i == 116) throwItem(c, 332);
        if (i == 118) aimAt(c, other(c));
        if (i == 119) throwItem(c, 332);
        // an ender pearl onto the ground ahead
        if (i == 121) selectSlot(c, 2);
        if (i == 122) look(c, 180.0F, 50.0F);
        if (i == 123) give(c, 2, 368, 1);
        if (i == 124) throwItem(c, 368);
        // a snowball straight up, falling back
        if (i == 150) selectSlot(c, 0);
        if (i == 151) look(c, 0.0F, -80.0F);
        if (i == 152) throwItem(c, 332);
    }
}
