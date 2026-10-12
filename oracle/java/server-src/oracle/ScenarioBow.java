package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;

/**
 * A player draws a bow: with no arrow (nothing starts), a draw too short for an arrow, a medium draw that hits a pig, a
 * full draw (a critical arrow) at the cow, and a steep shot into the ground at the player's feet that is picked up again
 * once it stopped shaking. {@code Item.random} (the bow's sound pitch) is pinned to a seed.
 */
final class ScenarioBow extends Scenario {
    int[] ids;

    /** The client turning to look at an entity (yaw / pitch from the shooter's position to the target's middle). */
    static void aim(Ctx c, Entity t) throws Exception {
        double dx = t.x - c.p.x, dz = t.z - c.p.z;
        double dy = t.y + t.height / 2.0 - (c.p.y + 1.52);
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        look(c, yaw, pitch);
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
            ids = placeMobs(c, 90, 92);
            c.p.inventory.items[0] = new ItemStack(261, 1, 0);
        }
        Entity pig = ids != null && ids.length > 0 ? entity(c, ids[0]) : null;
        Entity cow = ids != null && ids.length > 1 ? entity(c, ids[1]) : null;
        // no arrow yet: the use starts nothing (the menu is sent again)
        if (i == 4) useBow(c);
        if (i == 6) release(c);
        if (i == 7) c.p.inventory.items[1] = new ItemStack(262, 8, 0);
        // a draw too short for an arrow
        if (i == 10 && pig != null) aim(c, pig);
        if (i == 11) useBow(c);
        if (i == 13) release(c);
        // a medium draw at the pig
        if (i == 16 && pig != null) aim(c, pig);
        if (i == 17) useBow(c);
        if (i == 27) release(c);
        // a full draw (critical) at the cow
        if (i == 30 && cow != null) aim(c, cow);
        if (i == 31) useBow(c);
        if (i == 57) release(c);
        // a steep shot into the ground at the feet; it is picked up when it stopped shaking
        if (i == 60) look(c, 0.0F, 60.0F);
        if (i == 61) useBow(c);
        if (i == 75) release(c);
        // a second medium draw at the pig, a flat full shot far away
        if (i == 90 && pig != null) aim(c, pig);
        if (i == 91) useBow(c);
        if (i == 99) release(c);
        if (i == 110) look(c, 40.0F, 5.0F);
        if (i == 111) useBow(c);
        if (i == 140) release(c);
        // drawn and released at once, then the slot changes while drawn (the draw is dropped)
        if (i == 150) look(c, 0.0F, 0.0F);
        if (i == 151) useBow(c);
        if (i == 160) selectSlot(c, 1);
        if (i == 163) release(c);
        if (i == 165) selectSlot(c, 0);
    }
}
