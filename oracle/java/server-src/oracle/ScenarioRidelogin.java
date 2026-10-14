package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtFloat;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "ridelogin" (D199): a player who left the game riding comes back on a new vehicle ({@code PlayerManager.onLogin}:
 * {@code Entities.create(Riding)}, {@code teleporting} while it is added and the player starts riding it). At 40, before the
 * second player joins, the probe writes {@code players/probe2.dat} from the first player's own save data with a changed
 * {@code Pos} and a {@code Riding} compound (recorded as {@code playerdat i:tick <gzip hex>}, the file for the Rust test to
 * write). Here the vehicle is a boat 1.5 blocks short of the next chunk to the east, on a stone floor. From 42 the client of the
 * second player sends an on-ground move packet per tick; its input packets (27) steer the boat east from 50 (forward 1.0, a
 * sideways value at 56, nothing at 66), and a sneak flag at 72 gets the rider off. The first player stands.
 */
class ScenarioRidelogin extends StageBase {
    /** {@code Riding}'s id. */
    String vehicleId() {
        return "Boat";
    }

    /** The vehicle's x, from the player's block. */
    double vehicleX(Ctx c) {
        int edge = ((MathHelper.floor(c.p.x) >> 4) + 1) * 16;
        return edge - 1.5;
    }

    double vehicleY(Ctx c) {
        // a boat's centre is 0.3 above its feet: resting on the floor
        return py + 0.3;
    }

    double vehicleZ(Ctx c) {
        return c.p.z;
    }

    static NbtList dlist(double... v) {
        NbtList l = new NbtList();
        for (double d : v) l.addElement(new NbtDouble(null, d));
        return l;
    }

    static NbtList flist(float... v) {
        NbtList l = new NbtList();
        for (float d : v) l.addElement(new NbtFloat(null, d));
        return l;
    }

    double tx, ty, tz;
    float tyaw, tpitch;

    /** players/probe2.dat: the first player's save data, at the vehicle, riding it. */
    void writeFile(Ctx c) throws Exception {
        NbtCompound tag = new NbtCompound();
        c.p.writeNbtWithoutId(tag);
        double vx = vehicleX(c), vz = vehicleZ(c);
        double vy = vehicleY(c);
        tx = vx;
        ty = vy + 0.6;
        tz = vz;
        tyaw = c.p.yaw;
        tpitch = c.p.pitch;
        tag.put("Pos", dlist(tx, ty, tz));
        // the saved player is creative, so it may fly (a boat that lands passes its fall to the rider, who ignores it then)
        tag.putInt("playerGameType", gameType());
        NbtCompound r = new NbtCompound("Riding");
        r.putString("id", vehicleId());
        r.put("Pos", dlist(vx, vy, vz));
        r.put("Motion", dlist(0.0, 0.0, 0.0));
        r.put("Rotation", flist(0.0F, 0.0F));
        r.putFloat("FallDistance", 0.0F);
        r.putShort("Fire", (short) -1);
        r.putShort("Air", (short) 300);
        r.putBoolean("OnGround", false);
        r.putInt("Dimension", 0);
        r.putBoolean("Invulnerable", false);
        r.putInt("PortalCooldown", 0);
        tag.put("Riding", r);
        EntityNbtProbe.zeroUuids(tag);
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.writeCompressed(tag, bo);
        byte[] bytes = bo.toByteArray();
        java.lang.reflect.Field sf = Names.field(net.minecraft.server.PlayerManager.class, "dataStorage");
        sf.setAccessible(true);
        Object st = sf.get(c.server.getPlayerManager());
        java.lang.reflect.Field df = Names.field(net.minecraft.world.storage.AlphaWorldStorage.class, "playerDataDir");
        df.setAccessible(true);
        java.io.File dir = (java.io.File) df.get(st);
        dir.mkdirs();
        java.io.FileOutputStream fo = new java.io.FileOutputStream(new java.io.File(dir, "probe2.dat"));
        fo.write(bytes);
        fo.close();
        c.lines.add("playerdat i:" + c.i + " " + ServerProbe.hex(bytes));
    }

    static net.minecraft.network.packet.Packet input(float sideways, float forward, boolean jumping, boolean sneaking) throws Exception {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        DataOutputStream o = new DataOutputStream(bo);
        o.writeFloat(sideways);
        o.writeFloat(forward);
        o.writeBoolean(jumping);
        o.writeBoolean(sneaking);
        net.minecraft.network.packet.Packet pk = new net.minecraft.network.packet.PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }

    /** The saved player's game mode (1: creative, which may fly). */
    int gameType() {
        return 1;
    }

    /** A third player joins at 60. */
    boolean thirdLogin() {
        return true;
    }

    /** What the scenario adds to the stage and when. */
    void stage(Ctx c) {
        fill(c, px - 4, py - 1, pz - 4, px + 31, py - 1, pz + 4, 1);
        fill(c, px - 4, py, pz - 4, px + 31, py + 3, pz + 4, 0);
    }

    void extra(Ctx c) throws Exception {
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 1999);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            stage(c);
        }
        extra(c);
        if (i == 40) writeFile(c);
        net.minecraft.entity.living.player.PlayerEntity p2 = null;
        for (Object o : c.world.players) {
            if (((net.minecraft.entity.living.player.PlayerEntity) o).getCommandSourceName().equals("probe2")) p2 = (net.minecraft.entity.living.player.PlayerEntity) o;
        }
        if (i == 41) {
            // the second client confirms its login teleport (the position the file gave it)
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(tx, ty, ty + 1.62, tz, tyaw, tpitch, true));
        }
        if (p2 != null && i >= 42) {
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            new DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        if (i == 60 && thirdLogin()) {
            // a third player joins while the boat is on the stage: its chunks are all pending, so the boat is in its range but not in
            // its view (the tracker adds it only for a vehicle that is still teleporting)
            PlayerProbe.Fake conn3 = new PlayerProbe.Fake(c.lines, c.conn.tick, "sent3");
            net.minecraft.server.entity.living.player.ServerPlayerEntity p3 = new net.minecraft.server.entity.living.player.ServerPlayerEntity(c.server, c.world, "probe3", new net.minecraft.server.ServerPlayerInteractionManager(c.world));
            c.lines.add("login3 i:" + i);
            c.server.getPlayerManager().onLogin(conn3, p3);
        }
        if (i == 50) PlayerProbe.queue2(c.conn2, c.lines, i, input(0.0F, 1.0F, false, false));
        if (i == 56) PlayerProbe.queue2(c.conn2, c.lines, i, input(0.5F, 1.0F, false, false));
        if (i == 60) PlayerProbe.queue2(c.conn2, c.lines, i, input(2.0F, 1.0F, false, false));
        if (i == 66) PlayerProbe.queue2(c.conn2, c.lines, i, input(0.0F, 0.0F, false, false));
        if (i == 72) PlayerProbe.queue2(c.conn2, c.lines, i, input(0.0F, 0.0F, false, true));
        if (i == 76) PlayerProbe.queue2(c.conn2, c.lines, i, input(0.0F, 0.0F, false, false));
        if (p2 != null && i >= 41) {
            c.lines.add("p2ride i:" + i + " i:" + (p2.vehicle == null ? -1 : p2.vehicle.networkId) + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z)
                    + " f:" + ScenarioPvp.hexf(p2.fallDistance) + " f:" + ScenarioPvp.hexf(p2.getHealth()) + " z:" + (p2.onGround ? 1 : 0));
        }
    }
}
