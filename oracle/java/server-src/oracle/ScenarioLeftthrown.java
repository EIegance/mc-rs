package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.SelectSlotPacket;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;

/**
 * Variant "leftthrown" (T2, N2): the second player acts and then is gone while everything it did is still under way. Day, the floor
 * and clear air round the first player (2), a pit (4 blocks deep) 17 blocks west of it; two pigs and a cow stand east of the first
 * player, a TNT block at (+5, 0, +3) and an item (5 sticks) beside it ({@code citem}). The second player is put 12 blocks east of the
 * first (42) and is given at 44 an ender pearl, a snowball, an egg, a splash potion of harming (16396), one of poison (16388), a bow with
 * arrows, flint and steel, a fishing rod (hotbar 0 to 7; {@code p2give}). Its client sends the angles ({@code Angles}) and the use of
 * each stack, aimed at a target ({@code clientpkt2}); the pitches are searched in the probe by the arithmetic of the flight.
 * With Q = 120: 70 flint and steel on the TNT block (the igniter is the second player: it explodes at about Q + 30), Q - 40 the ender
 * pearl west (flight of about 80 ticks over the pit), Q - 15 the bow is drawn (a lob towards the first player's side, released at Q - 6),
 * Q - 5 a splash potion at the first player and Q - 4 a poison potion at a pig, Q - 3 a snowball at the first player, Q - 2 an egg at a pig,
 * Q - 1 the fishing rod is cast. At Q the connection is lost ({@code p2quit}); in variant "leftthrownb" the second player is killed
 * instead ({@code pkill}, out-of-world damage) and its client asks to respawn at Q + 3 (a new player object with the same network id
 * takes its place; the old one is what the thrown things hold). The first player's health is reset to 20 at Q + 10, 25, 40 and 60
 * ({@code health}). 300 ticks.
 */
class ScenarioLeftthrown extends ScenarioLeft {
    static final int Q = 120;
    int pigA, pigB, cow;

    boolean killed() {
        return false;
    }

    /** The pitch (degrees) at which a thrown thing of the given power / gravity / vertical offset lands nearest to a horizontal
     * distance (a search with the arithmetic of the flight, from the height of the thrower's eyes down to {@code drop} blocks below). */
    static float pitchFor(double power, double gravity, double offsetDeg, double dist, double drop) {
        return pitchFor(power, gravity, offsetDeg, dist, drop, -80.0, 10.0);
    }

    /** {@link #pitchFor} with the pitches searched between {@code lo} and {@code hi} degrees. */
    static float pitchFor(double power, double gravity, double offsetDeg, double dist, double drop, double lo, double hi) {
        float best = 0.0F;
        double bestErr = 1e9;
        for (int k = (int) (lo * 4); k <= (int) (hi * 4); k++) {
            double pitch = k * 0.25;
            double pr = Math.toRadians(pitch), pr2 = Math.toRadians(pitch + offsetDeg);
            double vh = Math.cos(pr) * 0.4, vy = -Math.sin(pr2) * 0.4;
            double len = Math.sqrt(vh * vh + vy * vy);
            double h = vh / len * power;
            vy = vy / len * power;
            double x = 0.0, y = 0.0;
            for (int t = 0; t < 400; t++) {
                x += h;
                y += vy;
                h *= 0.99;
                vy *= 0.99;
                vy -= gravity;
                if (y < -drop) break;
            }
            double err = Math.abs(x - dist);
            if (err < bestErr) {
                bestErr = err;
                best = (float) pitch;
            }
        }
        return best;
    }

    void p2give(Ctx c, PlayerEntity p2, int slot, int id, int count, int meta) {
        p2.inventory.items[slot] = new ItemStack(id, count, meta);
        c.lines.add("p2give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + meta);
    }

    static PlayerMovePacket.Angles angles(float yaw, float pitch) {
        PlayerMovePacket.Angles a = new PlayerMovePacket.Angles();
        a.yaw = yaw;
        a.pitch = pitch;
        a.onGround = true;
        return a;
    }

    static float yawTo(PlayerEntity p2, double tx, double tz) {
        return (float) (-Math.atan2(tx - p2.x, tz - p2.z) * 180.0 / Math.PI);
    }

    /** The second player looks at (tx, tz) with a pitch, selects the slot and uses the stack in it. */
    void aimUse(Ctx c, PlayerEntity p2, int slot, int id, int meta, double tx, double tz, float pitch) throws Exception {
        PlayerProbe.queue2(c.conn2, c.lines, c.i, angles(yawTo(p2, tx, tz), pitch));
        PlayerProbe.queue2(c.conn2, c.lines, c.i, new SelectSlotPacket(slot));
        PlayerProbe.queue2(c.conn2, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, meta, 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 2025);
        if (i == 2) {
            level(c, 40);
            ScenarioPvp.fill(c, px - 20, py - 4, pz - 3, px - 14, py - 1, pz + 3, 0);
        }
        if (i == 5) {
            pigA = mob(c, 90, px + 5.5, py, pz + 5.5);
            pigB = mob(c, 90, px + 3.5, py, pz + 2.5);
            cow = mob(c, 92, px + 7.5, py, pz + 4.5);
            ScenarioPvp.fill(c, px + 5, py, pz + 3, px + 5, py, pz + 3, 46);
            net.minecraft.entity.ItemEntity it = new net.minecraft.entity.ItemEntity(c.world, px + 5.5, py + 1.0, pz + 4.5, new ItemStack(280, 5, 0));
            c.world.addEntity(it);
            c.lines.add("citem i:" + i + " d:" + hex(px + 5.5) + " d:" + hex(py + 1.0) + " d:" + hex(pz + 4.5) + " i:280 i:5 i:0");
        }
        if (i == Q + 10 || i == Q + 25 || i == Q + 40 || i == Q + 60) PotionUtil.setHealth(c, 20.0F);
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 == null) return;
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x + 12.0, c.p.y, c.p.z, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
        }
        if (i == 44) {
            p2give(c, p2, 0, 368, 4, 0);
            p2give(c, p2, 1, 332, 8, 0);
            p2give(c, p2, 2, 344, 8, 0);
            p2give(c, p2, 3, 373, 2, 16396);
            p2give(c, p2, 4, 373, 2, 16388);
            p2give(c, p2, 5, 261, 1, 0);
            p2give(c, p2, 6, 259, 1, 0);
            p2give(c, p2, 7, 346, 1, 0);
            p2give(c, p2, 9, 262, 20, 0);
        }
        if (i >= 42 && (i < Q || killed())) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        double d12 = 12.0;
        if (i == 70) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new SelectSlotPacket(6));
            PlayerProbe.queue2(c.conn2, c.lines, i, PlayerProbe.use(px + 5, py, pz + 3, 1, 259, 1, 0, 0.5F, 1.0F, 0.5F));
        }
        if (i == Q - 40) aimUse(c, p2, 0, 368, 0, p2.x - 40.0, p2.z, -70.0F);
        if (i == Q - 5) {
            aimUse(c, p2, 3, 373, 16396, c.p.x, c.p.z, pitchFor(0.5, 0.05, -20.0, d12, 1.5));
        }
        if (i == Q - 4) {
            net.minecraft.entity.Entity pig = entity(c, pigB);
            double dx = pig.x - p2.x, dz = pig.z - p2.z;
            aimUse(c, p2, 4, 373, 16388, pig.x, pig.z, pitchFor(0.5, 0.05, -20.0, Math.sqrt(dx * dx + dz * dz), 1.5));
        }
        if (i == Q - 15) {
            PlayerProbe.queue2(c.conn2, c.lines, i, angles(yawTo(p2, c.p.x, c.p.z), -10.0F));
            PlayerProbe.queue2(c.conn2, c.lines, i, new SelectSlotPacket(5));
            PlayerProbe.queue2(c.conn2, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 261, 1, 0, 0.0F, 0.0F, 0.0F));
        }
        if (i == Q - 6) PlayerProbe.queue2(c.conn2, c.lines, i, PlayerProbe.hand(5, 0, 0, 0, 0));
        if (i == Q - 3) {
            aimUse(c, p2, 1, 332, 0, c.p.x, c.p.z, pitchFor(1.5, 0.03, 0.0, d12, 1.5));
        }
        if (i == Q - 2) {
            net.minecraft.entity.Entity pig = entity(c, pigA);
            double dx = pig.x - p2.x, dz = pig.z - p2.z;
            aimUse(c, p2, 2, 344, 0, pig.x, pig.z, pitchFor(1.5, 0.03, 0.0, Math.sqrt(dx * dx + dz * dz), 1.5));
        }
        if (i == Q - 1) aimUse(c, p2, 7, 346, 0, p2.x - 40.0, p2.z, -20.0F);
        if (i == Q) {
            if (killed()) {
                boolean took = p2.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                c.lines.add("pkill i:" + i + " z:" + (took ? 1 : 0));
            } else {
                c.lines.add("p2quit i:" + i);
                ((ServerPlayNetworkHandler) c.conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
            }
        }
        if (killed() && i == Q + 3) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, cs);
        }
    }
}
