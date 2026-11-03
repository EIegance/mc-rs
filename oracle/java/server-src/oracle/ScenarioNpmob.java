package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npmob" (NP6, mob AI states): the horse states no vanilla play of the earlier slices reached, in one run. Horses made as a
 * chunk makes them: a temporary horse's NBT, edited, {@code Entities.create(nbt, world)}, {@code addEntity}; recorded as {@code npmnbt
 * i:tick x:<NbtIo bytes>} (the Rust test makes a throw-away horse for the temporary one - its network id, Random seed and
 * {@code Math.random()} draws - then reads the NBT). The overworld, daylight, difficulty normal; a stone arena west of the player and five
 * sealed pens east of it (13 x 7 inside, a roof), started at their own ticks.
 * <ul>
 * <li>ride: a tame saddled horse with Jump Boost II ({@code ActiveEffects}) next to the player; the player mounts it (empty hand), steers
 * it (yaw 90 then 0), jumps twice (packet 6 with strength 80 and 20 and the jump key), then sneaks off: a ridden horse's jump gets the
 * effect's {@code (amplifier + 1) * 0.1F};</li>
 * <li>donkey: after the ride a tame adult donkey with a chest ({@code ChestedHorse}, two stacks in its 17 slots) is made 2.5 blocks from the
 * player, who sneaks and hits it with a diamond sword until it dies ({@code die}: {@code dropInventoryAndChest} clears the chest flag
 * and keeps the 17 slots); in the next tick the sneaking player clicks it with an empty hand: {@code openInventory} over a dead donkey
 * whose chest flag and inventory size no longer agree;</li>
 * <li>pens 0, 1, 2: a {@code Bred} foal ({@code Age} -24000) with a bred adult 7 blocks away / with an adult that is not bred / with a
 * bred adult 1.5 blocks away: {@code mobTick}'s search for the nearest bred horse and its path;</li>
 * <li>pens 3, 4: a horse eating hay ({@code EatingHaystack}) leashed to a fence knot ({@code Leashed}, {@code Leash} X Y Z) 8 / 5 blocks
 * away: {@code updateForLeashLength} stops the eating beyond 6 blocks only.</li>
 * </ul>
 * Records: {@code npmnbt}, {@code horsehash}, and the stage's {@code fill}, {@code put}, {@code give}, {@code itemrandom}, {@code clientpkt}.
 * 230 ticks.
 */
final class ScenarioNpmob extends CmdBase {
    static final int PENS = 5;

    int rideHorse = -1, donkey = -1;
    int rideStart = -1, dismount = -1, donkeyAt = -1, openedAt = -1;
    Object lastVehicle = null;
    boolean landNext = false;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    @Override
    boolean secondPlayer() {
        return false;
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

    boolean dead(Ctx c, int nid) {
        Entity e = entity(c, nid);
        return e == null || ((LivingEntity) e).getHealth() <= 0.0F;
    }

    /** The NBT of a horse as the temporary one writes it, at a position. */
    NbtCompound horse(Ctx c, double x, double y, double z) {
        Entity t = Entities.create(100, c.world);
        NbtCompound n = new NbtCompound();
        t.writeNbt(n);
        // (the temporary horse's random UUID)
        EntityNbtProbe.zeroUuids(n);
        NbtList pos = new NbtList("Pos");
        pos.addElement(new NbtDouble("", x));
        pos.addElement(new NbtDouble("", y));
        pos.addElement(new NbtDouble("", z));
        n.put("Pos", pos);
        return n;
    }

    NbtCompound stack(int id, int count) {
        return new ItemStack(id, count, 0).writeNbt(new NbtCompound());
    }

    void effect(NbtCompound n, int id, int amplifier, int duration) {
        NbtCompound e = new NbtCompound();
        e.putByte("Id", (byte) id);
        e.putByte("Amplifier", (byte) amplifier);
        e.putInt("Duration", duration);
        e.putBoolean("Ambient", false);
        NbtList l = new NbtList("ActiveEffects");
        l.addElement(e);
        n.put("ActiveEffects", l);
    }

    /** {@code Entities.create(nbt)} and {@code addEntity}; the network id. */
    int add(Ctx c, NbtCompound n) throws Exception {
        Entity e = Entities.create(n, c.world);
        c.world.addEntity(e);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        NbtIo.write(n, new java.io.DataOutputStream(bo));
        c.lines.add("npmnbt i:" + c.i + " " + ServerProbe.hex(bo.toByteArray()));
        D167.hashes(c, hashed);
        return e.networkId;
    }

    /** Pen {@code k}'s west edge. */
    int ox(int k) {
        return px + 3 + 16 * k;
    }

    void bredPair(Ctx c, int k, boolean adultBred, double adultAt) throws Exception {
        double z = pz + 0.5;
        NbtCompound foal = horse(c, ox(k) + 2.5, py, z);
        foal.putBoolean("Bred", true);
        foal.putInt("Age", -24000);
        add(c, foal);
        NbtCompound adult = horse(c, ox(k) + adultAt, py, z);
        adult.putBoolean("Bred", adultBred);
        add(c, adult);
    }

    void leashed(Ctx c, int k, double horseAt, int knotAt) throws Exception {
        // (a block set after the stage: replayed at its tick)
        c.world.setBlockWithMetadata(ox(k) + knotAt, py, pz, 85, 0, 2);
        c.lines.add("putlate i:" + c.i + " i:" + (ox(k) + knotAt) + " i:" + py + " i:" + pz + " i:85 i:0");
        NbtCompound n = horse(c, ox(k) + horseAt, py, pz + 0.5);
        n.putBoolean("EatingHaystack", true);
        n.putBoolean("Leashed", true);
        NbtCompound lc = new NbtCompound("Leash");
        lc.putInt("X", ox(k) + knotAt);
        lc.putInt("Y", py);
        lc.putInt("Z", pz);
        n.put("Leash", lc);
        add(c, n);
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
            double[] at = {c.p.x, c.p.y, c.p.z};
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
            landNext = veh == null && i > 60;
        } else if (landNext) {
            landNext = false;
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x, py, py + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 1) PotionUtil.pinItemRandom(c, 6001);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the arena (west, 42 x 73) and the pens
            {
                fill(c, px - 40, py - 1, pz - 36, px + 1, py - 1, pz + 36, 1);
                fill(c, px - 40, py, pz - 36, px + 1, py + 8, pz + 36, 0);
            }
            {
                fill(c, px + 3, py - 1, pz - 4, ox(PENS - 1) + 14, py + 11, pz + 4, 1);
                for (int k = 0; k < PENS; k++) fill(c, ox(k) + 1, py, pz - 3, ox(k) + 13, py + 10, pz + 3, 0);
            }
            give(c, 2, 276, 1, 0);
        }
        // the pens
        if (i == 20) bredPair(c, 0, true, 9.5);
        if (i == 24) bredPair(c, 1, false, 9.5);
        if (i == 28) bredPair(c, 2, true, 4.0);
        if (i == 32) leashed(c, 3, 3.5, 11);
        if (i == 36) leashed(c, 4, 6.5, 11);
        // the ride: a tame saddled horse with Jump Boost II, 3 blocks west of the player
        if (i == 8) {
            NbtCompound n = horse(c, c.p.x - 3.0, py, c.p.z);
            n.putBoolean("Tame", true);
            n.put("SaddleItem", stack(329, 1));
            effect(n, 8, 1, 3000);
            rideHorse = add(c, n);
        }
        if (i == 12) interact(c, rideHorse, 0);
        if (rideStart < 0 && riding(c)) rideStart = i;
        if (rideStart >= 0 && riding(c)) {
            int t = i - rideStart;
            if (t == 2) look(c, 90.0F, 0.0F);
            if (t >= 3 && t < 80) input(c, 0.0F, 1.0F, false, false);
            if (t == 20) jumpPower(c, 80);
            if (t == 21) input(c, 0.0F, 1.0F, true, false);
            if (t == 45) look(c, 0.0F, 0.0F);
            if (t == 55) jumpPower(c, 20);
            if (t == 56) input(c, 0.0F, 1.0F, true, false);
            if (t == 80) input(c, 0.0F, 0.0F, false, true);
        }
        if (rideStart >= 0 && !riding(c) && dismount < 0) dismount = i;
        // the donkey: made after the player has landed, 2.5 blocks east of him
        if (dismount >= 0 && i == dismount + 14) {
            NbtCompound n = horse(c, c.p.x + 2.5, py, c.p.z);
            n.putBoolean("Tame", true);
            n.putInt("Type", 1);
            n.putBoolean("ChestedHorse", true);
            n.putFloat("HealF", 6.0F);
            NbtList items = new NbtList("Items");
            NbtCompound a = stack(264, 3);
            a.putByte("Slot", (byte) 2);
            items.addElement(a);
            NbtCompound b = stack(296, 5);
            b.putByte("Slot", (byte) 9);
            items.addElement(b);
            n.put("Items", items);
            donkey = add(c, n);
            donkeyAt = i;
        }
        if (donkeyAt >= 0) {
            int t = i - donkeyAt;
            if (t == 2) {
                action(c, 1);
                selectSlot(c, 2);
            }
            if (t >= 4 && (t - 4) % 11 == 0 && !dead(c, donkey)) interact(c, donkey, 1);
            if (t >= 5 && openedAt < 0 && dead(c, donkey)) {
                interact(c, donkey, 0);
                openedAt = i;
            }
            if (t >= 15 && openedAt >= 0 && i == openedAt + 3) action(c, 2);
        }
    }
}
