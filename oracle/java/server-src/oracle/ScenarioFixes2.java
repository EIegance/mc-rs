package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "fixes2" (D208 mutant kills): the stage and script of ScenarioFixes, plus a primed TNT (lit at 4 in the pit, blows at 84) that destroys
 * the cart with the pig in it (a destroyed cart's mob rider is put back on it first) and hurts without breaking a second cart
 * 7.8 blocks away, a pig that stands in a cart at rest (it does not board), and arrows shot into a stone and a wooden pressure
 * plate, a detector rail and a cobweb. Variant "fixes" (D208): paths that used to say "not ported". A minecart put on a raised line of rails is knocked east by a
 * sprinting hit; a pig that stands on the line east of the cart climbs into it (a mob boards a moving rideable cart), the cart leaves the end
 * of the line and falls into a pit (the pig rider takes the fall). A burning primed TNT sits in a pool of water: the fire is put
 * out with a fizz drawn from its own Random ({@code tntfire i:tick d:x d:y d:z i:seconds}). A second player watches from 40.
 */
final class ScenarioFixes2 extends StageMode {
    int cart2 = -1;

    static String hx(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    int find(Ctx c, int not) {
        int id = -1;
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.MinecartEntity && ((net.minecraft.entity.Entity) o).networkId != not) id = ((net.minecraft.entity.Entity) o).networkId;
        }
        return id;
    }

    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.5F));
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the stage: air, a stone floor, and a pit at the west end where the line ends
            fill(c, px - 10, py - 7, pz - 6, px + 10, py + 5, pz + 8, 0);
            fill(c, px - 10, py - 1, pz - 6, px + 2, py - 1, pz + 8, 1);
            fill(c, px + 3, py - 6, pz - 6, px + 10, py - 6, pz + 8, 1);
            // the raised line: stone at py, rails at py + 1 from x - 6 to x + 2
            for (int x = px - 6; x <= px + 2; x++) {
                put(c, x, py, pz + 4, 1, 0);
                put(c, x, py + 1, pz + 4, 66, 0);
            }
            // a pool for the burning TNT: stone around, water inside
            fill(c, px - 6, py - 1, pz - 3, px - 4, py - 1, pz - 1, 1);
            fill(c, px - 7, py, pz - 3, px - 7, py + 1, pz - 1, 1);
            fill(c, px - 3, py, pz - 3, px - 3, py + 1, pz - 1, 1);
            fill(c, px - 6, py, pz - 4, px - 4, py + 1, pz - 4, 1);
            fill(c, px - 6, py, pz, px - 4, py + 1, pz, 1);
            fill(c, px - 6, py, pz - 3, px - 4, py + 1, pz - 1, 9);
            // a ledge beside the line for the pig (it is only brushed by the passing cart)
            fill(c, px - 4, py, pz + 5, px + 1, py, pz + 5, 1);
            give(c, 0, 328, 2, 0);
            give(c, 1, 276, 1, 0);
        }
        // the pig on the line, near its west end
        if (i == 36) D157.place(c, 90, px - 1.5, py + 1.0, pz + 5.5, 0.0F);
        if (i == 40) click(c, px - 4, py + 1, pz + 4, 1);
        if (i == 42) cart2 = find(c, -1);
        if (i == 46) look(c, 270.0F, 0.0F);
        if (i == 48) action(c, 4);
        if (i == 49) selectSlot(c, 8);
        if (i == 50) interact(c, cart2, 1);
        // a burning TNT in the pool
        if (i == 70) {
            double x = px - 4.5, y = py + 0.5, z = pz - 1.5;
            net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, x, y, z, null);
            t.setOnFireFor(5);
            c.world.addEntity(t);
            c.lines.add("tntfire i:" + i + " d:" + Long.toHexString(Double.doubleToRawLongBits(x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(y)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits(z)) + " i:5");
        }

        // ---- D208 mutant kills
        if (i == 2) {
            put(c, px - 8, py, pz + 7, 70, 0);
            put(c, px - 6, py, pz + 7, 28, 1);
            put(c, px - 4, py, pz + 7, 72, 0);
            put(c, px - 2, py, pz + 7, 30, 0);
        }
        if (i == 4) {
            double tx = px + 5.5, ty = py - 4.5, tz = pz + 2.5;
            net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, tx, ty, tz, null);
            c.world.addEntity(t);
            c.lines.add("tntfire i:" + i + " d:" + hx(tx) + " d:" + hx(ty) + " d:" + hx(tz) + " i:0");
            double cx = px + 10.5, cy = py - 4.5, cz = pz + 8.5;
            c.world.addEntity(new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, cx, cy, cz));
            c.lines.add("cart i:" + i + " i:0 d:" + hx(cx) + " d:" + hx(cy) + " d:" + hx(cz));
        }
        if (i == 6) {
            // a cart at rest on the floor and a pig that stands in it
            double cx = px - 9.5, cz = pz + 1.5;
            c.world.addEntity(new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, cx, py + 0.5, cz));
            c.lines.add("cart i:" + i + " i:0 d:" + hx(cx) + " d:" + hx(py + 0.5) + " d:" + hx(cz));
        }
        if (i == 7) D157.place(c, 90, px - 9.5 + 0.3, py, pz + 1.5 + 0.2, 0.0F);
        if (i == 8 || i == 12 || i == 16 || i == 20) {
            int[] xs = {px - 8, px - 6, px - 4, px - 2};
            double x = xs[(i - 8) / 4] + 0.5, y = py + 2.0, z = pz + 7.5;
            net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
            a.dispense(0.0, -0.5, 0.0, 1.5F, 1.0F);
            c.world.addEntity(a);
            c.lines.add("arrowat i:" + i + " d:" + hx(x) + " d:" + hx(y) + " d:" + hx(z) + " d:" + hx(0.0) + " d:" + hx(-0.5) + " d:" + hx(0.0)
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(1.5F)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(1.0F)));
        }
    }
}
