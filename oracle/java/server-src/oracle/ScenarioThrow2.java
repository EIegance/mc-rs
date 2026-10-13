package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.SelectSlotPacket;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;

/**
 * Throwing, part 2 (D141 gaps): in creative mode a snowball thrown at the ground (not used up), a creative ender pearl
 * (nothing happens, the stack stays), a creative snowball again; then survival again, and snowballs thrown at the second
 * player (joined at 40; its spawn protection is over by 100) so that a throwable hits a player (damage 0: nothing
 * happens to it). No animals are spawned in this suite, so the snowballs have only the second player to hit.
 * {@code Item.random} (the throw's sound pitch) is pinned to a seed. Every give of the stacks is recorded as
 * {@code given i:tick i:slot i:id i:count}; the creative flag as {@code creative i:tick i:flag}.
 */
final class ScenarioThrow2 extends Scenario {

    /** The client turning to look at an entity (yaw / pitch from the shooter's position to the target's middle). */
    static void aimAt(Ctx c, Entity t) throws Exception {
        aimAt(c, t, 0.0);
    }

    /** A double as the golden's raw-bits token. */
    static String bits(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    /** As {@link #aimAt(Ctx, Entity)}, the aim raised by {@code lift} blocks (a thrown snowball falls on its way). */
    static void aimAt(Ctx c, Entity t, double lift) throws Exception {
        if (t == null) {
            c.lines.add("aim i:" + c.i + " i:0");
            return;
        }
        double dx = t.x - c.p.x, dz = t.z - c.p.z;
        double dy = t.y + t.height * 0.5 + lift - (c.p.y + 1.52);
        c.lines.add("aim i:" + c.i + " i:1 d:" + bits(t.x) + " d:" + bits(t.y) + " d:" + bits(t.z) + " d:" + bits(c.p.x) + " d:" + bits(c.p.y) + " d:" + bits(c.p.z));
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

    /** The creative flag set between ticks (the server's state; no packet, as the probe's set). */
    static void setCreative(Ctx c, boolean on) {
        c.p.abilities.creativeMode = on;
        c.lines.add("creative i:" + c.i + " i:" + (on ? 1 : 0));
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
        if (i == 2) give(c, 0, 332, 16);
        // creative: a snowball at the ground (not used up), the pearl (nothing), a snowball again
        if (i == 3) setCreative(c, true);
        if (i == 4) look(c, 0.0F, 60.0F);
        if (i == 5) throwItem(c, 332);
        if (i == 7) selectSlot(c, 2);
        if (i == 8) give(c, 2, 368, 1);
        if (i == 9) throwItem(c, 368);
        if (i == 11) selectSlot(c, 0);
        if (i == 12) throwItem(c, 332);
        if (i == 14) setCreative(c, false);
        // survival: the snowball used up, then at the second player (it joined at 40)
        if (i == 16) give(c, 0, 332, 16);
        if (i == 18) look(c, 0.0F, 60.0F);
        if (i == 19) throwItem(c, 332);
        // the second player stands behind a wall of the spawn's terrain: its cells are cleared to air (flags 2, as a block
        // set of the probe between ticks), so that the snowballs reach it
        if (i == 100) {
            for (int x = 268; x <= 270; x++) {
                for (int y = 79; y <= 83; y++) {
                    for (int z = 196; z <= 200; z++) {
                        c.world.setBlockWithMetadata(x, y, z, 0, 0, 2);
                        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:0 i:0");
                    }
                }
            }
        }
        if (i == 105) aimAt(c, other(c), 1.5);
        if (i == 106) throwItem(c, 332);
        if (i == 108) aimAt(c, other(c), 2.5);
        if (i == 109) throwItem(c, 332);
        if (i == 111) aimAt(c, other(c), 3.5);
        if (i == 112) throwItem(c, 332);
    }
}
