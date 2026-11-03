package oracle;

import net.minecraft.entity.EntityData;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horseglide" (P18, a copy of "horseride" with other inputs): a wild horse on a flat stone stage (initialized as the population does) is fed wheat (the temper
 * rises), mounted with an empty hand (the player is put on its back; the bond goal rolls the temper now and then: the
 * horse bucks the rider off, angry, with the temper up 5, or becomes tame), mounted again until it is tame; a saddle is put in
 * its inventory by the probe ({@code horsesaddle i:tick}); ridden with the inputs (steering by the rider's yaw, the jump
 * strength packet 6 and the jump key), left by sneaking, and killed with a diamond sword (the saddle drops). Recorded as
 * {@code mob}, {@code horsehash}, {@code fill}, {@code give}, {@code horsesaddle}. A second player watches from 40.
 */
final class ScenarioHorseglide extends Scenario {
    int px, py, pz;
    int horse = -1;
    double[] at;
    Object lastVehicle = null;
    boolean landNext = false;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void give(Ctx c, int slot, int id, int count) {
        c.p.inventory.items[slot] = new ItemStack(id, count, 0);
        c.lines.add("give i:" + slot + " i:" + id + " i:" + count);
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void input(Ctx c, float side, float forward, boolean jump, boolean sneak) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeFloat(side);
        o.writeFloat(forward);
        o.writeBoolean(jump);
        o.writeBoolean(sneak);
        PlayerInputPacket pk = new PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void jumpPower(Ctx c, int data) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = 6;
        pk.data = data;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    boolean riding(Ctx c) {
        return c.p.vehicle != null;
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        int i = c.i;
        // a mount or a dismount of the previous tick made the server teleport the player: the client answers
        Object veh = c.p.vehicle;
        if (veh != lastVehicle) {
            lastVehicle = veh;
            at = new double[]{c.p.x, c.p.y, c.p.z};
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
            // a dismount drops the player a block above the floor; the client falls to it next tick
            landNext = veh == null && i > 100;
        } else if (landNext) {
            landNext = false;
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x, py, py + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 36, py, pz - 36, px + 36, py + 4, pz + 36, 0);
            fill(c, px - 36, py - 1, pz - 36, px + 36, py - 1, pz + 36, 1);
            int[] ids = placeMobs(c, 100);
            horse = ids[0];
            MobEntity e = (MobEntity) entity(c, horse);
            e.initialize((EntityData) null);
            java.lang.reflect.Field f = Names.field(net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
            f.setAccessible(true);
            Object attr = f.get(null);
            c.lines.add("horsehash i:" + horse + " i:" + System.identityHashCode(((LivingEntity) e).getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) attr)));
            give(c, 0, 296, 64);
            give(c, 2, 276, 1);
        }
        // feed: the temper rises 3 a wheat
        if (i >= 6 && i < 34 && (i - 6) % 2 == 0) interact(c, horse, 0);
        if (i == 36) selectSlot(c, 8);
        // mount; again after every buck
        if (i >= 40 && i % 25 == 0 && i < 560 && !riding(c) && !tame(c)) interact(c, horse, 0);
        // the saddle, once it is tame (or at the latest at 400)
        if ((i >= 60 && tame(c) && !saddled(c) && i % 5 == 0) || i == 540) {
            if (entity(c, horse) != null && !saddled(c)) {
                MobEntity h = (MobEntity) entity(c, horse);
                java.lang.reflect.Field inv = Names.field(net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity.class, "inventory");
                inv.setAccessible(true);
                net.minecraft.inventory.SimpleInventory si = (net.minecraft.inventory.SimpleInventory) inv.get(h);
                si.setItem(0, new ItemStack(329, 1, 0));
                c.lines.add("horsesaddle i:" + i);
                saddleTick = i;
            }
        }
        if (saddleTick > 0 && i == saddleTick + 3 && !riding(c)) interact(c, horse, 0);
        if (saddleTick > 0 && riding(c) && i > saddleTick + 5) {
            int t = i - saddleTick;
            // the inputs of a real client: LivingEntity.mobTick has scaled the fields by 0.98F when LocalClientPlayerEntity.tick sends them
            if (t == 8) look(c, 270.0F, 0.0F);
            if (t >= 10 && t < 45) input(c, 0.0F, 0.98F, false, false);
            // the key let go: the horse glides on its momentum (forwardSpeed <= 0 is scaled by 0.25 and adds nothing)
            if (t >= 45 && t < 70) input(c, 0.0F, 0.0F, false, false);
            // a turn in the middle of the glide: the horse's yaw is the rider's at once, its momentum is not
            if (t == 60) look(c, 180.0F, 0.0F);
            if (t >= 70 && t < 100) input(c, 0.98F, 0.98F, false, false);
            if (t >= 100 && t < 120) input(c, 0.0F, 0.0F, false, false);
            if (t == 110) look(c, 90.0F, 20.0F);
            // backwards (x 0.25) and sideways only
            if (t >= 120 && t < 135) input(c, 0.0F, -0.98F, false, false);
            if (t >= 135 && t < 150) input(c, -0.98F, 0.0F, false, false);
            // a jump with the key held
            if (t == 150) jumpPower(c, 60);
            if (t == 151) input(c, 0.0F, 0.98F, true, false);
            if (t == 152) input(c, 0.0F, 0.98F, false, false);
            if (t == 170) input(c, 0.0F, 0.0F, false, false);
            if (t == 180) input(c, 0.0F, 0.0F, false, true);
        }
        if (saddleTick > 0 && !riding(c) && i > saddleTick + 160) {
            if (i == saddleTick + 170) selectSlot(c, 2);
            if (i >= saddleTick + 172 && (i - saddleTick - 172) % 8 == 0) interact(c, horse, 1);
        }
    }

    int saddleTick = 0;

    boolean tame(Ctx c) throws Exception {
        MobEntity h = (MobEntity) entity(c, horse);
        return h != null && ((net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity) h).isTame();
    }

    boolean saddled(Ctx c) throws Exception {
        MobEntity h = (MobEntity) entity(c, horse);
        return h != null && ((net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity) h).isSaddled();
    }
}
