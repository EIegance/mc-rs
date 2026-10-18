package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variants "dead0" .. "dead3" (S2, the dead-state soak): the same script at difficulty 0 (peaceful), 1, 2 and 3. A survival player in a
 * stone arena (a chest, a bow and a sword, 100 xp levels' worth, a creeper, a zombie, a skeleton and a spider around it) opens the chest,
 * draws the bow, and is killed ({@code /kill}) at 60; it is dead for 120 ticks (its body is removed 20 ticks after the death) while
 * things happen around the body, every few ticks the next item: potion effects (poison, regeneration, hunger, wither, absorption, health
 * boost) by the console, {@code give}, {@code xp}, {@code tp} onto a pressure plate that powers a lamp, a lava cell, a cactus and a fire,
 * {@code gamemode} 1 and 0, a primed TNT, a lightning bolt and items dropping on the body, a creeper beside the body; the dead client's
 * packets (move, dig, place, use, chat, menu click, close, animation, entity actions 1 to 6, {@code ClientStatus} 0, respawn twice); the
 * second player hits the body; {@code /save-all}. It respawns at 180 (two {@code ClientStatus} 1: the second is a live player's). The second
 * life (keepInventory on) walks into the lava at 255 (the 60 ticks of spawn protection are over), is dead (after about 50 ticks of burning) until 400 with a shorter soak, respawns and keeps its inventory.
 */
abstract class ScenarioDead extends CmdBase {
    abstract int difficulty();

    /** The player rides a boat when it is killed. */
    boolean ride() {
        return false;
    }

    /** A hardcore world (suite property): the respawn request ends the game (ban and kick), nothing follows. */
    boolean hardcore() {
        return false;
    }

    /** The dead client sends no packets at all (default: it keeps sending its position, as the real client does). */
    boolean quiet() {
        return false;
    }

    /** The position the client answers a teleport with, and the tick. */
    double[] confirm;
    int confirmAt;

    /** {@code /tp probe x y z} by the console; the client answers with its new position in the next tick. */
    void tp(Ctx c, double x, double y, double z) {
        console(c, c.i, tpLine(x, y, z));
        net.minecraft.server.entity.living.player.ServerPlayerEntity m = me(c);
        confirm = new double[]{x, y, z, m.yaw, m.pitch};
        confirmAt = c.i + 1;
    }

    static final int D = 60;
    static final int R1 = 180;
    static final int D2 = 256;
    static final int R2 = 400;

    boolean pnbt() {
        return true;
    }

    /** The live player object (a respawn makes a new one). */
    net.minecraft.server.entity.living.player.ServerPlayerEntity me(Ctx c) {
        return ScenarioDims.me(c);
    }

    void respawnPacket(Ctx c, int status) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(status);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }

    /** The start every scenario shares, but the dead client stands silent. */
    void begin(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1 && hardcore()) c.lines.add("hardcore i:1");
        if (hardcore() && i > R1) return;
        boolean silent = quiet() && ((i > D && i < R1 + 1) || (i > D2 && i < R2 + 1));
        if (!silent) {
            if (i > 1 && confirm != null && i == confirmAt) {
                // the client answers the teleport (the server's player is ticked by the client's move packets only after it did)
                PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(confirm[0], confirm[1], confirm[1] + 1.62, confirm[2], (float) confirm[3], (float) confirm[4], true));
                confirm = null;
            } else {
                standStill(c);
            }
        }
        if (i == R1 + 3 || i == R2 + 3) {
            net.minecraft.server.entity.living.player.ServerPlayerEntity m = me(c);
            confirm = new double[]{m.x, m.y, m.z, m.yaw, m.pitch};
            confirmAt = i + 1;
        }
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 208);
            c.lines.add("shufflerandom l:2080");
            try {
                java.lang.reflect.Field f = java.util.Collections.class.getDeclaredField("r");
                f.setAccessible(true);
                f.set(null, new java.util.Random(2080));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
        }
        if (i == 41) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i >= 42) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
    }

    static String tpLine(double x, double y, double z) {
        return "tp probe " + x + " " + y + " " + z;
    }

    /** The arena and its hazard row (lava, cactus on sand, a pressure plate with wire and a lamp, a fire), a chest. */
    void stage(Ctx c) {
        fill(c, px - 8, py - 1, pz - 4, px + 8, py + 10, pz + 10, 1);
        fill(c, px - 7, py, pz - 3, px + 7, py + 9, pz + 9, 0);
        // the hazard row at pz + 8: lava (x - 4), cactus on sand (x - 2), a pressure plate with wire and a lamp (x, x + 1, x + 2), a fire on netherrack (x + 4)
        put(c, px - 2, py - 2, pz + 8, 1, 0);
        put(c, px - 5, py, pz + 8, 1, 0);
        put(c, px - 3, py, pz + 8, 1, 0);
        put(c, px - 4, py, pz + 7, 1, 0);
        put(c, px - 4, py, pz + 9, 1, 0);
        put(c, px - 4, py, pz + 8, 11, 0);
        put(c, px - 2, py - 1, pz + 8, 12, 0);
        put(c, px - 2, py, pz + 8, 81, 0);
        put(c, px, py, pz + 8, 70, 0);
        put(c, px + 1, py, pz + 8, 55, 0);
        put(c, px + 2, py, pz + 8, 123, 0);
        put(c, px + 4, py - 1, pz + 8, 87, 0);
        put(c, px + 4, py, pz + 8, 51, 0);
        put(c, px + 2, py, pz + 1, 54, 2);
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            stage(c);
            give(c, 0, 276, 1, 0);
            give(c, 1, 261, 1, 0);
            give(c, 2, 1, 20, 0);
        }
        console(c, 3, "op probe");
        chat(c, 5, "/difficulty " + difficulty());
        chat(c, 6, "/xp 100 probe");
        // ---- life 1
        if (i == 8) {
            mob(c, 50, px - 5.5, py, pz + 1.5, 0.0F);
            mob(c, 54, px + 5.5, py, pz + 1.5, 0.0F);
            mob(c, 51, px + 0.5, py, pz + 6.5, 0.0F);
            mob(c, 52, px - 6.5, py, pz + 6.5, 0.0F);
        }
        if (i == 20) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + 2, py, pz + 1, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        if (i == 30) selectSlot(c, 1);
        if (i == 32) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, -1, -1, 255, 261, 1, 0, 0.5F, 0.5F, 0.5F));
        if (ride() && i == 38) {
            c.world.addEntity(new net.minecraft.entity.vehicle.BoatEntity(c.world, px + 0.5, py, pz + 1.5));
            c.lines.add("eboat i:" + i + " d:" + d(px + 0.5) + " d:" + d((double) py) + " d:" + d(pz + 1.5));
        }
        if (ride() && i == 40) {
            int id = -1;
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.BoatEntity && !((net.minecraft.entity.Entity) o).removed) id = ((net.minecraft.entity.Entity) o).networkId;
            }
            interact(c, id, 0);
        }
        chat(c, D, "/kill");
        soak1(c);
        // the respawn (the second request is a live player's)
        if (i == R1) {
            respawnPacket(c, 1);
            respawnPacket(c, 1);
        }
        if (hardcore()) return;
        // ---- life 2 (keepInventory)
        console(c, 190, "gamerule keepInventory true");
        console(c, 192, "give probe 276 1");
        console(c, 193, "give probe 264 7");
        console(c, 194, "effect probe 10 20 1");
        if (i == 196) tp(c, px + 0.5, py, pz + 0.5);
        console(c, 195, "xp 30 probe");
        if (i == 245) {
            mob(c, 54, px - 3.5, py, pz + 2.5, 0.0F);
            mob(c, 50, px + 3.5, py, pz + 0.5, 0.0F);
        }
        if (i == D2 - 1) tp(c, px - 3.5, py + 0.1, pz + 8.5);
        soak2(c);
        if (i == R2) {
            respawnPacket(c, 1);
        }
        chat(c, R2 + 40, "/clear probe");
    }

    /** The body's place now. */
    double[] body(Ctx c) {
        net.minecraft.server.entity.living.player.ServerPlayerEntity p = me(c);
        return new double[]{p.x, p.y, p.z};
    }

    void soak1(Ctx c) throws Exception {
        int i = c.i;
        int o = i - D;
        if (o < 1 || o > 119) return;
        double[] b = body(c);
        switch (o) {
            case 1: mob(c, 50, b[0] + 1.0, b[1], b[2] + 1.0, 0.0F); break;
            case 2: PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(b[0], b[1], b[1] + 1.62, b[2], 0.0F, 0.0F, true)); break;
            case 3: console(c, i, "effect probe 19 30 1"); break;
            case 4: PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(0, px, py - 1, pz, 1)); D197.tnt(c, b[0], b[1], b[2], 8); break;
            case 5: console(c, i, "effect probe 10 30 1"); break;
            case 6: PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(2, px, py - 1, pz, 1)); D197.item(c, b[0], b[1] + 0.5, b[2], 4, 3, 0); break;
            case 7: console(c, i, "effect probe 17 30 1"); break;
            case 8: PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px, py - 1, pz, 1, 1, 20, 0, 0.5F, 1.0F, 0.5F)); break;
            case 9: console(c, i, "effect probe 20 30 1"); break;
            case 10: PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, -1, -1, 255, 276, 1, 0, 0.5F, 0.5F, 0.5F)); break;
            case 11: console(c, i, "effect probe 22 30 1"); break;
            case 12: chat(c, i, "hi"); bolt(c, b[0], b[1], b[2]); break;
            case 13: console(c, i, "effect probe 21 30 1"); break;
            case 14: PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.clickPacket(0, 36, 0, ++PlayerProbe.interaction, 0, new net.minecraft.item.ItemStack(276, 1, 0))); break;
            case 15: console(c, i, "give probe 264 3"); break;
            case 16: PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.CloseInventoryMenuPacket(0)); break;
            case 17: console(c, i, "xp 10 probe"); break;
            case 18: PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.EntityAnimationPacket(me(c), 1)); break;
            case 19: tp(c, px + 0.5, py, pz + 8.5); break;
            case 20: case 21: case 22: case 23: case 24: case 25:
                PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.action(me(c).networkId, o - 19));
                break;
            default: break;
        }
        // the hazards, after the plate: lava, cactus, fire, then back
        if (o == 26) tp(c, px - 3.5, py + 0.1, pz + 8.5);
        if (o == 30) tp(c, px - 1.5, py, pz + 8.5);
        if (o == 34) tp(c, px + 4.5, py, pz + 8.5);
        if (o == 38) console(c, i, "gamemode 1 probe");
        if (o == 40) {
            interact2(c, me(c).networkId, 1);
        }
        if (o == 41) interact2(c, me(c).networkId, 1);
        if (o == 44) interact2(c, me(c).networkId, 0);
        if (o == 46) console(c, i, "gamemode 0 probe");
        if (o == 50) tp(c, px + 0.5, py, pz + 0.5);
        if (o == 52) respawnPacket(c, 0);
        if (o == 60) D197.tnt(c, b[0], b[1], b[2], 20);
        if (o == 70) bolt(c, b[0], b[1], b[2]);
        if (o == 90) console(c, i, "save-all");
        if (o == 100) D197.item(c, b[0], b[1] + 0.5, b[2], 264, 2, 0);
        if (o == 110) mob(c, 54, b[0] + 1.0, b[1], b[2], 0.0F);
    }

    void soak2(Ctx c) throws Exception {
        int i = c.i;
        int o = i - D2;
        if (o < 1 || o > 143) return;
        double[] b = body(c);
        switch (o) {
            case 2: console(c, i, "effect probe 19 30 1"); break;
            case 4: console(c, i, "effect probe 20 30 1"); break;
            case 6: console(c, i, "give probe 264 3"); break;
            case 8: console(c, i, "xp 5 probe"); break;
            case 10: D197.tnt(c, b[0], b[1], b[2], 12); break;
            case 14: interact2(c, me(c).networkId, 1); break;
            case 30: tp(c, px - 1.5, py, pz + 8.5); break;
            case 40: bolt(c, b[0], b[1], b[2]); break;
            case 50: D197.item(c, b[0], b[1] + 0.5, b[2], 264, 2, 0); break;
            case 70: D197.tnt(c, b[0], b[1], b[2], 12); break;
            case 90: console(c, i, "save-all"); interact2(c, me(c).networkId, 1); break;
            case 100: D197.item(c, b[0], b[1] + 0.5, b[2], 266, 3, 0); break;
            case 110: console(c, i, "effect probe 10 30 1"); break;
            default: break;
        }
    }

    void interact2(Ctx c, int target, int action) throws Exception {
        net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
        if (action == 1) PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(p2, 1));
        net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
        pie.playerId = p2.networkId;
        pie.targetId = target;
        pie.action = action;
        PlayerProbe.queue2(c.conn2, c.lines, c.i, pie);
    }

    void bolt(Ctx c, double x, double y, double z) {
        c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, x, y, z));
        c.lines.add("wbolt i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
    }

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    net.minecraft.entity.living.mob.MobEntity mob(Ctx c, int kind, double x, double y, double z, float yaw) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.world.addEntity(m);
        c.lines.add("wmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
        return m;
    }
}

final class ScenarioDead0 extends ScenarioDead {
    int difficulty() {
        return 0;
    }
}

final class ScenarioDead1 extends ScenarioDead {
    int difficulty() {
        return 1;
    }
}

final class ScenarioDead2 extends ScenarioDead {
    int difficulty() {
        return 2;
    }
}

final class ScenarioDead2s extends ScenarioDead {
    int difficulty() {
        return 2;
    }

    boolean quiet() {
        return true;
    }
}

final class ScenarioDeadhc extends ScenarioDead {
    int difficulty() {
        return 0;
    }

    boolean hardcore() {
        return true;
    }
}

final class ScenarioDeadride2 extends ScenarioDead {
    int difficulty() {
        return 2;
    }

    boolean ride() {
        return true;
    }
}

final class ScenarioDead3 extends ScenarioDead {
    int difficulty() {
        return 3;
    }
}
