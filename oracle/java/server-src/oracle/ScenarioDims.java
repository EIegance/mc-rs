package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.World;

/**
 * Base of the dimension-travel soaks (B4): all three worlds recorded at once, the player travelling between them. It is {@link
 * Scenario} with the Nether ({@code server.worlds[1]}) and the End ({@code server.worlds[2]}) pinned at tick 1 as {@link
 * ScenarioNether} / {@link ScenarioEnd} do ({@code netherrandom l:77}, {@code endrandom l:77}, the LCGs, the sound cooldowns,
 * {@code Item.random} {@code itemrandom l:145}) and recorded after every tick (labelled with the tick they describe, written at the
 * start of the next iteration): the Nether as {@code ntickstate / ntickorder / nestate / nenbt / npnbt}, the End as {@code xtickstate
 * / xtickorder / xestate / xenbt / xpnbt}; the entities each of them takes as {@code nadd} / {@code xadd i:tick i:networkId}.
 *
 * <p>Ops the Rust replay (tests/common/dims.rs) understands, all recorded by the helpers below:
 * <ul>
 * <li>{@code dset i:tick i:dim i:x i:y i:z i:id i:meta i:flags i:force} - a block set in dimension {@code dim} (-1, 0, 1); {@code
 *     force} 1: {@code EndPortalBlock.forcePlace} true around the call (the dragon's exit portal does this)</li>
 * <li>{@code dent i:tick i:dim i:kind d:x d:y d:z d:vx d:vy d:vz i:extra} - an entity made in dimension {@code dim} (kinds:
 *     {@code common/mod.rs add_probe_entity})</li>
 * <li>{@code held i:tick i:slot i:id i:count i:damage} - a stack given to the player; {@code invul i:tick}: the player made
 *     invulnerable.</li>
 * </ul>
 *
 * <p>Subclass hooks: {@link #script} (every tick from 2 on, when the client did not just arrive in a new dimension: it queues the
 * client's packet of the tick with {@link #step}) and {@link #arrived} (the tick the player's dimension changed: the client
 * answers the teleport on its own).
 */
abstract class ScenarioDims extends Scenario {
    java.lang.reflect.Field fSeed, fPending, fLcg, fTicking, fRandom;
    int lastDim = 0;
    /** The tick the player arrived in each dimension last (index dim + 1), 0 before. */
    final int[] arrivalAt = new int[3];
    /** Ticks since the player's last arrival (0 on the arrival tick). */
    int since = 0;

    boolean secondPlayer() {
        return false;
    }

    /** The first player as it is now (a respawn makes a new object: {@code c.p} stays the old one). */
    static net.minecraft.server.entity.living.player.ServerPlayerEntity me(Ctx c) {
        for (Object o : c.server.getPlayerManager().players) {
            net.minecraft.server.entity.living.player.ServerPlayerEntity p = (net.minecraft.server.entity.living.player.ServerPlayerEntity) o;
            if (p.getCommandSourceName().equals("probe")) return p;
        }
        return c.p;
    }

    /** The tick the client asked to respawn (-1: not yet). */
    int respawnRequestedAt = -1;

    /** The client asks to respawn ({@code ClientStatusPacket} 1); {@code respawned i:tick} is recorded (the probe's own
     * player object is the old one from the next tick on: its state is not compared from this tick on). */
    void requestRespawn(Ctx c) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(1);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, cs);
        respawnRequestedAt = c.i;
        // (the respawn is handled in this tick: the pstate the probe records at its end is already the new player's)
        c.lines.add("respawned i:" + c.i);
    }

    boolean pnbt() {
        return true;
    }

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** Cells recorded after every tick as {@code wblock i:tick i:dim i:x i:y i:z i:id i:meta} (id -1: the chunk is not loaded): the portal
     * blocks {@link #put} sets are watched on their own, others with {@link #watch}. */
    final java.util.List<int[]> watched = new java.util.ArrayList<int[]>();

    void watch(int dim, int x, int y, int z) {
        for (int[] w : watched) if (w[0] == dim && w[1] == x && w[2] == y && w[3] == z) return;
        watched.add(new int[]{dim, x, y, z});
    }

    /** The world of a dimension id. */
    static ServerWorld worldOf(Ctx c, int dim) {
        return c.server.worlds[dim == 0 ? 0 : dim == -1 ? 1 : 2];
    }

    /** A block set in dimension {@code dim}, recorded as {@code dset}. */
    void put(Ctx c, int dim, int x, int y, int z, int id, int meta, int flags) {
        put(c, dim, x, y, z, id, meta, flags, false);
    }

    void put(Ctx c, int dim, int x, int y, int z, int id, int meta, int flags, boolean force) {
        net.minecraft.block.EndPortalBlock.forcePlace = force;
        try {
            worldOf(c, dim).setBlockWithMetadata(x, y, z, id, meta, flags);
        } finally {
            net.minecraft.block.EndPortalBlock.forcePlace = false;
        }
        if ((id == 90 || id == 119) && watched.size() < 64) watch(dim, x, y, z);
        c.lines.add("dset i:" + c.i + " i:" + dim + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags + " i:" + (force ? 1 : 0));
    }

    void fillIn(Ctx c, int dim, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) put(c, dim, x, y, z, id, 0, 2);
    }

    /** A stack put into a hotbar slot of the player, recorded as {@code held}. */
    void held(Ctx c, int slot, int id, int count, int damage) {
        me(c).inventory.items[slot] = new ItemStack(id, count, damage);
        c.lines.add("held i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage);
    }

    void invulnerable(Ctx c) {
        me(c).abilities.invulnerable = true;
        c.lines.add("invul i:" + c.i);
    }

    /** The client's packet of this tick: it walks (dx, dz) from where the server has it, on the ground or not. */
    void step(Ctx c, double dx, double dz, boolean ground) throws Exception {
        net.minecraft.server.entity.living.player.ServerPlayerEntity p = me(c);
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + dx, p.y, p.y + 1.62, p.z + dz, p.yaw, p.pitch, ground));
    }

    /** The client walks towards (tx, tz), at most 0.25 a tick; returns whether it stands on that point. */
    boolean walkTo(Ctx c, double tx, double tz) throws Exception {
        double dx = tx - me(c).x, dz = tz - me(c).z;
        double len = Math.sqrt(dx * dx + dz * dz);
        if (len <= 0.25) {
            step(c, dx, dz, true);
            return true;
        }
        step(c, dx / len * 0.25, dz / len * 0.25, true);
        return false;
    }

    /** An entity made in dimension {@code dim}, recorded as {@code dent}; the kinds are those of {@code add_probe_entity}. */
    Entity ent(Ctx c, int dim, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        World w = worldOf(c, dim);
        Entity e = Dimmake.make(w, kind, x, y, z, vx, vy, vz, extra);
        w.addEntity(e);
        c.lines.add("dent i:" + c.i + " i:" + dim + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(vx) + " d:" + d(vy) + " d:" + d(vz) + " i:" + extra);
        return e;
    }

    /**
     * An entity made like a chunk load makes it, from its NBT: {@code prepared} (built with setters, never added) is written, a new entity is
     * read from the compound ({@code Entities.create(nbt, world)}) and added; recorded as {@code dnbt i:tick i:dim x:bytes} (the
     * uncompressed {@code NbtIo} bytes). The replay burns the prepared entity's network id and Random (the constructor made them).
     */
    Entity entNbt(Ctx c, int dim, Entity prepared) throws java.io.IOException {
        World w = worldOf(c, dim);
        if (!(prepared instanceof net.minecraft.entity.living.LivingEntity)) throw new IllegalStateException("living entities only (the replay burns a living constructor's draws)");
        net.minecraft.nbt.NbtCompound tag = new net.minecraft.nbt.NbtCompound();
        if (!prepared.writeNbt(tag)) throw new IllegalStateException("no saved form");
        // (the UUID is random: a fixed one keeps the capture the same from one run to the next)
        tag.putLong("UUIDMost", 1234L);
        tag.putLong("UUIDLeast", 5678L);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(tag, new java.io.DataOutputStream(bo));
        Entity fresh = net.minecraft.entity.Entities.create(tag, w);
        w.addEntity(fresh);
        c.lines.add("dnbt i:" + c.i + " i:" + dim + " " + ServerProbe.hex(bo.toByteArray()));
        return fresh;
    }

    /** The first block of id {@code id} within a box around (x, y, z) in dimension {@code dim}, as {x, y, z}, or null. */
    int[] findBlock(Ctx c, int dim, int id, int x, int y, int z, int rx, int ry, int rz) {
        ServerWorld w = worldOf(c, dim);
        for (int dy = -ry; dy <= ry; dy++)
            for (int dx = -rx; dx <= rx; dx++)
                for (int dz = -rz; dz <= rz; dz++)
                    if (w.getBlock(x + dx, y + dy, z + dz) == id) return new int[]{x + dx, y + dy, z + dz};
        return null;
    }

    /** Records what is added to a world's entity list ({@code <op> i:tick i:networkId}), in order. */
    static final class Adds implements net.minecraft.world.WorldEventListener {
        final java.util.List<String> lines;
        final int[] tick;
        final String op;

        Adds(java.util.List<String> lines, int[] tick, String op) {
            this.lines = lines;
            this.tick = tick;
            this.op = op;
        }

        @Override public void notifyEntityAdded(Entity e) {
            lines.add(op + " i:" + tick[0] + " i:" + e.networkId);
        }
        @Override public void notifyBlockChanged(int x, int y, int z) {}
        @Override public void notifyLightChanged(int x, int y, int z) {}
        @Override public void notifyRegionChanged(int a, int b, int c, int d, int e, int f) {}
        @Override public void playSound(String n, double x, double y, double z, float v, float p) {}
        @Override public void playSound(net.minecraft.entity.living.player.PlayerEntity s, String n, double x, double y, double z, float v, float p) {}
        @Override public void addParticle(String t, double x, double y, double z, double a, double b, double c) {}
        @Override public void notifyEntityRemoved(Entity e) {}
        @Override public void playRecordMusic(String r, int x, int y, int z) {}
        @Override public void doGlobalEvent(int t, int x, int y, int z, int d) {}
        @Override public void doEvent(net.minecraft.entity.living.player.PlayerEntity s, int t, int x, int y, int z, int d) {}
        @Override public void updateBlockMiningProgress(int id, int x, int y, int z, int p) {}
    }

    /** One of the two other worlds' state after tick {@code t}: {@code <p>tickstate}, {@code <p>tickorder}, {@code <p>estate}, {@code <p>enbt},
     * {@code <p>pnbt} with p = n (Nether) or x (End). */
    void recordWorld(Ctx c, int t, ServerWorld w, String p) throws Exception {
        c.lines.add(p + "tickstate i:" + t + " l:" + ((java.util.concurrent.atomic.AtomicLong) fSeed.get(fRandom.get(w))).get()
                + " i:" + ((java.util.Set<?>) fPending.get(w)).size() + " i:" + fLcg.getInt(w));
        StringBuilder sb = new StringBuilder(p + "tickorder i:" + t);
        for (Object o : (java.util.Set<?>) fTicking.get(w)) {
            net.minecraft.util.math.ChunkPos cp = (net.minecraft.util.math.ChunkPos) o;
            sb.append(" i:").append(cp.x).append(" i:").append(cp.z).append(" i:").append(System.identityHashCode(cp));
        }
        c.lines.add(sb.toString());
        for (Object o : w.entities) {
            Entity e = (Entity) o;
            if (e instanceof net.minecraft.server.entity.living.player.ServerPlayerEntity) {
                if (EnbtProbe.pnbt(this)) EnbtProbe.recordPlayer(c.lines, p + "pnbt", t, e);
                continue;
            }
            StringBuilder es = new StringBuilder(p + "estate i:" + t + " i:" + e.networkId);
            for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ}) es.append(" d:").append(d(v));
            es.append(" f:").append(f(e.yaw)).append(" f:").append(f(e.pitch));
            if (e instanceof net.minecraft.entity.living.LivingEntity) {
                es.append(" f:").append(f(((net.minecraft.entity.living.LivingEntity) e).headYaw));
                java.lang.reflect.Field rf = Names.field(Entity.class, "random");
                rf.setAccessible(true);
                es.append(" l:").append(((java.util.concurrent.atomic.AtomicLong) fSeed.get(rf.get(e))).get());
            }
            c.lines.add(es.toString());
            EnbtProbe.record(c.lines, p + "enbt", t, e);
        }
    }

    /** A debugging record hook: called at the start of every iteration from 2 on, {@code t} the tick whose end state is described. */
    void debug(Ctx c, int t) throws Exception {
    }

    /** The scenario's script: called for every tick from 2 on unless the client arrived in another dimension on this tick. */
    abstract void script(Ctx c, int dim) throws Exception;

    /** Called on the tick the player's dimension changed ({@code dim} is the new one), after the client's answer was queued. */
    void arrived(Ctx c, int dim) throws Exception {
    }

    /** Pinned at tick 1 (subclass hook: after the base pinned the worlds). */
    void start(Ctx c) throws Exception {
    }

    /** Called at the end of every iteration from 2 on, also on the ticks the first player arrived somewhere. */
    void afterScript(Ctx c) throws Exception {
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the chunks of a dimension the player left while the server thread works, and the capture depends on the
        // clock (B2 mpsoak: the identity hashes of the ticking chunks shift). The gate is closed again before the tick runs.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        if (c.i >= 2) afterScript(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        int i = c.i;
        // the probe's File IO thread discipline (see ScenarioPortal.before)
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        if (i == 1) {
            fRandom = Names.field(World.class, "random");
            fRandom.setAccessible(true);
            fSeed = java.util.Random.class.getDeclaredField("seed");
            fSeed.setAccessible(true);
            fPending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
            fPending.setAccessible(true);
            fLcg = Names.field(World.class, "randomTickLCG");
            fLcg.setAccessible(true);
            fTicking = Names.field(World.class, "tickingChunks");
            fTicking.setAccessible(true);
            for (int k = 1; k <= 2; k++) {
                ServerWorld w = c.server.worlds[k];
                ((java.util.Random) fRandom.get(w)).setSeed(77L);
                c.lines.add((k == 1 ? "netherrandom" : "endrandom") + " l:77");
                fLcg.setInt(w, ServerProbe.TICK_LCG);
                java.lang.reflect.Field cool = Names.field(World.class, "ambientSoundCooldown");
                cool.setAccessible(true);
                cool.setInt(w, ServerProbe.TICK_SOUND_COOLDOWN);
                @SuppressWarnings("unchecked")
                java.util.List<Object> listeners = (java.util.List<Object>) Names.field(World.class, "eventListeners").get(w);
                listeners.add(new ServerProbe.ItemPinner());
                listeners.add(new PlayerProbe.AttrRecorder(c.lines, c.conn.tick));
                listeners.add(new Adds(c.lines, c.conn.tick, k == 1 ? "nadd" : "xadd"));
            }
            // the identity hashes of the horses' jump strength attributes, when a world takes a horse (`horsehash i:nid i:hash`)
            for (int k = 0; k <= 2; k++) {
                @SuppressWarnings("unchecked")
                java.util.List<Object> wl = (java.util.List<Object>) Names.field(World.class, "eventListeners").get(c.server.worlds[k]);
                wl.add(new ScenarioPortalents.HorseHashes(c.lines));
            }
            try {
                java.lang.reflect.Field itemRandom = Names.field(net.minecraft.item.Item.class, "random");
                itemRandom.setAccessible(true);
                itemRandom.set(null, new java.util.Random(145));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:145");
            start(c);
        } else {
            for (String s : DrawTrace.drain()) c.lines.add("rdraw i:" + (i - 1) + " " + ServerProbe.hex(s.getBytes("UTF-8")));
            recordWorld(c, i - 1, c.server.worlds[1], "n");
            recordWorld(c, i - 1, c.server.worlds[2], "x");
            debug(c, i - 1);
            for (int[] w : watched) {
                ServerWorld ww = worldOf(c, w[0]);
                boolean loaded = ww.isChunkLoaded(w[1], w[2], w[3]);
                c.lines.add("wblock i:" + (i - 1) + " i:" + w[0] + " i:" + w[1] + " i:" + w[2] + " i:" + w[3] + " i:" + (loaded ? ww.getBlock(w[1], w[2], w[3]) : -1)
                        + " i:" + (loaded ? ww.getBlockMetadata(w[1], w[2], w[3]) : -1));
            }
        }
        if (i == 1) {
            standStill(c);
            return;
        }
        int dim = me(c).dimension;
        if (dim != lastDim) {
            lastDim = dim;
            arrivalAt[dim + 1] = i;
            since = 0;
            // the teleport of the arrival, answered where the server put the player
            step(c, 0, 0, false);
            arrived(c, dim);
            return;
        }
        since++;
        script(c, dim);
    }
}
